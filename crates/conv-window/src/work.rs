//! Everything that takes time runs here, never on the screen thread.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use conv_backend::csharp::{self, CSharp};
use conv_core::convert::{Converter, Llm};
use conv_core::graph::NodeKind;
use conv_core::graph_view::{self, Drawing, Part};
use conv_core::llm::LocalLlm;
use conv_core::model::{Project, Report};
use conv_core::pipeline::{self, Request};
use conv_core::progress::Event;
use conv_core::scan::scan;
use conv_core::verify::CHECK_TIMEOUT;

/// What looking at a folder found.
#[derive(Debug, Clone)]
pub struct Found {
    pub source: PathBuf,
    pub routes: usize,
    pub tables: usize,
    pub functions: usize,
    pub files: usize,
}

pub struct Done {
    pub report: Report,
    pub parts: Vec<Part>,
}

pub enum Message {
    Looked(Result<Found, String>),
    /// The folder is very large: asked about before it is read.
    Large(PathBuf),
    Progress(Box<Event>),
    /// AI was asked for and no model server is there.
    NoModel,
    Done(Box<Result<Done, String>>),
}

/// Sends a message and wakes the screen.
#[derive(Clone)]
pub struct Post {
    pub send: Sender<Message>,
    pub screen: egui::Context,
}

impl Post {
    fn post(&self, message: Message) {
        // A window that is gone has no reader.
        let _ = self.send.send(message);
        self.screen.request_repaint();
    }
}

fn draw(project: &Project) -> Drawing {
    Drawing {
        graph: csharp::analyze(project).value,
        on_purpose: CSharp
            .detect(project)
            .map(|found| found.skipped)
            .unwrap_or_default(),
    }
}

fn inspect(source: &Path) -> Result<Found, String> {
    let inventory = pipeline::inspect(&CSharp, source).map_err(|e| e.to_string())?;
    let project = scan(source).map_err(|e| e.to_string())?;
    let graph = draw(&project).graph;
    let count = |kind: NodeKind| graph.nodes.iter().filter(|n| n.kind == kind).count();
    Ok(Found {
        source: source.to_owned(),
        routes: count(NodeKind::Route),
        tables: count(NodeKind::Table),
        functions: inventory.functions,
        files: inventory.detection.sources.len(),
    })
}

/// More than this and the person is asked before the folder is read.
pub const LARGE: usize = 20_000;

/// Whether there are more than `most` files and folders below `folder`, built
/// output left out. Stops counting there.
pub fn larger_than(folder: &Path, most: usize) -> bool {
    let mut folders = vec![folder.to_owned()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > most {
                return true;
            }
            let name = entry.file_name();
            let built = [".git", "bin", "obj", "node_modules", "target"];
            if entry.file_type().is_ok_and(|t| t.is_dir()) && !built.iter().any(|b| name == *b) {
                folders.push(entry.path());
            }
        }
    }
    false
}

/// Reads a folder and writes nothing. `anyway`: the person was asked already.
pub fn look(source: PathBuf, anyway: bool, post: Post) {
    thread::spawn(move || {
        if !anyway && larger_than(&source, LARGE) {
            post.post(Message::Large(source));
            return;
        }
        let found = catch_unwind(|| inspect(&source))
            .unwrap_or_else(|_| Err("the tool stopped with an internal error".into()));
        post.post(Message::Looked(found));
    });
}

/// The parts of a project with what an output folder says is converted.
pub fn parts(source: &Path, out: &Path) -> Vec<Part> {
    let Ok(project) = scan(source) else {
        return Vec::new();
    };
    graph_view::parts(
        &draw(&project),
        &project.skipped,
        &graph_view::statuses(out),
    )
}

/// A conversion in the background. Dropping it does not stop it: [`Job::stop`]
/// asks, [`Job::wait`] waits.
pub struct Job {
    cancel: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl Job {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn wait(self) {
        let _ = self.thread.join();
    }
}

pub fn convert(source: PathBuf, out: PathBuf, local_ai: bool, post: Post) -> Job {
    let cancel = Arc::new(AtomicBool::new(false));
    let asked = cancel.clone();
    let thread = thread::spawn(move || {
        if local_ai && !model_reachable() {
            post.post(Message::NoModel);
        }
        // An internal error must reach the screen, or it waits for ever.
        let done = catch_unwind(AssertUnwindSafe(|| {
            run(&source, &out, local_ai, &asked, &post)
        }))
        .unwrap_or_else(|_| Err("the tool stopped with an internal error".into()));
        post.post(Message::Done(Box::new(done)));
    });
    Job { cancel, thread }
}

fn run(
    source: &Path,
    out: &Path,
    local_ai: bool,
    cancel: &AtomicBool,
    post: &Post,
) -> Result<Done, String> {
    let llm = if local_ai {
        Some(LocalLlm::from_env(out.join(".converter/cache")).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let progress = |event: &Event| post.post(Message::Progress(Box::new(event.clone())));
    let request = Request {
        converter: &CSharp,
        llm: llm.as_ref().map(|l| l as &dyn Llm),
        source,
        out,
        name: out
            .file_name()
            .map_or_else(|| "app".into(), |n| n.to_string_lossy().into_owned()),
        timeout: CHECK_TIMEOUT,
        cancel,
        progress: &progress,
    };
    let report = pipeline::convert_drawing(&request, &draw).map_err(|e| e.to_string())?;
    // Only now is it a folder the window may run (N16). Not recorded: Run says so.
    if let Some(record) = record_file() {
        let _ = remember(&record, out);
    }
    Ok(Done {
        report,
        parts: parts(source, out),
    })
}

/// The folders this window converted on this computer (N16). Kept outside them,
/// so that a folder cannot bring its own yes.
fn record_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/CodeConverter/made-folders"))
}

/// One folder: its real path, and which folder on the disk that is, so that
/// another one put at the same path is not taken for it.
fn folder_line(out: &Path) -> std::io::Result<String> {
    let path = out.canonicalize()?;
    #[cfg(unix)]
    let which = {
        use std::os::unix::fs::MetadataExt as _;
        let found = path.metadata()?;
        format!("{} {}", found.dev(), found.ino())
    };
    #[cfg(not(unix))]
    let which = String::new();
    // Quoted, so that a name with a line break stays on one line.
    Ok(format!("{which} {path:?}"))
}

fn remember(record: &Path, out: &Path) -> std::io::Result<()> {
    let line = folder_line(out)?;
    if made_here(record, out) {
        return Ok(());
    }
    if let Some(folder) = record.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(record)?;
    writeln!(file, "{line}")
}

fn made_here(record: &Path, out: &Path) -> bool {
    let (Ok(all), Ok(line)) = (std::fs::read_to_string(record), folder_line(out)) else {
        return false;
    };
    all.lines().any(|known| known == line)
}

/// The report an earlier run left in `out`.
pub fn last_report(out: &Path) -> Option<Report> {
    let text = conv_core::fsio::read_text(&out.join(".converter/report.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Opens a file, folder or address with the computer's own program for it.
pub fn open(path: &OsStr) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program).arg(path).spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// The port the new app is given if it is free.
pub const PORT: u16 = 5080;

/// `preferred` if nobody listens there; else 0, and the system picks a free one
/// that the app then names.
pub fn choose_port(preferred: u16) -> u16 {
    match TcpListener::bind(("127.0.0.1", preferred)) {
        Ok(_) => preferred,
        Err(_) => 0,
    }
}

/// The new app, started by the window.
pub struct Running {
    pub child: Child,
    /// `127.0.0.1:port`, once the app itself says it listens. Only its own
    /// output says so: another program on a port is never taken for it.
    pub address: Arc<Mutex<Option<String>>>,
    /// The last lines of its error output.
    pub errors: Arc<Mutex<Vec<String>>>,
    readers: Vec<thread::JoinHandle<()>>,
}

impl Running {
    /// Once the app has ended: waits for what it still had to say.
    pub fn last_words(mut self) -> Vec<String> {
        // A grandchild can keep a pipe open; do not wait for it for ever.
        let until = Instant::now() + Duration::from_millis(500);
        while self.readers.iter().any(|r| !r.is_finished()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        self.readers.clear();
        self.errors.lock().map(|e| e.clone()).unwrap_or_default()
    }

    pub fn stop(mut self) {
        #[cfg(unix)]
        let _ = Command::new("kill")
            .args(["-TERM", "--", &format!("-{}", self.child.id())])
            .status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn listening(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Listening on http://")?;
    let address = rest.split(' ').next()?.trim_end_matches('.');
    let (host, port) = address.rsplit_once(':')?;
    (host == "127.0.0.1" && port.parse::<u16>().is_ok()).then(|| address.to_owned())
}

/// What builds and runs the new app on this computer only, or why nothing of the
/// output folder may run. Nothing the folder brought is used (N10), and the app
/// gets no key of the shell.
pub fn cargo_run(out: &Path) -> Result<Command, String> {
    let new = conv_runner::newapp::cargo(out, "run")?;
    if !record_file().is_some_and(|record| made_here(&record, out)) {
        return Err(
            "not run: this window did not convert this folder on this computer, and running \
             it would run whatever code it holds. Convert the project here again."
                .into(),
        );
    }
    let mut command = Command::new(&new.command.program);
    command
        .args(&new.command.args)
        .current_dir(&new.command.cwd)
        .env_clear()
        .envs(conv_runner::newapp::environment(out))
        .env("ADDR", format!("127.0.0.1:{}", choose_port(PORT)));
    Ok(command)
}

/// Lines of the app's output, a long one in pieces of 4 KB (N17).
fn lines(from: impl Read) -> impl Iterator<Item = String> {
    let mut from = BufReader::new(from);
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        let read = (&mut from).take(4096).read_until(b'\n', &mut line).ok()?;
        (read > 0).then(|| String::from_utf8_lossy(&line).trim_end().to_owned())
    })
}

/// Starts it. What it prints may hold settings: only the address is kept of
/// the output, and a few lines of errors in memory.
pub fn start_app(mut command: Command, screen: &egui::Context) -> std::io::Result<Running> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own group, so that stopping also stops what cargo starts.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    let address = Arc::new(Mutex::new(None));
    let errors = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        let (address, screen) = (address.clone(), screen.clone());
        readers.push(thread::spawn(move || {
            for line in lines(out) {
                if let (Some(found), Ok(mut address)) = (listening(&line), address.lock()) {
                    *address = Some(found);
                    screen.request_repaint();
                }
            }
        }));
    }
    if let Some(err) = child.stderr.take() {
        let errors = errors.clone();
        readers.push(thread::spawn(move || {
            for line in lines(err) {
                if let Ok(mut errors) = errors.lock() {
                    errors.push(line);
                    if errors.len() > 40 {
                        errors.remove(0);
                    }
                }
            }
        }));
    }
    Ok(Running {
        child,
        address,
        errors,
        readers,
    })
}

/// Whether a local model server can be reached at all. A server that is there
/// may still not answer: the report says so then.
fn model_reachable() -> bool {
    let named = std::env::var("CONV_LLM_URL").ok();
    let urls = match named.as_deref().filter(|u| !u.trim().is_empty()) {
        Some(url) => vec![url.trim().to_owned()],
        None => vec!["127.0.0.1:8000".into(), "127.0.0.1:11434".into()],
    };
    urls.iter().any(|url| {
        let host = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
        let host = host.split('/').next().unwrap_or(host);
        // Only an address on this computer is tried.
        host.to_socket_addrs().into_iter().flatten().any(|a| {
            a.ip().is_loopback()
                && TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok()
        })
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// N16: a yes comes from the record outside the folder, and is for that
    /// folder, not for whatever is put at its path later.
    #[test]
    fn only_a_folder_this_window_converted_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let (record, out) = (dir.path().join("kept/made"), dir.path().join("out"));
        std::fs::create_dir(&out).unwrap();
        assert!(!made_here(&record, &out));
        remember(&record, &out).unwrap();
        assert!(made_here(&record, &out));
        std::fs::rename(&out, dir.path().join("moved")).unwrap();
        std::fs::create_dir(&out).unwrap();
        assert!(!made_here(&record, &out));
    }

    /// N17: a line with no end does not grow without limit.
    #[test]
    fn a_long_line_of_the_app_is_cut_into_pieces() {
        let text = format!("{}\nListening\n", "x".repeat(10_000));
        let got: Vec<String> = lines(text.as_bytes()).collect();
        assert!(got.iter().all(|line| line.len() <= 4096));
        assert_eq!(got.last().unwrap(), "Listening");
    }

    /// N10: Run builds nothing of a folder that is not as the converter wrote it.
    #[test]
    fn a_folder_that_brings_its_own_build_is_not_run() {
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("build.rs"), "fn main() {}").unwrap();
        let why = cargo_run(out.path()).unwrap_err();
        assert!(
            why.starts_with("not built:") && why.contains("build.rs"),
            "{why}"
        );
    }

    #[test]
    fn a_taken_port_is_not_used_and_only_our_own_words_name_the_address() {
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = other.local_addr().unwrap().port();
        assert_eq!(choose_port(taken), 0);
        drop(other);
        assert_eq!(choose_port(taken), taken);
        let line = "Listening on http://127.0.0.1:5123. 127.0.0.1 is this computer only";
        assert_eq!(listening(line).as_deref(), Some("127.0.0.1:5123"));
        assert_eq!(listening("see http://127.0.0.1:5080"), None);
        assert_eq!(listening("Listening on http://10.0.0.1:80."), None);
    }

    #[test]
    fn a_very_large_folder_is_told_before_it_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(tmp.path().join(name), "").unwrap();
        }
        assert!(larger_than(tmp.path(), 2));
        assert!(!larger_than(tmp.path(), 3));
    }

    #[test]
    fn a_run_stopped_at_once_ends_and_says_it_is_not_finished() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().canonicalize().unwrap().join("app");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(
            source.join("App.csproj"),
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />",
        )
        .unwrap();
        std::fs::write(source.join("A.cs"), "class A { int One() => 1; }").unwrap();
        let out = source.with_file_name("app-rs");
        let (send, receive) = channel();
        let post = Post {
            send,
            screen: egui::Context::default(),
        };

        let job = convert(source, out, false, post);
        job.stop();
        job.wait();

        let done = receive.try_iter().find_map(|m| match m {
            Message::Done(done) => Some(done),
            _ => None,
        });
        let report = done
            .expect("the run tells its end")
            .expect("no error")
            .report;
        assert_eq!(
            report.check,
            Some(conv_core::model::CheckOutcome::Cancelled)
        );
    }
}
