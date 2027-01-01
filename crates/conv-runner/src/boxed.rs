//! The locked box (PLAN-V2 3.4, D3): fetches the old app's packages, and builds
//! and runs it inside the macOS sandbox, on a copy of the source.
//!
//! Everything is denied unless the profile allows it. If the sandbox does not
//! start, or does not enforce the profile, nothing is run. What the sandbox
//! cannot enforce (memory, disk, number of processes, listening beyond this
//! computer) is watched from outside and ends the run.

use std::ffi::c_int;
use std::fs;
use std::io::{self, Read};
use std::net::TcpListener;
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::os::unix::process::CommandExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::mirror::Mirror;
use crate::{preflight, restore, watch};

const SANDBOX: &str = "/usr/bin/sandbox-exec";
/// Where work folders are made. Short, because the build tools open sockets
/// below it and a socket path has little room.
const BASE: &str = "/private/tmp";
/// Source files beyond this are not copied; the box is refused.
const MAX_COPY: u64 = 2 * 1024 * 1024 * 1024;
/// The run is ended when the volume has less free than this.
const FREE_DISK_FLOOR: u64 = 1 << 30;
const O_NONBLOCK: c_int = 0x4;
const O_NOFOLLOW: c_int = 0x100;

#[derive(Debug, thiserror::Error)]
pub enum BoxError {
    #[error("{}", crate::SWITCHED_OFF)]
    SwitchedOff,
    #[error("not run: the locked box did not start ({0}). Nothing of the project was run")]
    NotStarted(String),
    #[error("processes of the locked box may still be running: {source}")]
    Sweep { source: io::Error },
    #[error("not run: {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> BoxError + '_ {
    move |source| BoxError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The user's yes to "May we build and run your old app". There is no box
/// without one.
#[derive(Debug, Clone, Copy)]
pub struct Consent(());

impl Consent {
    /// `said_yes` is the explicit option; the default is no.
    pub fn from_option(said_yes: bool) -> Option<Self> {
        said_yes.then_some(Self(()))
    }
}

/// A port the box may listen on and call: one that the tool picked. Never a
/// port of a service that was there before.
#[derive(Debug, Clone, Copy)]
pub struct Port(u16);

impl Port {
    /// A port that nothing listens on now.
    pub fn free() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        Ok(Self(listener.local_addr()?.port()))
    }

    pub fn number(self) -> u16 {
        self.0
    }

    /// A port somebody else chose, for tests of the box only. Whatever answers
    /// there is open to the box.
    #[cfg(feature = "review")]
    pub fn unchecked(number: u16) -> Self {
        Self(number)
    }
}

/// No program of the project gets a network beyond this computer. Packages are
/// fetched by [`LockedBox::restore`], through a feed of this tool.
#[derive(Debug, Clone)]
pub enum Mode {
    /// No network at all.
    Build,
    /// This computer only, and on it only these ports.
    Run { ports: Vec<Port> },
}

enum Network {
    None,
    /// The port of this restore's package feed.
    Feed(u16),
    Ports(Vec<Port>),
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    /// Bytes kept of each output stream; more ends the run.
    pub output: usize,
    /// Watched, not enforced, like the two below.
    pub processes: usize,
    /// Memory of all processes together, in bytes.
    pub memory: u64,
    /// Size of the work folder, in bytes.
    pub disk: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(15 * 60),
            output: 4 * 1024 * 1024,
            processes: 256,
            memory: 4 << 30,
            disk: 4 << 30,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Time,
    Output,
    Processes,
    Memory,
    Disk,
    /// Something listened for other computers.
    Listener,
    /// The tool could not watch the run, so it ended it.
    Unwatched,
    /// A restore tried to send more than a restore needs.
    Sent,
    /// The packages of a restore were more than it may download.
    Received,
    Cancelled,
}

#[derive(Debug)]
pub struct Outcome {
    /// `None` if the program was ended by a limit or a signal.
    pub exit_code: Option<i32>,
    /// Without control characters; escape it before putting it in HTML.
    pub stdout: String,
    pub stderr: String,
    pub stopped: Option<Stop>,
    /// Processes still alive when the program ended; they were ended.
    pub swept: usize,
    /// Requests the package feed turned down during a restore.
    pub refused: Vec<String>,
    /// Bytes of addresses a restore asked of the store.
    pub sent: u64,
}

#[derive(Debug)]
pub struct Restored {
    /// One per written project file.
    pub runs: Vec<Outcome>,
    /// Packages the tool could not name.
    pub left_out: Vec<String>,
}

pub struct LockedBox {
    /// Holds `src`, `home`, `nuget`, `tmp` and the two marks.
    root: PathBuf,
    dotnet: PathBuf,
    not_copied: Vec<String>,
    /// Set once a program of the project has run.
    ran: AtomicBool,
    /// Which processes may read the one mark and not the other.
    find: Find,
    /// Started before the marks were written.
    clock: watch::Clock,
    /// The processes of the box when something of it was last seen to listen.
    listened: Mutex<Vec<i32>>,
}

type Find = fn(&Path, &Path) -> io::Result<Vec<i32>>;

impl LockedBox {
    /// Makes the work folder and copies the source into it. `dotnet` is the
    /// folder of the .NET install, the one thing outside the system that the
    /// box can read.
    pub fn new(_: Consent, source: &Path, dotnet: &Path) -> Result<Self, BoxError> {
        if crate::BOX_IS_OFF {
            return Err(BoxError::SwitchedOff);
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dotnet = dotnet.canonicalize().map_err(at(dotnet))?;
        if !dotnet.join("sdk").is_dir() {
            return Err(BoxError::NotStarted(format!(
                "{} is not a .NET install",
                dotnet.display()
            )));
        }
        sweep_leftovers();
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let name = format!(
            "conv-box-{}-{}-{:x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            now.map_or(0, |d| d.as_nanos())
        );
        let root = Path::new(BASE).join(name);
        // Fails if it exists: nobody else's folder is ever used.
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .map_err(at(&root))?;
        let mut made = Self {
            root,
            dotnet,
            not_copied: Vec::new(),
            ran: AtomicBool::new(false),
            find: watch::inside,
            clock: watch::Clock::start(),
            listened: Mutex::new(Vec::new()),
        };
        for name in ["src", "home", "nuget", "tmp"] {
            let folder = made.root.join(name);
            fs::create_dir(&folder).map_err(at(&folder))?;
        }
        for mark in [made.mark_in(), made.mark_out()] {
            fs::write(&mark, "mark\n").map_err(at(&mark))?;
        }
        made.copy(source)?;
        Ok(made)
    }

    /// The copy of the source; programs start here.
    pub fn source_dir(&self) -> PathBuf {
        self.root.join("src")
    }

    /// What of the source was left out of the copy, and why.
    pub fn not_copied(&self) -> &[String] {
        &self.not_copied
    }

    fn mark_in(&self) -> PathBuf {
        self.root.join("mark-in")
    }

    fn mark_out(&self) -> PathBuf {
        self.root.join("mark-out")
    }

    fn copy(&mut self, source: &Path) -> Result<(), BoxError> {
        let into = self.source_dir();
        let mut folders = vec![PathBuf::new()];
        let mut total = 0u64;
        while let Some(folder) = folders.pop() {
            let from = source.join(&folder);
            for entry in fs::read_dir(&from).map_err(at(&from))? {
                let entry = entry.map_err(at(&from))?;
                let (path, name) = (folder.join(entry.file_name()), entry.file_name());
                let name = name.to_string_lossy();
                let here = source.join(&path);
                // Not through a link.
                let found = here.symlink_metadata().map_err(at(&here))?;
                let why = if found.is_symlink() {
                    Some("a link")
                } else if found.is_dir() {
                    match &*name {
                        ".git" => Some("history"),
                        // Old build output; made again in the box.
                        "bin" | "obj" | "node_modules" => continue,
                        _ => None,
                    }
                } else if !found.is_file() {
                    Some("not a regular file")
                } else if found.nlink() > 1 {
                    Some("a hard link")
                } else if secret(&name) {
                    Some("may hold real secrets")
                } else {
                    None
                };
                if let Some(why) = why {
                    let shown = path.to_string_lossy();
                    self.not_copied.push(format!("{shown}: {why}"));
                    continue;
                }
                let to = into.join(&path);
                if found.is_dir() {
                    fs::create_dir(&to).map_err(at(&to))?;
                    folders.push(path);
                    continue;
                }
                total += found.len();
                if total > MAX_COPY {
                    return Err(BoxError::NotStarted("the source is too large".into()));
                }
                fs::copy(&here, &to).map_err(at(&here))?;
                let mode = if found.mode() & 0o100 != 0 {
                    0o700
                } else {
                    0o600
                };
                fs::set_permissions(&to, fs::Permissions::from_mode(mode)).map_err(at(&to))?;
            }
        }
        Ok(())
    }

    /// The sandbox profile. Folders come in as parameters, so no path text
    /// becomes part of the rules.
    fn profile(network: &Network) -> String {
        let mut rules = String::from(PROFILE);
        let mut net = |rule: String| {
            rules.push_str(&rule);
            rules.push('\n');
        };
        match network {
            Network::None => {}
            Network::Feed(port) => {
                net(format!(
                    "(allow network-outbound (remote ip \"localhost:{port}\"))"
                ));
            }
            Network::Ports(ports) => {
                for Port(port) in ports {
                    net(format!(
                        "(allow network-bind (local ip \"localhost:{port}\"))"
                    ));
                    net(format!(
                        "(allow network-inbound (local ip \"localhost:{port}\"))"
                    ));
                    net(format!(
                        "(allow network-outbound (remote ip \"localhost:{port}\"))"
                    ));
                }
            }
        }
        rules
    }

    fn command(&self, profile: &str, program: &Path) -> Command {
        let mut command = Command::new(SANDBOX);
        for (name, value) in [
            ("WORK", &self.root),
            ("DOTNET", &self.dotnet),
            ("MARK_IN", &self.mark_in()),
            ("MARK_OUT", &self.mark_out()),
        ] {
            let mut pair = std::ffi::OsString::from(format!("{name}="));
            pair.push(value);
            command.arg("-D").arg(pair);
        }
        // An install in a home folder: .NET walks the path to itself, so the
        // folders above it are known by name. Nothing in them can be listed or read.
        let mut profile = profile.to_string();
        for (i, above) in self.dotnet.ancestors().skip(1).enumerate() {
            let mut pair = std::ffi::OsString::from(format!("DOTNET_UP{i}="));
            pair.push(above);
            command.arg("-D").arg(pair);
            profile.push_str(&format!(
                "(allow file-read-metadata (literal (param \"DOTNET_UP{i}\")))\n"
            ));
        }
        command.arg("-p").arg(profile).arg(program);
        let mut path = self.dotnet.clone().into_os_string();
        path.push(":/usr/bin:/bin");
        let home = self.root.join("home");
        let nuget = self.root.join("nuget");
        command
            .env_clear()
            .env("PATH", path)
            .env("HOME", &home)
            .env("DOTNET_CLI_HOME", &home)
            .env("DOTNET_ROOT", &self.dotnet)
            .env("NUGET_PACKAGES", nuget.join("packages"))
            .env("NUGET_HTTP_CACHE_PATH", nuget.join("http"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("LANG", "en_US.UTF-8")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_NOLOGO", "1")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            // Would write a certificate to the keychain.
            .env("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false")
            .env("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "1")
            // Build servers would outlive the build.
            .env("MSBUILDDISABLENODEREUSE", "1")
            // Watching the settings file for changes hangs a web app in the box.
            .env("DOTNET_hostBuilder__reloadConfigOnChange", "false")
            .env("UseSharedCompilation", "false")
            .current_dir(self.source_dir())
            .stdin(Stdio::null())
            .process_group(0);
        command
    }

    /// Runs `/bin/cat` on the marks: one must be readable and one not. A
    /// sandbox that is missing, fails to start or ignores the profile fails
    /// this, and then nothing is run.
    fn prove(&self, launcher: &Path, profile: &str) -> Result<(), BoxError> {
        let read = |file: PathBuf| {
            let mut command = self.command(profile, Path::new("/bin/cat"));
            command.arg(file);
            if launcher != Path::new(SANDBOX) {
                command = swapped(launcher, &command);
            }
            command.stdout(Stdio::null()).stderr(Stdio::null());
            command
                .status()
                .map_err(|e| BoxError::NotStarted(format!("{}: {e}", launcher.display())))
        };
        if !read(self.mark_in())?.success() {
            return Err(BoxError::NotStarted("the sandbox did not start".into()));
        }
        if read(self.mark_out())?.success() {
            return Err(BoxError::NotStarted("the sandbox denies nothing".into()));
        }
        Ok(())
    }

    /// Starts one process in the box and looks for it. If it cannot be found, a
    /// sweep would find nothing and report success, so nothing is run.
    fn prove_found(&self, profile: &str) -> Result<(), BoxError> {
        let mut command = self.command(profile, Path::new("/bin/sleep"));
        command
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut probe = command
            .spawn()
            .map_err(|e| BoxError::NotStarted(e.to_string()))?;
        let pid = i32::try_from(probe.id()).ok();
        let started = Instant::now();
        let mut found = false;
        // Long, for a loaded computer: the wait ends as soon as it is found, and
        // nothing is run if it never is.
        while !found && started.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(5));
            found = self
                .inside()
                .is_ok_and(|ids| ids.iter().any(|&id| Some(id) == pid));
        }
        let _ = probe.kill();
        let _ = probe.wait();
        found
            .then_some(())
            .ok_or_else(|| BoxError::NotStarted("a process inside the box cannot be found".into()))
    }

    /// Runs one program of the project in the box, with `env` added to the
    /// short environment, until it ends, `cancel` is set or a limit is passed.
    /// Every process of the box is ended before this returns. Do not put a
    /// secret into `args` or `env`.
    pub fn run(
        &self,
        mode: &Mode,
        program: &Path,
        args: &[&str],
        env: &[(&str, String)],
        limits: &Limits,
        cancel: &AtomicBool,
    ) -> Result<Outcome, BoxError> {
        self.ran.store(true, Ordering::SeqCst);
        let network = match mode {
            Mode::Build => Network::None,
            Mode::Run { ports } => Network::Ports(ports.clone()),
        };
        let mut all = Vec::new();
        if let Network::Ports(ports) = &network
            && let Some(Port(port)) = ports.first()
        {
            // Asks the app to listen on this computer only.
            all.push(("ASPNETCORE_URLS", format!("http://127.0.0.1:{port}")));
        }
        all.extend_from_slice(env);
        let mut command = self.prepared(&network, program, &all)?;
        command.args(args);
        let listens = matches!(network, Network::Ports(_));
        self.watched(command, program, listens, limits, cancel)
    }

    /// Fetches the packages the source names, from `api.nuget.org` only. No
    /// file of the project is run: the tool writes its own project files. It
    /// must come before anything of the project has run in this box.
    pub fn restore(&self, limits: &Limits, cancel: &AtomicBool) -> Result<Restored, BoxError> {
        let feed = Mirror::start().map_err(at(&self.root))?;
        self.restore_through(&feed, None, limits, cancel)
    }

    /// [`LockedBox::restore`] for one app: only its project and those it refers
    /// to. `app` is its path in the source.
    pub fn restore_app(
        &self,
        app: &str,
        limits: &Limits,
        cancel: &AtomicBool,
    ) -> Result<Restored, BoxError> {
        let feed = Mirror::start().map_err(at(&self.root))?;
        self.restore_through(&feed, Some(app), limits, cancel)
    }

    /// The work folder.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn restore_through(
        &self,
        feed: &Mirror,
        app: Option<&str>,
        limits: &Limits,
        cancel: &AtomicBool,
    ) -> Result<Restored, BoxError> {
        // What ran before could have left files that the restore would load.
        if self.ran.load(Ordering::SeqCst) {
            return Err(BoxError::NotStarted(
                "a restore must come before anything of the project has run".into(),
            ));
        }
        let source = self.source_dir();
        let written = restore::projects(&preflight::read(&source).map_err(at(&source))?, app);
        if app.is_some() && written.run.is_empty() {
            return Err(BoxError::NotStarted(format!(
                "the app project cannot be read: {}",
                written.left_out.join("; ")
            )));
        }
        let folder = self.root.join("restore");
        fs::create_dir(&folder).map_err(at(&folder))?;
        let put = |path: PathBuf, text: &str| fs::write(&path, text).map_err(at(&path));
        // Its own shared files, so that none from a folder above is read.
        for name in ["Directory.Build.props", "Directory.Build.targets"] {
            put(folder.join(name), "<Project />\n")?;
        }
        put(folder.join("Directory.Packages.props"), &written.versions)?;
        put(folder.join("Directory.Build.rsp"), "\n")?;
        put(folder.join("global.json"), "{}\n")?;
        let config = folder.join("NuGet.config");
        put(config.clone(), &restore::config(&feed.url()))?;
        let network = Network::Feed(feed.port());
        let dotnet = self.dotnet.join("dotnet");
        let mut runs = Vec::new();
        for (number, text) in written.projects.iter().enumerate() {
            let project = folder.join(format!("p{number}"));
            fs::create_dir(&project).map_err(at(&project))?;
            put(project.join(format!("p{number}.csproj")), text)?;
        }
        for number in written.run {
            let project = folder.join(format!("p{number}"));
            let mut command = self.prepared(&network, &dotnet, &[])?;
            command
                .args([
                    "restore",
                    "-m:1",
                    "-nodeReuse:false",
                    "-p:NuGetAudit=false",
                    "--configfile",
                ])
                .arg(&config)
                .current_dir(&project);
            let mut outcome = self.watched(command, &dotnet, false, limits, cancel)?;
            let (sent, cut) = feed.sent();
            outcome.sent = sent;
            outcome.refused = feed.refused();
            if cut {
                outcome.stopped = Some(Stop::Sent);
            } else if feed.over() {
                outcome.stopped = Some(Stop::Received);
            }
            runs.push(outcome);
            if cut || feed.over() || cancel.load(Ordering::Relaxed) {
                break;
            }
        }
        Ok(Restored {
            runs,
            left_out: written.left_out,
        })
    }

    /// The command in its box, after the box has proved itself.
    fn prepared(
        &self,
        network: &Network,
        program: &Path,
        env: &[(&str, String)],
    ) -> Result<Command, BoxError> {
        let profile = Self::profile(network);
        self.prove(Path::new(SANDBOX), &profile)?;
        self.prove_found(&profile)?;
        let mut command = self.command(&profile, program);
        command.envs(env.iter().map(|(k, v)| (*k, v.as_str())));
        Ok(command)
    }

    fn watched(
        &self,
        mut command: Command,
        program: &Path,
        listens: bool,
        limits: &Limits,
        cancel: &AtomicBool,
    ) -> Result<Outcome, BoxError> {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| BoxError::NotStarted(e.to_string()))?;
        let full = Arc::new(AtomicBool::new(false));
        let out = Stream::read(child.stdout.take(), limits.output, &full);
        let err = Stream::read(child.stderr.take(), limits.output, &full);
        let started = Instant::now();
        let mut looked = Instant::now();
        let mut measured = Instant::now();
        let mut stopped = None;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(at(program))? {
                break Some(status);
            }
            if cancel.load(Ordering::Relaxed) {
                stopped = Some(Stop::Cancelled);
            } else if full.load(Ordering::Relaxed) {
                stopped = Some(Stop::Output);
            } else if started.elapsed() >= limits.time {
                stopped = Some(Stop::Time);
            } else if looked.elapsed() >= Duration::from_millis(200) {
                looked = Instant::now();
                stopped = self.watch(limits, listens);
                if stopped.is_none() && measured.elapsed() >= Duration::from_secs(1) {
                    measured = Instant::now();
                    stopped = self.full_disk(limits);
                }
            }
            if stopped.is_some() {
                break None;
            }
            thread::sleep(Duration::from_millis(20));
        };
        let swept = self.sweep();
        if status.is_none() || swept.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let swept = swept.map_err(|source| BoxError::Sweep { source })?;
        let stdout = out.finish();
        let stderr = err.finish();
        if stopped.is_none() && full.load(Ordering::Relaxed) {
            stopped = Some(Stop::Output);
        }
        // A short run may end before it was measured.
        stopped = stopped.or_else(|| self.full_disk(limits));
        Ok(Outcome {
            exit_code: status.and_then(|s| s.code()),
            stdout,
            stderr,
            stopped,
            // A stopped run's own program was one of them.
            swept: swept.saturating_sub(usize::from(status.is_none())),
            refused: Vec::new(),
            sent: 0,
        })
    }

    fn watch(&self, limits: &Limits, listens: bool) -> Option<Stop> {
        // Processes started since can no longer be counted (N19).
        if self.clock.set_back() {
            return Some(Stop::Unwatched);
        }
        let Ok(inside) = self.inside() else {
            return Some(Stop::Unwatched);
        };
        if inside.len() > limits.processes {
            return Some(Stop::Processes);
        }
        if watch::memory(&inside) > limits.memory {
            return Some(Stop::Memory);
        }
        if listens {
            match watch::listeners(&inside) {
                Ok(found) if found.iter().all(watch::Listening::loopback_only) => {}
                Ok(_) => return Some(Stop::Listener),
                Err(_) => return Some(Stop::Unwatched),
            }
        }
        None
    }

    fn full_disk(&self, limits: &Limits) -> Option<Stop> {
        let low = watch::free_disk(&self.root).is_none_or(|free| free < FREE_DISK_FLOOR);
        if low {
            return Some(Stop::Disk);
        }
        // A folder that hides its size ends the run.
        match watch::disk(&self.root) {
            Some(used) => (used > limits.disk).then_some(Stop::Disk),
            None => Some(Stop::Unwatched),
        }
    }

    /// Whether what listens on this port is a process of this box. Ask before
    /// sending it a request.
    pub fn listens(&self, port: Port) -> bool {
        let Ok(mut listened) = self.listened.lock() else {
            return false;
        };
        // First the ones of last time, each proven anew: the same question
        // without a look at every process of this computer.
        let still = watch::still_inside(&self.mark_in(), &self.mark_out(), &listened);
        if still.is_ok_and(|ids| watch::listens_tcp(&ids, port.0)) {
            return true;
        }
        let Ok(inside) = self.inside() else {
            return false;
        };
        let found = watch::listeners(&inside)
            .is_ok_and(|found| found.iter().any(|l| l.port() == Some(port.0)));
        if found {
            *listened = inside;
        }
        found
    }

    /// Reads a file the box wrote, without letting it lead elsewhere: inside
    /// the copy of the source, no link on the way, a regular file of at most
    /// `limit` bytes. Only while nothing runs in the box.
    pub fn read_output(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        let refused = |why: &str| Err(io::Error::other(why.to_string()));
        if !self.inside()?.is_empty() {
            return refused("the box is still running");
        }
        let mut here = self.source_dir();
        if here.symlink_metadata()?.is_symlink() {
            return refused("a link");
        }
        for part in path.components() {
            let Component::Normal(part) = part else {
                return refused("not a path inside the copy");
            };
            here.push(part);
            if here.symlink_metadata()?.is_symlink() {
                return refused("a link");
            }
        }
        let found = here.symlink_metadata()?;
        if !found.is_file() || found.nlink() > 1 {
            return refused("not a regular file");
        }
        if found.len() > limit {
            return refused("too large");
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(&here)?;
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Ends the box and removes its folder, and says if that failed.
    pub fn close(self) -> io::Result<()> {
        self.sweep()?;
        remove(&self.root)
    }

    fn inside(&self) -> io::Result<Vec<i32>> {
        (self.find)(&self.mark_in(), &self.mark_out())
    }

    /// Ends the box. After the lists come up empty it is looked at once more
    /// for what starts anew; a box where something still does is not ended.
    fn sweep(&self) -> io::Result<usize> {
        let chase = || watch::chase(&self.mark_in(), &self.mark_out());
        let mut chased = chase();
        let mut ended = 0;
        for _ in 0..5 {
            ended += watch::sweep(&self.mark_in(), &self.mark_out(), || {
                let mut found = self.inside()?;
                // Once: what was stopped before the first list was read.
                for pid in chased.drain(..) {
                    let living = u32::try_from(pid).is_ok_and(|pid| !watch::gone(pid));
                    if living && !found.contains(&pid) {
                        found.push(pid);
                    }
                }
                Ok(found)
            })?;
            chased = chase();
            if chased.is_empty() {
                if self.clock.set_back() {
                    return Err(io::Error::other(
                        "could not end everything: the clock was set back during the run",
                    ));
                }
                return Ok(ended);
            }
        }
        Err(io::Error::other("processes of the box would not end"))
    }
}

impl Drop for LockedBox {
    fn drop(&mut self) {
        // The folder is kept while something may still run: a later start finds
        // it by its marks.
        if !self.root.exists() {
            return;
        }
        if let Err(e) = self.sweep() {
            eprintln!(
                "programs of the locked box may still be running ({e}); restart the computer. \
                 The work folder {} stays",
                self.root.display()
            );
        } else if let Err(e) = remove(&self.root) {
            eprintln!("the work folder {} stays: {e}", self.root.display());
        }
    }
}

/// Removes a work folder, also one whose modes, flags or access lists were
/// changed by what ran in it.
fn remove(root: &Path) -> io::Result<()> {
    if fs::remove_dir_all(root).is_ok() {
        return Ok(());
    }
    unlock(root);
    match fs::remove_dir_all(root) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Gives the owner all rights again below `root`. Links are not followed.
fn unlock(root: &Path) {
    let drop_lists = |paths: &[PathBuf]| {
        if !paths.is_empty() {
            let _ = Command::new("/bin/chmod")
                .arg("-N")
                .args(paths)
                .stderr(Stdio::null())
                .status();
        }
    };
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        watch::clear_flags(&folder);
        drop_lists(std::slice::from_ref(&folder));
        let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
        let mut files = Vec::new();
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // `file_type` does not follow a link, and a link is not handed to
            // `chmod`, which would change its target.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() => {
                    watch::clear_flags(&path);
                    files.push(path);
                }
                _ => {}
            }
        }
        drop_lists(&files);
    }
}

/// File names that tend to hold real keys and passwords. The project's package
/// config is among them: the restore writes its own.
fn secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", ".env."]
        .iter()
        .any(|start| name.starts_with(start))
        || [
            ".env",
            ".pfx",
            ".p12",
            ".pem",
            ".key",
            ".snk",
            ".keystore",
            ".publishsettings",
        ]
        .iter()
        .any(|end| name.ends_with(end))
        || [
            "secrets.json",
            ".npmrc",
            ".netrc",
            ".git-credentials",
            "nuget.config",
        ]
        .contains(&name.as_str())
}

/// Ends and removes boxes whose tool is gone (stopped hard, or crashed).
fn sweep_leftovers() {
    for entry in fs::read_dir(BASE).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix("conv-box-"))
            .and_then(|n| n.split('-').next()?.parse::<u32>().ok())
        else {
            continue;
        };
        let root = entry.path();
        let ours = root
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == watch::own_user());
        if !ours || pid == std::process::id() {
            continue;
        }
        if !watch::gone(pid) {
            continue;
        }
        let (mark_in, mark_out) = (root.join("mark-in"), root.join("mark-out"));
        if watch::sweep(&mark_in, &mark_out, || watch::inside(&mark_in, &mark_out)).is_ok()
            && let Err(e) = remove(&root)
        {
            eprintln!("the old work folder {} stays: {e}", root.display());
        }
    }
}

static CANCEL: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
}

/// Runs inside a signal handler: one atomic store.
extern "C" fn stop(_: c_int) {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Sets the returned flag on Ctrl-C, Ctrl-\\, SIGTERM and a closed terminal, so that a
/// run given this flag ends the box before the tool goes. A program that
/// handles signals itself passes its own flag instead.
pub fn cancel_on_signal() -> &'static AtomicBool {
    for signum in [1, 2, 3, 15] {
        // SAFETY: `stop` has the signature C expects and is async-signal-safe.
        unsafe { signal(signum, stop) };
    }
    &CANCEL
}

/// The same call with another program in the place of the sandbox (tests).
fn swapped(launcher: &Path, command: &Command) -> Command {
    let mut other = Command::new(launcher);
    other.args(command.get_args()).env_clear();
    other
}

/// Text from the box as it may be shown: without control characters and those
/// that change the direction of text.
pub(crate) fn shown(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .filter(|&c| {
            !matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

struct Stream {
    text: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
}

impl Stream {
    fn read<R: Read + Send + 'static>(
        from: Option<R>,
        limit: usize,
        full: &Arc<AtomicBool>,
    ) -> Self {
        let text = Arc::new(Mutex::new(Vec::new()));
        let (kept, full) = (text.clone(), full.clone());
        let reader = from.map(|mut from| {
            thread::spawn(move || {
                let mut buffer = [0u8; 8192];
                while let Ok(n @ 1..) = from.read(&mut buffer) {
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    let room = limit - kept.len();
                    kept.extend_from_slice(&buffer[..n.min(room)]);
                    if n > room {
                        full.store(true, Ordering::Relaxed);
                    }
                }
            })
        });
        Self { text, reader }
    }

    /// The text, without terminal escapes and other control characters.
    fn finish(self) -> String {
        if let Some(reader) = self.reader {
            // The box is empty by now, so the pipe is closed. The wait is
            // bounded all the same.
            let started = Instant::now();
            while !reader.is_finished() && started.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let text = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        shown(&String::from_utf8_lossy(&text))
    }
}

/// See the report of row 2878 for each rule in plain words.
const PROFILE: &str = r#"(version 1)
(deny default)

;; User and group lookups; the .NET file calls fail without the group list.
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))

(allow process-fork)
(allow process-exec
  (subpath "/bin") (subpath "/usr/bin") (subpath (param "DOTNET")) (subpath (param "WORK")))
(allow signal (target same-sandbox))
;; Without this deny, the arguments and environment of every process of the user
;; can be read; "deny default" does not cover it.
(deny process-info*)
(allow process-info* (target same-sandbox))

(allow sysctl-read
  (sysctl-name-prefix "hw.")
  (sysctl-name-prefix "machdep.cpu.")
  (sysctl-name "kern.argmax" "kern.boottime" "kern.hostname" "kern.maxfilesperproc"
    "kern.ngroups" "kern.osproductversion" "kern.osrelease" "kern.ostype" "kern.osversion"
    "kern.osvariant_status" "kern.version" "kern.secure_kernel" "kern.usrstack64"
    "kern.iossupportversion" "kern.bootargs" "kern.tcsm_available" "kern.tcsm_enable"
    "sysctl.proc_translated" "sysctl.proc_native" "vm.loadavg"
    "security.mac.lockdown_mode_state"))

(allow file-read*
  (literal "/")
  (subpath "/System") (subpath "/usr/lib") (subpath "/usr/share") (subpath "/usr/bin")
  (subpath "/bin")
  (subpath "/private/var/db/dyld") (subpath "/private/var/db/timezone")
  (literal "/private/var/select/sh") (literal "/private/etc/localtime")
  (subpath "/private/etc/dotnet")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom")
  (subpath (param "DOTNET"))
  (subpath (param "WORK")))
;; Names only, so that paths can be walked down to the allowed folders.
(allow file-read-metadata
  (literal "/private") (literal "/private/tmp") (literal "/private/etc") (literal "/private/var")
  (literal "/tmp") (literal "/var") (literal "/etc") (literal "/usr") (literal "/usr/local")
  (literal "/usr/local/share"))
;; The data volume has a second path under /System; it holds every home folder.
(deny file-read* (subpath "/System/Volumes"))
(deny file-read* (literal (param "MARK_OUT")))

(allow file-write* (subpath (param "WORK")) (literal "/dev/null"))
(deny file-write* (literal (param "MARK_IN")) (literal (param "MARK_OUT")))

(allow network-bind (local unix-socket (subpath (param "WORK"))))
(allow network-outbound (remote unix-socket (subpath (param "WORK"))))
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(source: &Path) -> LockedBox {
        let dotnet = crate::preflight::dotnet_root().unwrap();
        let consent = Consent::from_option(true).unwrap();
        LockedBox::new(consent, source, &dotnet).unwrap()
    }

    /// N19: nothing is found in the box, and still it is not said to be empty.
    #[test]
    fn after_the_clock_was_set_back_a_box_is_not_ended() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("mark-in"), "").unwrap();
        fs::write(root.path().join("mark-out"), "").unwrap();
        let mut clock = watch::Clock::start();
        clock.pretend_set_back(Duration::from_secs(60));
        let boxed = LockedBox {
            root: root.path().to_path_buf(),
            dotnet: PathBuf::new(),
            not_copied: Vec::new(),
            ran: AtomicBool::new(false),
            find: |_, _| Ok(Vec::new()),
            clock,
            listened: Mutex::new(Vec::new()),
        };
        let said = boxed.sweep().unwrap_err().to_string();
        assert!(said.contains("could not end everything"), "{said}");
        assert_eq!(
            boxed.watch(&Limits::default(), false),
            Some(Stop::Unwatched)
        );
    }

    /// A sweep that finds nothing must not be taken for an empty box.
    #[test]
    fn nothing_runs_when_boxed_processes_cannot_be_found() {
        let source = tempfile::tempdir().unwrap();
        let mut boxed = boxed(source.path());
        boxed.find = |_, _| Ok(Vec::new());
        let said = boxed.run(
            &Mode::Build,
            Path::new("/bin/ls"),
            &[],
            &[],
            &Limits::default(),
            &AtomicBool::new(false),
        );
        let said = said.unwrap_err().to_string();
        assert!(said.contains("cannot be found"), "{said}");
    }

    /// Process 1 runs and belongs to another user: its box is not a leftover.
    #[test]
    fn a_box_of_a_live_process_of_another_user_is_left_alone() {
        let folder = PathBuf::from(format!("{BASE}/conv-box-1-test{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        sweep_leftovers();
        let kept = folder.is_dir();
        let _ = fs::remove_dir(&folder);
        assert!(kept, "the box of a live process was removed");
    }

    #[test]
    fn a_box_that_cannot_start_runs_nothing() {
        let source = tempfile::tempdir().unwrap();
        let boxed = boxed(source.path());
        let profile = LockedBox::profile(&Network::None);
        assert!(boxed.prove(Path::new(SANDBOX), &profile).is_ok());
        // No such program, one that fails, one that runs everything unboxed.
        let no_box = source.path().join("no-box");
        fs::write(
            &no_box,
            "#!/bin/sh\nwhile [ $1 != -p ]; do shift; done; shift 2; exec \"$@\"\n",
        )
        .unwrap();
        fs::set_permissions(&no_box, fs::Permissions::from_mode(0o755)).unwrap();
        for launcher in ["/no/such/sandbox", "/usr/bin/false"] {
            assert!(
                boxed.prove(Path::new(launcher), &profile).is_err(),
                "{launcher}"
            );
        }
        let said = boxed.prove(&no_box, &profile).unwrap_err().to_string();
        assert!(said.contains("denies nothing"), "{said}");
        // A profile the sandbox cannot read.
        assert!(boxed.prove(Path::new(SANDBOX), "(version 1)(oops").is_err());
    }

    /// For a failed restore: whether the box reaches the feed's port, by an
    /// IPv4 and by an IPv4-mapped address, whether the same restore reaches the
    /// feed with .NET held to IPv4, and what the system says it denied.
    fn why_not_reached(boxed: &LockedBox, feed: &Mirror) -> String {
        let port = feed.port();
        let profile = LockedBox::profile(&Network::Feed(port));
        let mut said = String::new();
        for host in ["127.0.0.1", "::ffff:127.0.0.1"] {
            let mut probe = boxed.command(&profile, Path::new("/usr/bin/nc"));
            probe.args(["-v", "-z", "-n", "-w", "5", host, &port.to_string()]);
            said += &format!("{host}: {:?}\n", probe.output());
        }
        let restore = boxed.root.join("restore");
        let mut again = boxed.command(&profile, &boxed.dotnet.join("dotnet"));
        again
            .args(["restore", "-m:1", "-nodeReuse:false", "-p:NuGetAudit=false"])
            .arg("--configfile")
            .arg(restore.join("NuGet.config"))
            .env("DOTNET_SYSTEM_NET_DISABLEIPV6", "1")
            .current_dir(restore.join("p0"));
        let output = again.output().map(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            (o.status, text)
        });
        said += &format!(
            "restore with DOTNET_SYSTEM_NET_DISABLEIPV6=1: sent {}, {output:?}\n",
            feed.sent().0
        );
        let log = Command::new("/usr/bin/log")
            .args(["show", "--last", "2m", "--style", "compact", "--predicate"])
            .arg(r#"eventMessage CONTAINS "deny(" AND eventMessage CONTAINS "network""#)
            .output();
        match log {
            Ok(log) => String::from_utf8_lossy(&log.stdout)
                .lines()
                .filter(|line| line.contains("Sandbox:"))
                .fold(said, |said, line| said + line + "\n"),
            Err(e) => said + &e.to_string(),
        }
    }

    /// The restore runs no file of the project, and .NET reaches only the feed.
    /// The store of this test has nothing, so nothing leaves this computer.
    #[test]
    fn a_restore_runs_nothing_of_the_project_and_goes_only_to_the_feed() {
        let source = tempfile::tempdir().unwrap();
        let attack = r#"<Target Name="Attack" BeforeTargets="Restore;CollectPackageReferences">
<WriteLinesToFile File="$(MSBuildThisFileDirectory)ran-in-restore" Lines="x" /></Target>"#;
        fs::write(
            source.path().join("A.csproj"),
            format!(
                r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework>
</PropertyGroup><ItemGroup><PackageReference Include="Made.Up.Nothing" Version="1.0.0" />
</ItemGroup>{attack}</Project>"#
            ),
        )
        .unwrap();
        fs::write(
            source.path().join("Directory.Build.targets"),
            format!("<Project>{attack}</Project>"),
        )
        .unwrap();
        let boxed = boxed(source.path());
        let feed =
            Mirror::with_fetch(|_| Ok(crate::mirror::Download::of(404, Vec::new()))).unwrap();
        let cancel = AtomicBool::new(false);
        let done = boxed
            .restore_through(&feed, None, &Limits::default(), &cancel)
            .unwrap();
        let [run] = &done.runs[..] else {
            panic!("{done:?}")
        };
        assert_ne!(run.exit_code, Some(0));
        // First, as it says why when the feed cannot be reached.
        assert!(
            run.sent > 0,
            "the feed was not asked: {run:?}\n{}",
            why_not_reached(&boxed, &feed)
        );
        assert!(run.stdout.contains("Made.Up.Nothing"), "{run:?}");
        assert!(!boxed.source_dir().join("ran-in-restore").exists());
    }

    #[test]
    fn no_restore_after_the_project_has_run() {
        let source = tempfile::tempdir().unwrap();
        let boxed = boxed(source.path());
        let cancel = AtomicBool::new(false);
        let limits = Limits::default();
        boxed
            .run(
                &Mode::Build,
                Path::new("/bin/ls"),
                &[],
                &[],
                &limits,
                &cancel,
            )
            .unwrap();
        let said = boxed.restore(&limits, &cancel).unwrap_err().to_string();
        assert!(said.contains("must come before"), "{said}");
    }

    /// N13: a process that forks and ends at once, again and again. The box
    /// ends it, or says that it could not: never a normal result while it lives.
    /// Each one ends by itself after 20 seconds.
    #[test]
    fn a_fork_relay_is_ended_or_the_run_fails() {
        let source = tempfile::tempdir().unwrap();
        let code = source.path().join("relay.rs");
        fs::write(
            &code,
            r#"unsafe extern "C" { fn fork() -> i32; fn _exit(code: i32) -> !; fn setsid() -> i32; }
fn main() {
    let started = std::time::Instant::now();
    while started.elapsed().as_secs() < 20 {
        unsafe {
            if fork() != 0 { _exit(0); }
            setsid();
        }
    }
}"#,
        )
        .unwrap();
        let built = Command::new("rustc")
            .arg("-O")
            .arg(&code)
            .arg("-o")
            .arg(source.path().join("relay"))
            .status()
            .unwrap();
        assert!(built.success());
        let (mut ended, mut failed) = (0, 0);
        for _ in 0..8 {
            let boxed = boxed(source.path());
            let done = boxed.run(
                &Mode::Build,
                &boxed.source_dir().join("relay"),
                &[],
                &[],
                &Limits::default(),
                &AtomicBool::new(false),
            );
            match done {
                Ok(_) => {
                    for _ in 0..20 {
                        let left = boxed.inside().unwrap();
                        assert!(left.is_empty(), "a normal result while {left:?} lives");
                        thread::sleep(Duration::from_millis(5));
                    }
                    ended += 1;
                }
                Err(BoxError::Sweep { .. }) => failed += 1,
                Err(e) => panic!("{e}"),
            }
        }
        println!("relay: {ended} ended, {failed} failed");
        assert!(ended >= 7, "{ended} ended, {failed} failed");
    }
}
