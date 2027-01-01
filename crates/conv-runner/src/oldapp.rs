//! O3: the old app, restored, built, run and called in the locked box. It never
//! fails the run: what went wrong is one plain reason, and the conversion goes
//! on without proof.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::boxed::{BoxError, Consent, Limits, LockedBox, Mode, Outcome, Port, Stop, shown};
use crate::http;
use crate::preflight::{self, Installed, Needs};

/// How long the app may take to answer its first request.
pub(crate) const WAIT: Duration = Duration::from_secs(90);

pub struct Ask<'a> {
    /// The project of the app, if the folder holds more than one.
    pub app: Option<&'a str>,
    /// Paths to read with GET once the app answers.
    pub probes: &'a [String],
}

#[derive(Debug, Default)]
pub struct Trial {
    pub restored: Option<Fetched>,
    /// The first is `/`, the one that shows the app is up.
    pub answers: Vec<Answer>,
    pub failed: Option<Failed>,
    /// The work folder that was used.
    pub folder: Option<PathBuf>,
    /// Why the work folder could not be removed.
    pub left_behind: Option<String>,
}

#[derive(Debug)]
pub struct Fetched {
    pub sent: u64,
    pub refused: Vec<String>,
    pub left_out: Vec<String>,
}

#[derive(Debug)]
pub struct Answer {
    pub path: String,
    pub status: u16,
    /// Names and kinds of the body, without its values.
    pub shape: String,
}

#[derive(Debug, PartialEq)]
pub struct Failed {
    /// One line a normal user understands.
    pub reason: String,
    pub detail: Vec<String>,
}

fn failed(reason: impl Into<String>) -> Failed {
    Failed {
        reason: reason.into(),
        detail: Vec::new(),
    }
}

/// Restores, builds, runs and stops the old app, saying each step with `show`.
/// Nothing is left behind when this returns.
pub fn try_old_app(
    consent: Consent,
    source: &Path,
    ask: &Ask<'_>,
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
) -> Trial {
    let mut trial = Trial::default();
    let result = match prepare(consent, source, ask.app) {
        Ok((boxed, needs, app)) => {
            trial.folder = Some(boxed.root().to_path_buf());
            for left in boxed.not_copied() {
                show(&format!("Not copied into the box: {}", shown(left)));
            }
            let result = in_box(&boxed, &needs, &app, ask.probes, cancel, show, &mut trial);
            if let Err(e) = boxed.close() {
                trial.left_behind = Some(e.to_string());
            }
            result
        }
        Err(e) => Err(e),
    };
    trial.failed = result.err();
    trial
}

pub(crate) fn prepare(
    consent: Consent,
    source: &Path,
    named: Option<&str>,
) -> Result<(LockedBox, Needs, String), Failed> {
    let needs = preflight::look(source, &Installed::detect())
        .map_err(|e| failed(format!("its folder cannot be read: {e}")))?;
    // Node is for web pages only, which are not built here.
    if let Some(missing) = needs.missing.iter().find(|m| !m.starts_with("Node.js")) {
        return Err(failed(missing.clone()));
    }
    let app = pick(&needs.apps, named)?;
    let dotnet = preflight::dotnet_root().ok_or_else(|| failed(".NET is not installed"))?;
    let boxed = LockedBox::new(consent, source, &dotnet).map_err(not_started)?;
    Ok((boxed, needs, app))
}

/// The project to run, from preflight's `path (kind, framework)` lines.
fn pick(apps: &[String], named: Option<&str>) -> Result<String, Failed> {
    let apps: Vec<(&str, bool)> = apps
        .iter()
        .filter_map(|line| line.split_once(" ("))
        .map(|(path, kind)| (path, kind.starts_with("web")))
        .collect();
    if let Some(named) = named {
        return apps
            .iter()
            .find(|(path, _)| *path == named)
            .map(|(path, _)| (*path).to_string())
            .ok_or_else(|| failed(format!("there is no app project {named}")));
    }
    let web: Vec<&str> = apps.iter().filter(|a| a.1).map(|a| a.0).collect();
    match web[..] {
        [one] => Ok(one.to_string()),
        [] => Err(failed("no web app was found in this folder")),
        _ => Err(failed(format!(
            "this folder holds more than one web app; name one of: {}",
            web.join(", ")
        ))),
    }
}

pub(crate) fn not_started(e: BoxError) -> Failed {
    let reason = match e {
        BoxError::Sweep { .. } => {
            "programs of the old app may still be running; restart the computer"
        }
        _ => "the locked box could not do this on this computer",
    };
    Failed {
        reason: reason.into(),
        detail: vec![e.to_string()],
    }
}

pub(crate) fn stopped(outcome: &Outcome) -> Option<&'static str> {
    Some(match outcome.stopped? {
        Stop::Time => "it took too long",
        Stop::Output => "it wrote too much output",
        Stop::Processes => "it started too many programs",
        Stop::Memory => "it used too much memory",
        Stop::Disk => "it used too much disk",
        Stop::Listener => "it listened for other computers",
        Stop::Unwatched => "it could not be watched",
        Stop::Sent => "it tried to send more than a download needs",
        Stop::Received => "its packages are larger than a run may download",
        Stop::Cancelled => "you stopped the run",
    })
}

/// The lines of the output that say what went wrong.
pub(crate) fn errors(boxed: &LockedBox, outcome: &Outcome) -> Vec<String> {
    // Paths are shown as they are in the project.
    let copy = format!("{}/", boxed.source_dir().display());
    let folder = format!("{}/", boxed.root().display());
    let all: Vec<&str> = outcome
        .stdout
        .lines()
        .chain(outcome.stderr.lines())
        .filter(|l| !l.trim().is_empty())
        .collect();
    let mut found: Vec<&str> = all
        .iter()
        .copied()
        .filter(|l| {
            l.contains(": error ")
                || l.contains("Unhandled exception")
                || l.trim_start().starts_with("fail:")
                || l.trim_start().starts_with("crit:")
        })
        .collect();
    if found.is_empty() {
        found = all[all.len().saturating_sub(5)..].to_vec();
    }
    found.dedup();
    found
        .iter()
        .take(8)
        .map(|l| l.trim().replace(&copy, "").replace(&folder, ""))
        .map(|l| l.chars().take(300).collect())
        .collect()
}

/// Fetches the packages of `app` and builds it into `out`. The app's own file
/// and the `dotnet` that runs it.
pub(crate) fn build(
    boxed: &LockedBox,
    app: &str,
    out: &Path,
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
    restore: &mut Option<Fetched>,
) -> Result<(PathBuf, PathBuf), Failed> {
    let limits = Limits::default();
    let dotnet = preflight::dotnet_root()
        .ok_or_else(|| failed(".NET is not installed"))?
        .join("dotnet");

    show(&format!(
        "Fetching the packages of {app} from api.nuget.org"
    ));
    let started = Instant::now();
    let restored = boxed
        .restore_app(app, &limits, cancel)
        .map_err(not_started)?;
    let last = restored.runs.last();
    let fetched = Fetched {
        sent: last.map_or(0, |r| r.sent),
        refused: last.map(|r| r.refused.clone()).unwrap_or_default(),
        left_out: restored.left_out,
    };
    show(&format!(
        "Fetched in {} s: {} bytes sent; refused: {}",
        started.elapsed().as_secs(),
        fetched.sent,
        list(&fetched.refused)
    ));
    for left in &fetched.left_out {
        show(&format!("Not fetched: {left}"));
    }
    *restore = Some(fetched);
    if let Some(bad) = restored
        .runs
        .iter()
        .find(|r| r.exit_code != Some(0) || r.stopped.is_some())
    {
        return Err(Failed {
            reason: stopped(bad).map_or_else(
                || "its packages could not be fetched from api.nuget.org".to_string(),
                |why| format!("its packages could not be fetched: {why}"),
            ),
            detail: errors(boxed, bad),
        });
    }

    show("Building it, with no network");
    let started = Instant::now();
    let packages = format!(
        "-p:RestoreSources={}",
        boxed.root().join("nuget/packages").display()
    );
    let out_text = out.display().to_string();
    let args = [
        "build",
        app,
        "-c",
        "Release",
        "-o",
        &out_text,
        "-m:1",
        "-nodeReuse:false",
        "-p:NuGetAudit=false",
        "-p:UseAppHost=false",
        &packages,
    ];
    let build = boxed
        .run(&Mode::Build, &dotnet, &args, &[], &limits, cancel)
        .map_err(not_started)?;
    if build.exit_code != Some(0) || build.stopped.is_some() {
        return Err(Failed {
            reason: stopped(&build).map_or_else(
                || "it does not build".to_string(),
                |why| format!("it does not build: {why}"),
            ),
            detail: errors(boxed, &build),
        });
    }
    show(&format!("Built in {} s", started.elapsed().as_secs()));

    let dll = built(out, app).ok_or_else(|| failed("the build made no app to start"))?;
    Ok((dll, dotnet))
}

fn in_box(
    boxed: &LockedBox,
    needs: &Needs,
    app: &str,
    probes: &[String],
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
    trial: &mut Trial,
) -> Result<(), Failed> {
    let out = boxed.root().join("out");
    let (dll, dotnet) = build(boxed, app, &out, cancel, show, &mut trial.restored)?;
    let limits = Limits::default();
    let data = boxed.root().join("tmp");
    let env = settings(&boxed.source_dir(), &data, needs, app, &mut test_key)
        .map_err(|e| failed(format!("test keys could not be made: {e}")))?;
    let env: Vec<(&str, String)> = env.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let port = Port::free().map_err(|e| failed(format!("no free port: {e}")))?;

    show("Starting it, on this computer only");
    let stop = AtomicBool::new(false);
    let dll = dll.display().to_string();
    let (run, seen) = thread::scope(|scope| {
        let running = scope.spawn(|| {
            boxed.run(
                &Mode::Run { ports: vec![port] },
                &dotnet,
                &[&dll],
                &env,
                &limits,
                &stop,
            )
        });
        let seen = call(boxed, port, probes, cancel, || running.is_finished(), show);
        stop.store(true, Ordering::SeqCst);
        (running.join(), seen)
    });
    let run = run
        .map_err(|_| failed("the run of the old app broke off"))?
        .map_err(not_started)?;
    trial.answers = seen;
    // `Cancelled` is how the tool ends a run that is done.
    let why = stopped(&run).filter(|_| run.stopped != Some(Stop::Cancelled));
    if trial.answers.is_empty() {
        let reason = match why {
            Some(why) => format!("it built but did not start: {why}"),
            None if cancel.load(Ordering::Relaxed) => "you stopped the run".into(),
            // Ended by itself, also by a crash, which leaves no exit code.
            None if run.stopped.is_none() => "it built but stopped while starting".into(),
            None => format!("it built but did not answer in {} s", WAIT.as_secs()),
        };
        return Err(Failed {
            reason,
            detail: errors(boxed, &run),
        });
    }
    match why {
        Some(why) => Err(failed(format!("it was ended while running: {why}"))),
        None => Ok(()),
    }
}

fn list(all: &[String]) -> String {
    if all.is_empty() {
        "nothing".into()
    } else {
        all.join(", ")
    }
}

/// The app's own file among what was built.
fn built(out: &Path, app: &str) -> Option<PathBuf> {
    let stem = Path::new(app).file_stem()?.to_str()?;
    let mut found: Vec<String> = fs::read_dir(out)
        .ok()?
        .flatten()
        // `file_type` does not follow a link.
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| Some(n.strip_suffix(".runtimeconfig.json")?.to_string()))
        .collect();
    let name = match found.iter().position(|n| n == stem) {
        Some(at) => found.swap_remove(at),
        None if found.len() == 1 => found.remove(0),
        None => return None,
    };
    let dll = out.join(format!("{name}.dll"));
    dll.symlink_metadata()
        .is_ok_and(|m| m.is_file())
        .then_some(dll)
}

/// Settings of the check run: test keys made here, and a database file of the
/// box in the place of every connection string.
pub(crate) fn settings(
    source: &Path,
    data: &Path,
    needs: &Needs,
    app: &str,
    key_of: &mut dyn FnMut() -> io::Result<String>,
) -> io::Result<Vec<(String, String)>> {
    let folder = Path::new(app).parent().unwrap_or(Path::new(""));
    let mut env = vec![
        ("ASPNETCORE_ENVIRONMENT".into(), "Development".into()),
        (
            "ASPNETCORE_CONTENTROOT".into(),
            source.join(folder).display().to_string(),
        ),
    ];
    for name in &needs.settings {
        let lower = name.to_ascii_lowercase();
        let key = ["key", "secret", "password"]
            .iter()
            .any(|w| lower.contains(w));
        // An address is not a key; a made-up one would only send the app astray.
        let address = ["endpoint", "url", "uri", "vault"]
            .iter()
            .any(|w| lower.contains(w));
        if key && !address {
            env.push((name.replace(':', "__"), key_of()?));
        }
    }
    let database = |number: usize| {
        let file = data.join(format!("test-{number}.db"));
        format!("Data Source={}", file.display())
    };
    for (number, name) in needs.connections.iter().enumerate() {
        env.push((format!("ConnectionStrings__{name}"), database(number)));
    }
    // A setting of its own for the database: the same file as the first.
    for key in &needs.connection_keys {
        env.push((key.replace(':', "__"), database(0)));
    }
    // Only an app that has the SQLite provider can be switched to it.
    if needs.databases.iter().any(|d| d == "SQLite") {
        for key in &needs.provider_keys {
            env.push((key.replace(':', "__"), "sqlite".into()));
        }
    }
    Ok(env)
}

/// 64 hexadecimal digits of the system's random numbers; also valid base64.
pub(crate) fn test_key() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Waits until the app answers, then reads the probes. A request is sent only
/// while what listens on the port is a process of the box.
fn call(
    boxed: &LockedBox,
    port: Port,
    probes: &[String],
    cancel: &AtomicBool,
    ended: impl Fn() -> bool,
    show: &mut dyn FnMut(&str),
) -> Vec<Answer> {
    let mut answers = Vec::new();
    let started = Instant::now();
    while !ended() && !cancel.load(Ordering::Relaxed) && started.elapsed() < WAIT {
        if boxed.listens(port)
            && let Ok(answer) = get(port.number(), "/")
        {
            show(&format!(
                "It answers after {} s",
                started.elapsed().as_secs()
            ));
            answers.push(answer);
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    if answers.is_empty() {
        return answers;
    }
    for path in std::iter::once(None).chain(probes.iter().map(Some)) {
        if let Some(path) = path {
            if !(path.starts_with('/') && path.chars().all(|c| c.is_ascii_graphic())) {
                show(&format!("Not asked, not a path: {}", shown(path)));
                continue;
            }
            if cancel.load(Ordering::Relaxed) || !boxed.listens(port) {
                break;
            }
            match get(port.number(), path) {
                Ok(answer) => answers.push(answer),
                Err(e) => show(&format!("GET {path}: no answer ({e})")),
            }
        }
        if let Some(a) = answers.last().filter(|a| path.is_none_or(|p| a.path == *p)) {
            show(&format!("GET {}: {} {}", a.path, a.status, a.shape));
        }
    }
    answers
}

fn get(port: u16, path: &str) -> io::Result<Answer> {
    let reply = http::send(port, "GET", path, None, None)?;
    let kind = reply.headers.get("content-type").map_or("", String::as_str);
    Ok(Answer {
        path: path.to_string(),
        status: reply.status,
        shape: shape(kind, &reply.body),
    })
}

fn shape(kind: &str, body: &[u8]) -> String {
    if body.is_empty() {
        return "no body".into();
    }
    let text = match serde_json::from_slice::<Value>(body) {
        Ok(value) => kinds(&value, 0),
        Err(_) => format!("{kind}, {} bytes", body.len()),
    };
    let text = shown(&text).replace(['\n', '\t'], "");
    text.chars().take(300).collect()
}

/// Names and kinds of a JSON value, two levels deep.
fn kinds(value: &Value, depth: u8) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(_) => "boolean".into(),
        Value::Number(_) => "number".into(),
        Value::String(_) => "string".into(),
        Value::Array(all) => match all.first() {
            Some(first) if depth < 2 => format!("[{} of {}]", all.len(), kinds(first, depth + 1)),
            _ => format!("[{}]", all.len()),
        },
        Value::Object(all) if depth < 2 => {
            let fields: Vec<String> = all
                .iter()
                .map(|(name, v)| format!("{name}: {}", kinds(v, depth + 1)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Object(_) => "object".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key name of the app cannot make a line of its own.
    #[test]
    fn a_key_name_cannot_break_the_line() {
        let said = shape("application/json", br#"{"a\nb\tc":1}"#);
        assert_eq!(said, "{abc: number}");
    }
}
