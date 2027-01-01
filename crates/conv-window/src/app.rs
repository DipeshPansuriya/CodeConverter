//! The state of the window and what each action does.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use conv_core::graph_view::Part;
use conv_core::model::Report;
use serde::{Deserialize, Serialize};

use crate::logic::{self, Cause, Left, Working};
use crate::side::{self, Side};
use crate::work::{self, Found, Job, Message, Post, Running};
use crate::{details, list};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Start,
    Looking,
    /// A folder that is asked about before it is read.
    Ask,
    Wrong,
    Found,
    Working,
    Result,
    Needs,
    Map,
}

pub enum Sheet {
    /// The groups that are not API code.
    Parts,
    Help,
    Names(usize),
    Code {
        title: String,
        old: Side,
        new: Side,
    },
    /// The new app's own words, values hidden.
    Details(Vec<String>),
    /// Where the warnings before sharing point.
    Share,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub source: PathBuf,
    pub out: PathBuf,
    pub said: String,
}

pub struct App {
    pub screen: Screen,
    pub found: Option<Found>,
    pub out: PathBuf,
    pub local_ai: bool,
    pub choosing: bool,
    pub working: Working,
    pub started: Instant,
    pub stopping: bool,
    pub report: Option<Report>,
    pub causes: Vec<Cause>,
    pub cause: usize,
    pub parts: Vec<Part>,
    pub part: Option<usize>,
    pub sheet: Option<Sheet>,
    pub recent: Vec<Recent>,
    pub running: Option<Running>,
    /// Why the started app ended by itself.
    pub run_failed: Option<String>,
    /// What it wrote then; shown only through [`crate::details`].
    run_errors: Vec<String>,
    /// The source and new folder of the started app.
    ran: (PathBuf, PathBuf),
    /// The folder asked about, and why.
    pub asked: Option<(PathBuf, String)>,
    /// No model server was there when this run began.
    pub no_model: bool,
    /// A path typed or pasted on the start screen.
    pub typed: String,
    /// Why the folder on the "wrong" screen was not taken.
    pub cannot_open: bool,
    /// The only two ways out of the window: tests put their own here.
    pub pick: fn(&str) -> Option<PathBuf>,
    pub opener: fn(&OsStr) -> std::io::Result<()>,
    pub runner: fn(&Path) -> Result<Command, String>,
    /// Something the person has to know: why a thing did not work.
    pub note: Option<String>,
    pub home: Option<PathBuf>,
    data: Option<PathBuf>,
    job: Option<Job>,
    send: Sender<Message>,
    receive: Receiver<Message>,
}

/// Where the list of recent projects is kept.
fn data_folder(home: Option<&Path>) -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("CONV_WINDOW_DATA") {
        return Some(folder.into());
    }
    let under = if cfg!(target_os = "macos") {
        "Library/Application Support/CodeConverter"
    } else {
        ".local/share/codeconverter"
    };
    Some(home?.join(under))
}

impl App {
    pub fn new() -> Self {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let data = data_folder(home.as_deref());
        let recent = data
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("recent.json")).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let (send, receive) = channel();
        Self {
            screen: Screen::Start,
            found: None,
            out: PathBuf::new(),
            local_ai: true,
            choosing: false,
            working: Working::default(),
            started: Instant::now(),
            stopping: false,
            report: None,
            causes: Vec::new(),
            cause: 0,
            parts: Vec::new(),
            part: None,
            sheet: None,
            recent,
            running: None,
            run_failed: None,
            run_errors: Vec::new(),
            ran: Default::default(),
            asked: None,
            no_model: false,
            typed: String::new(),
            cannot_open: false,
            pick: |title| rfd::FileDialog::new().set_title(title).pick_folder(),
            opener: work::open,
            runner: work::cargo_run,
            note: None,
            home,
            data,
            job: None,
            send,
            receive,
        }
    }

    fn post(&self, context: &egui::Context) -> Post {
        Post {
            send: self.send.clone(),
            screen: context.clone(),
        }
    }

    pub fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.sheet = None;
        self.note = None;
    }

    pub fn choose(&mut self, context: &egui::Context) {
        if let Some(folder) = (self.pick)("Choose your app's folder") {
            self.look(&folder, context);
        }
    }

    /// The path written in the field, as people paste it.
    pub fn look_typed(&mut self, context: &egui::Context) {
        if let Some(folder) = logic::typed_path(&self.typed, self.home.as_deref()) {
            self.look(&folder, context);
        }
    }

    pub fn look(&mut self, folder: &Path, context: &egui::Context) {
        if self.screen == Screen::Working {
            self.note = Some(
                "I am still working, so I did not take that folder. Give it to me again when \
                 this is finished."
                    .into(),
            );
            return;
        }
        // Links resolved, so that "inside the source" cannot be got around.
        let opened = folder.canonicalize().and_then(|source| {
            if source.is_dir() {
                std::fs::read_dir(&source)?;
            }
            Ok(source)
        });
        let source = match opened {
            Ok(source) if source.is_dir() => source,
            other => {
                self.go(Screen::Wrong);
                self.cannot_open = true;
                self.note = Some(logic::cannot_open(folder, other.err().map(|e| e.kind())));
                return;
            }
        };
        self.found = None;
        self.report = None;
        self.cannot_open = false;
        if let Some(why) = logic::wrong_folder(&source, self.home.as_deref()) {
            self.ask(source, why.into());
            return;
        }
        self.go(Screen::Looking);
        work::look(source, false, self.post(context));
    }

    fn ask(&mut self, folder: PathBuf, why: String) {
        self.asked = Some((folder, why));
        self.go(Screen::Ask);
    }

    pub fn look_anyway(&mut self, context: &egui::Context) {
        if let Some((folder, _)) = self.asked.take() {
            self.go(Screen::Looking);
            work::look(folder, true, self.post(context));
        }
    }

    /// The reading goes on unheard: it writes nothing.
    pub fn cancel_look(&mut self) {
        (self.send, self.receive) = channel();
        self.go(Screen::Start);
    }

    /// Takes another place for the new code, unless it is not safe.
    pub fn set_out(&mut self, parent: &Path) {
        let Some(found) = &self.found else { return };
        let parent = parent.canonicalize().unwrap_or_else(|_| parent.to_owned());
        let name = found.source.file_name().unwrap_or_default();
        let out = parent.join(format!("{}-rs", name.to_string_lossy()));
        match logic::refuse_output(&found.source, &out) {
            Some(why) => self.note = Some(why.into()),
            None => {
                self.out = out;
                self.note = None;
            }
        }
    }

    pub fn start(&mut self, context: &egui::Context) {
        let Some(found) = self.found.clone() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        if let Some(why) = logic::refuse_output(&found.source, &self.out) {
            self.note = Some(why.into());
            return;
        }
        self.stop_running();
        self.no_model = false;
        self.run_failed = None;
        self.working = Working::default();
        self.started = Instant::now();
        self.stopping = false;
        self.report = None;
        self.parts.clear();
        self.part = None;
        let job = work::convert(
            found.source.clone(),
            self.out.clone(),
            self.local_ai,
            self.post(context),
        );
        self.job = Some(job);
        self.go(Screen::Working);
    }

    pub fn stop(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
            self.stopping = true;
        }
    }

    pub(crate) fn show_report(&mut self, report: Report) {
        self.causes = logic::causes(&report);
        self.cause = 0;
        self.report = Some(report);
        self.go(Screen::Result);
    }

    /// The result of an earlier run, without running again.
    pub fn open_last(&mut self) {
        let Some(found) = &self.found else { return };
        if let Some(report) = work::last_report(&self.out) {
            self.parts = work::parts(&found.source, &self.out);
            self.show_report(report);
        }
    }

    /// Where a new run of this source goes: where the last one went, else
    /// beside it, in a folder that does not exist yet.
    fn proposed(&self, source: &Path) -> PathBuf {
        if let Some(last) = self.recent.iter().find(|r| r.source == source) {
            return last.out.clone();
        }
        let taken = |out: &Path| out.exists() && !out.join(".converter").is_dir();
        logic::proposed_output(source, taken).unwrap_or_default()
    }

    fn remember(&mut self, said: String) {
        let Some(found) = &self.found else { return };
        let entry = Recent {
            source: found.source.clone(),
            out: self.out.clone(),
            said,
        };
        self.recent.retain(|r| r.source != entry.source);
        self.recent.insert(0, entry);
        self.recent.truncate(5);
        let Some(data) = &self.data else { return };
        let saved = std::fs::create_dir_all(data).and_then(|()| {
            let text = serde_json::to_string_pretty(&self.recent)?;
            std::fs::write(data.join("recent.json"), text)
        });
        if saved.is_err() {
            self.note = Some("The list of recent projects could not be saved.".into());
        }
    }

    /// Takes in what the background has sent.
    pub fn receive(&mut self) {
        while let Ok(message) = self.receive.try_recv() {
            self.take(message);
        }
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Looked(Ok(found)) => {
                self.out = self.proposed(&found.source);
                self.choosing = false;
                self.found = Some(found);
                self.go(Screen::Found);
            }
            Message::Looked(Err(why)) => {
                self.go(Screen::Wrong);
                self.cannot_open = why.contains("os error");
                self.note = Some(logic::plain_error(&why));
            }
            Message::Large(folder) => self.ask(
                folder,
                format!(
                    "It holds more than {} files and folders, so it may be more than one app.",
                    work::LARGE
                ),
            ),
            Message::NoModel => self.no_model = true,
            Message::Progress(event) => self.working.take(&event),
            Message::Done(done) => {
                self.job = None;
                match *done {
                    Ok(done) => {
                        let at = logic::addresses(&done.report);
                        self.parts = done.parts;
                        self.show_report(done.report);
                        self.remember(format!(
                            "Web addresses with real code: {} of {}",
                            at.working, at.found
                        ));
                    }
                    Err(why) => {
                        self.go(Screen::Found);
                        self.note =
                            Some(format!("It did not finish: {}", logic::plain_error(&why)));
                    }
                }
            }
        }
    }

    /// Shows one left function: the C# beside the Rust.
    pub fn read_code(&mut self, left: &Left) {
        let Some(found) = &self.found else { return };
        let (old, values) = side::old(&found.source, left);
        let new = side::new(&self.out, left, &values);
        self.sheet = Some(Sheet::Code {
            title: left.name.clone(),
            old,
            new,
        });
    }

    pub fn open(&mut self, path: &Path) {
        if !path.exists() {
            self.note = Some("That file is not there.".into());
        } else {
            self.hand_over(path.as_os_str());
        }
    }

    /// Gives a file or an address to the computer's own program.
    pub fn hand_over(&mut self, what: &OsStr) {
        if (self.opener)(what).is_err() {
            self.note = Some("The computer could not open it.".into());
        }
    }

    pub fn run_app(&mut self, context: &egui::Context) {
        self.stop_running();
        self.run_failed = None;
        self.run_errors.clear();
        let source = self.found.as_ref().map(|f| f.source.clone());
        self.ran = (source.unwrap_or_default(), self.out.clone());
        let started = (self.runner)(&self.out).and_then(|command| {
            work::start_app(command, context)
                .map_err(|_| "It could not be started. Is Rust installed?".into())
        });
        match started {
            Ok(running) => self.running = Some(running),
            Err(why) => self.run_failed = Some(why),
        }
    }

    /// `127.0.0.1:port` of the started app, once it listens.
    pub fn address(&self) -> Option<String> {
        self.running.as_ref()?.address.lock().ok()?.clone()
    }

    pub fn stop_running(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop();
        }
    }

    /// Notices an app that ended by itself.
    pub fn watch_running(&mut self) {
        let ended = self
            .running
            .as_mut()
            .is_some_and(|r| !matches!(r.child.try_wait(), Ok(None)));
        if ended && let Some(running) = self.running.take() {
            self.run_errors = running.last_words();
            self.run_failed = Some(logic::why_it_ended(&self.run_errors));
        }
    }

    pub fn has_details(&self) -> bool {
        self.run_errors.iter().any(|l| !l.trim().is_empty())
    }

    pub fn show_details(&mut self) {
        let (source, out) = &self.ran;
        let lines = details::safe(&self.run_errors, source, out).unwrap_or_else(|| {
            vec![
                "Nothing is shown: your code and settings could not all be read to hide \
                 their values."
                    .into(),
            ]
        });
        self.sheet = Some(Sheet::Details(lines));
    }

    /// The list of what is left, as a table.
    fn table(&self) -> String {
        let source = self.found.as_ref().map(|f| f.source.as_path());
        list::csv(&self.causes, source.unwrap_or(Path::new("")))
    }

    pub fn copy_list(&mut self, context: &egui::Context) {
        context.copy_text(self.table());
        let count: usize = self.causes.iter().map(|c| c.functions.len()).sum();
        self.note = Some(format!("Copied the list of {count} functions."));
    }

    pub fn save_list(&mut self) {
        let Some(folder) = (self.pick)("Choose where to save the list") else {
            return;
        };
        self.note = Some(match list::save(&folder, &self.table()) {
            Ok(path) => format!("Saved: {}", logic::wrappable(&path.to_string_lossy())),
            Err(_) => "The list could not be saved there. Choose another folder.".into(),
        });
    }

    /// Before the window goes: a run is stopped and waited for, so that it
    /// leaves no half-written state behind.
    pub fn close(&mut self) {
        self.stop();
        if let Some(job) = self.job.take() {
            job.wait();
        }
        self.stop_running();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(source: &Path) -> Found {
        Found {
            source: source.to_owned(),
            routes: 1,
            tables: 0,
            functions: 2,
            files: 1,
        }
    }

    #[test]
    fn what_was_found_proposes_a_folder_beside_the_app_and_never_inside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().canonicalize().unwrap().join("shop");
        std::fs::create_dir(&source).unwrap();
        let mut app = App::new();
        app.recent.clear();

        app.take(Message::Looked(Ok(found(&source))));
        assert_eq!(app.screen, Screen::Found);
        assert_eq!(app.out, source.with_file_name("shop-rs"));

        app.set_out(&source);
        assert!(app.note.as_deref().unwrap().contains("inside your app"));
        assert_eq!(app.out, source.with_file_name("shop-rs"));
    }

    #[test]
    fn a_folder_that_is_no_app_says_why_and_a_failed_run_goes_back() {
        let mut app = App::new();
        app.take(Message::Looked(Err("no C# here".into())));
        assert_eq!(
            (app.screen, app.note.as_deref()),
            (Screen::Wrong, Some("no C# here"))
        );

        app.take(Message::Done(Box::new(Err("disk full".into()))));
        assert_eq!(app.screen, Screen::Found);
        assert!(app.note.unwrap().contains("disk full"));
    }
}
