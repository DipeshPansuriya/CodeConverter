//! V3: the same requests to the old app and to the new one, each in its own box,
//! on its own port, with its own copy of the same database. The old app is
//! compared with itself first: a route it does not answer the same way twice
//! proves nothing.
//!
//! What comes out of a box is data. Answers are read over a capped socket, the
//! database is read by `sqlite3` inside the box, and the one file taken out of
//! a box is read with [`LockedBox::read_output`].

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use conv_core::front::State;
use serde_json::{Value, json};

use crate::assets::{self, Assets};
use crate::bodies;
use crate::boxed::{Consent, Limits, LockedBox, Mode, Outcome, Port, Stop};
use crate::changes::Start;
use crate::http;
use crate::judge::{self, Even, Evener, Reply, Rows};
use crate::oldapp::{self, Failed, WAIT};
use crate::preflight::{self, Needs};
use crate::proven;
use crate::tokens;

pub mod front;
use crate::requests::{self, Body, MOST_ROUTES, Planned};
use crate::users::{Link, Users};

pub use crate::requests::Route;

/// The comparison ends after this; the routes left are not compared.
const WHOLE: Duration = Duration::from_secs(30 * 60);
/// The largest database taken as the start of every run.
const SEED: u64 = 64 * 1024 * 1024;
const TABLES: usize = 64;
const DOCUMENTS: [&str; 3] = [
    "/openapi/v1.json",
    "/swagger/v1/swagger.json",
    "/swagger/v1.json",
];
/// Inside the copy of the source of a box.
const DATA: &str = "conv-db";
/// Said where no answer of the app and no document told how a token is written.
const GUESSED: &str = "no route behind a login showed how the app takes a token, so it was \
                       sent as `Bearer`, which is a guess";

/// The new app.
pub enum Side<'a> {
    /// A .NET project, restored and built in the box as the old one is.
    DotNet {
        source: &'a Path,
        app: Option<&'a str>,
    },
    /// A program that was built already, outside the box. It is told where to
    /// listen by `ADDR`.
    Program(&'a Path),
}

pub struct Ask<'a> {
    /// The old app's project, if the folder holds more than one.
    pub app: Option<&'a str>,
    pub new: Side<'a>,
    /// The routes the graph knows.
    pub routes: &'a [Route],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Every kind of request planned for the route was the same.
    Same,
    Different,
    NotCompared,
}

#[derive(Debug)]
pub struct Judged {
    pub method: String,
    pub path: String,
    pub verdict: Verdict,
    /// Requests whose answers were compared.
    pub requests: usize,
    /// Who made each request that was sent to the old app.
    pub asked: Vec<String>,
    /// What of this route was not looked at.
    pub skipped: Vec<String>,
    /// In plain words.
    pub why: String,
    pub differences: Vec<String>,
    /// Whether Rust may answer it, and why not.
    pub state: State,
    pub proof: String,
    /// Requests answered with real content, and requests turned down, the same
    /// on both sides.
    pub answered: usize,
    pub refused: usize,
}

#[derive(Debug, Default)]
pub struct Comparison {
    pub routes: Vec<Judged>,
    /// Why nothing could be compared.
    pub failed: Option<String>,
    /// What the reader has to know about how this was done.
    pub notes: Vec<String>,
    /// Work folders that could not be removed.
    pub left_behind: Vec<String>,
}

impl Judged {
    /// For a reader who does not know the tool.
    pub fn in_words(&self) -> String {
        let login = |who: &str| ["a user", "another user", "a changed login"].contains(&who);
        let how = if self.asked.iter().any(|w| login(w)) {
            "with and without"
        } else {
            "without"
        };
        let mut said = match self.asked.len() {
            0 => "Nothing was asked.".to_string(),
            1 => format!("Asked once, {how} a login."),
            n => format!("Asked {n} times, {how} a login."),
        };
        match self.verdict {
            Verdict::Same => said.push_str(" Nothing differs."),
            Verdict::Different => {
                let first: Vec<&str> = self
                    .differences
                    .iter()
                    .take(2)
                    .map(String::as_str)
                    .collect();
                let more = match self.differences.len().saturating_sub(first.len()) {
                    0 => String::new(),
                    n => format!("; and {n} more"),
                };
                said.push_str(&format!(" What differs: {}{more}.", first.join("; ")));
            }
            Verdict::NotCompared => said.push_str(&format!(" Not compared: {}.", self.why)),
        }
        if !self.skipped.is_empty() {
            said.push_str(&format!(" Not looked at: {}.", self.skipped.join("; ")));
        }
        said
    }
}

impl Comparison {
    pub fn count(&self, verdict: Verdict) -> usize {
        self.routes.iter().filter(|r| r.verdict == verdict).count()
    }

    /// What `.converter/comparison.json` holds.
    pub fn to_json(&self) -> Value {
        let routes: Vec<Value> = self
            .routes
            .iter()
            .map(|r| {
                json!({
                    "method": r.method,
                    "path": r.path,
                    "verdict": match r.verdict {
                        Verdict::Same => "same",
                        Verdict::Different => "different",
                        Verdict::NotCompared => "not_compared",
                    },
                    "requests": r.requests,
                    "why": r.why,
                    "differences": r.differences,
                    "state": r.state,
                    "proof": r.proof,
                    "answered": r.answered,
                    "refused": r.refused,
                    "in_words": r.in_words(),
                })
            })
            .collect();
        json!({
            "schema": 1,
            "ran": self.failed.is_none(),
            "failed": self.failed,
            "same": self.count(Verdict::Same),
            "different": self.count(Verdict::Different),
            "not_compared": self.count(Verdict::NotCompared),
            "notes": self.notes,
            "routes": routes,
        })
    }
}

/// One app, ready to be started any number of times in a new box.
struct App {
    /// What each new box gets a copy of.
    folder: PathBuf,
    /// The program, below `folder`.
    program: PathBuf,
    /// Run by `dotnet`, not by itself.
    managed: bool,
    needs: Needs,
    project: String,
    /// The web files of a .NET app, whose list names the box that built.
    assets: Assets,
    /// What of its source was not copied into the box.
    not_copied: Vec<String>,
    /// The new app that stands before this one, in the same box.
    front: Option<front::Beside>,
    /// Keep `folder` alive.
    _built: Option<LockedBox>,
    _staged: Option<Staged>,
}

/// A folder of the tool that goes with its owner.
struct Staged(PathBuf);

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What every run shares.
struct Run<'a> {
    consent: Consent,
    dotnet: PathBuf,
    /// One test key for all sides, so that a login made by one is known to all.
    key: String,
    /// The database each run starts with, one for each connection.
    seed: Vec<Option<Vec<u8>>>,
    cancel: &'a AtomicBool,
    left_behind: Vec<String>,
    /// Where the logins come from that a new app is asked with when it cannot
    /// sign a user in.
    again: Option<Again<'a>>,
    /// Requests that were turned down with a login that had ended.
    ran_out: usize,
}

/// Fresh logins of the old app: none is used when it is older than half its
/// life.
struct Again<'a> {
    old: &'a App,
    sign: SignIn,
    logins: Vec<String>,
    /// Until when they are used; `None` makes new ones before the next use.
    until: Option<Instant>,
    /// The new app signs its users in itself: none are needed.
    own: bool,
}

/// The logins for the next start of the new app. One that cannot be read is
/// made anew for each start.
fn fresh(run: &mut Run<'_>) -> Result<Option<Vec<String>>, String> {
    let Some(mut again) = run.again.take() else {
        return Ok(None);
    };
    let stale = again.until.is_none_or(|until| Instant::now() >= until);
    if !again.own && stale {
        let at_start = Instant::now();
        let sign = again.sign.clone();
        let made = session(
            run,
            again.old,
            |at| sign.users(at).0,
            |_, _| Ok(Rows::new()),
        );
        let (logins, _, _) = match made {
            Ok(made) => made,
            Err(why) => {
                run.again = Some(again);
                return Err(why);
            }
        };
        let now = now();
        let good = logins.iter().map(|l| tokens::life(l, now).unwrap_or(0));
        again.until = Some(at_start + Duration::from_secs(good.min().unwrap_or(0) / 2));
        if !logins.is_empty() {
            again.logins = logins;
        }
    }
    let logins = (!again.own).then(|| again.logins.clone());
    run.again = Some(again);
    Ok(logins)
}

/// An app that runs now.
struct Talk<'a> {
    boxed: &'a LockedBox,
    port: Port,
    cancel: &'a AtomicBool,
}

impl Talk<'_> {
    /// Nothing is sent unless what listens on the port is of this box.
    fn send(
        &self,
        method: &str,
        path: &str,
        login: Option<&str>,
        body: Option<&str>,
    ) -> Option<Reply> {
        self.exchange(method, path, login, body)
            .map(|(reply, _)| reply)
    }

    fn exchange(
        &self,
        method: &str,
        path: &str,
        login: Option<&str>,
        body: Option<&str>,
    ) -> Option<(Reply, Option<String>)> {
        if self.cancel.load(Ordering::Relaxed) || !self.boxed.listens(self.port) {
            return None;
        }
        http::exchange(self.port.number(), method, path, login, body).ok()
    }
}

/// The text that differs only because of where a run was, and its name.
type Places = Vec<(String, &'static str)>;

/// What one run of an app showed.
struct Seen {
    replies: Vec<Option<Reply>>,
    /// The databases as the requests left them.
    after: Rows,
    /// What the requests changed in the databases.
    rows: Rows,
    /// A password hash was written.
    hashed: bool,
    places: Places,
    /// How many made-up users could sign in.
    users: usize,
}

impl Seen {
    /// `now` is one moment for all runs of a route, so that a time the runs
    /// share is evened out alike.
    fn evened(&self, now: u64) -> (Vec<Option<Even>>, Rows) {
        let mut evener = Evener::new(self.places.clone(), now);
        // Rows first: the order they were written in numbers the ids.
        let rows = evener.rows(&self.rows);
        let replies = self
            .replies
            .iter()
            .map(|r| r.as_ref().map(|r| evener.reply(r)))
            .collect();
        (replies, rows)
    }
}

fn why(failed: Failed) -> String {
    let mut all = failed.reason;
    for line in failed.detail.iter().take(3) {
        all.push_str("; ");
        all.push_str(line);
    }
    all
}

/// Restores and builds a .NET app in a box of its own.
fn built(
    consent: Consent,
    source: &Path,
    app: Option<&str>,
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
) -> Result<App, String> {
    let (boxed, needs, project) = oldapp::prepare(consent, source, app).map_err(why)?;
    let out = boxed.source_dir().join("conv-out");
    let (dll, _) = oldapp::build(&boxed, &project, &out, cancel, show, &mut None).map_err(why)?;
    let folder = boxed.source_dir();
    let program = dll
        .strip_prefix(&folder)
        .map_err(|_| "the build made no app to start".to_string())?
        .to_path_buf();
    let assets = assets::keep(&boxed, &out, cancel)?;
    let not_copied = boxed.not_copied().to_vec();
    Ok(App {
        folder,
        assets,
        not_copied,
        program,
        front: None,
        managed: true,
        needs,
        project,
        _built: Some(boxed),
        _staged: None,
    })
}

fn staged(program: &Path, old: &App) -> Result<App, String> {
    let port = Port::free().map_err(|e| e.to_string())?;
    let folder =
        std::env::temp_dir().join(format!("conv-new-{}-{}", std::process::id(), port.number()));
    fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let keep = Staged(folder.clone());
    fs::copy(program, folder.join("app"))
        .map_err(|e| format!("the new app cannot be copied: {e}"))?;
    Ok(App {
        folder,
        assets: Assets::default(),
        not_copied: Vec::new(),
        program: "app".into(),
        front: None,
        managed: false,
        needs: old.needs.clone(),
        project: old.project.clone(),
        _built: None,
        _staged: Some(keep),
    })
}

/// One query of the database, by the system's `sqlite3` inside the box.
fn query(run: &Run<'_>, boxed: &LockedBox, file: &Path, sql: &str) -> Result<String, String> {
    let file = file.display().to_string();
    let done = boxed
        .run(
            &Mode::Build,
            Path::new("/usr/bin/sqlite3"),
            &["-batch", "-json", &file, sql],
            &[],
            &Limits::default(),
            run.cancel,
        )
        .map_err(|e| e.to_string())?;
    if done.exit_code != Some(0) || done.stopped.is_some() {
        return Err("a database of the box could not be read".into());
    }
    Ok(done.stdout)
}

fn listed(text: &str) -> Result<Vec<Value>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(text).map_err(|_| "a database of the box could not be read".into())
}

fn database(folder: &Path, number: usize) -> PathBuf {
    folder.join(DATA).join(format!("test-{number}.db"))
}

fn read_rows(run: &Run<'_>, boxed: &LockedBox, connections: usize) -> Result<Rows, String> {
    let mut rows = Rows::new();
    for number in 0..connections {
        let file = database(&boxed.source_dir(), number);
        if !file.is_file() {
            continue;
        }
        let names = query(
            run,
            boxed,
            &file,
            "select name from sqlite_master where type='table' and name not like 'sqlite_%' \
             order by name",
        )?;
        let names = listed(&names)?;
        if names.len() > TABLES {
            return Err("the database has too many tables to compare".into());
        }
        let names: Vec<&str> = names.iter().filter_map(|n| n["name"].as_str()).collect();
        for (name, all) in names.iter().zip(read_tables(run, boxed, &file, &names)?) {
            let table = if connections > 1 {
                format!("{number}.{name}")
            } else {
                name.to_string()
            };
            rows.insert(table, all);
        }
    }
    Ok(rows)
}

/// The rows of these tables, in one start of `sqlite3`: each start in a box
/// costs a look at every process of this computer. Where that does not work, as
/// with a table without row ids, the tables are read one by one.
fn read_tables(
    run: &Run<'_>,
    boxed: &LockedBox,
    file: &Path,
    names: &[&str],
) -> Result<Vec<Vec<Value>>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let select = |name: &str| format!("select * from \"{}\"", name.replace('"', "\"\""));
    // New each time, so that no row of the app can pass for it.
    let mark = oldapp::test_key().map_err(|e| format!("no mark: {e}"))?;
    let all: String = names
        .iter()
        .map(|n| format!("select 1 as \"{mark}\"; {} order by rowid;", select(n)))
        .collect();
    let together = query(run, boxed, file, &all)
        .ok()
        .and_then(|out| sections(&out, &mark, names.len()));
    if let Some(found) = together {
        return Ok(found);
    }
    names
        .iter()
        .map(|name| {
            let all = query(
                run,
                boxed,
                file,
                &format!("{} order by rowid", select(name)),
            )
            // A table without row ids.
            .or_else(|_| query(run, boxed, file, &select(name)))?;
            listed(&all)
        })
        .collect()
}

/// What `sqlite3` wrote for several tables, one list each: before the rows of a
/// table stands a row named `mark`, and a table without rows writes nothing.
fn sections(out: &str, mark: &str, tables: usize) -> Option<Vec<Vec<Value>>> {
    let mut found: Vec<Vec<Value>> = Vec::new();
    for list in serde_json::Deserializer::from_str(out).into_iter::<Vec<Value>>() {
        let list = list.ok()?;
        if list.len() == 1 && list[0].get(mark).is_some() {
            found.push(Vec::new());
        } else {
            *found.last_mut()? = list;
        }
    }
    (found.len() == tables).then_some(found)
}

/// Starts the app in a new box with a copy of the seed, lets `talk` ask, stops
/// it, and then lets `after` read the box.
fn session<T>(
    run: &mut Run<'_>,
    app: &App,
    talk: impl FnOnce(&Talk<'_>) -> T,
    after: impl FnOnce(&Run<'_>, &LockedBox) -> Result<Rows, String>,
) -> Result<(T, Rows, Places), String> {
    let boxed = LockedBox::new(run.consent, &app.folder, &run.dotnet).map_err(|e| e.to_string())?;
    app.assets.settle(&boxed)?;
    let data = boxed.source_dir().join(DATA);
    // The folder of the tool that was built may hold an earlier one.
    let _ = fs::remove_dir_all(&data);
    fs::create_dir(&data).map_err(|e| e.to_string())?;
    for (number, bytes) in run.seed.iter().enumerate() {
        if let Some(bytes) = bytes {
            fs::write(database(&boxed.source_dir(), number), bytes).map_err(|e| e.to_string())?;
        }
    }
    let port = Port::free().map_err(|e| format!("no free port: {e}"))?;
    let key = run.key.clone();
    let mut env = oldapp::settings(
        &boxed.source_dir(),
        &data,
        &app.needs,
        &app.project,
        &mut || Ok(key.clone()),
    )
    .map_err(|e| e.to_string())?;
    let program = boxed.source_dir().join(&app.program);
    let program_text = program.display().to_string();
    let (launch, args): (PathBuf, Vec<&str>) = if app.managed {
        (run.dotnet.join("dotnet"), vec![&program_text])
    } else {
        env.push(("ADDR".into(), format!("127.0.0.1:{}", port.number())));
        (program.clone(), Vec::new())
    };
    // With a front, the requests go to it, and it passes on to this app.
    let mut ports = vec![port];
    let (mut launch, mut args, mut asked) = (launch, args, port);
    let (script, started_by);
    if let Some(beside) = &app.front {
        asked = Port::free().map_err(|e| format!("no free port: {e}"))?;
        ports.push(asked);
        script = beside.place(&boxed, port, asked, &mut env)?;
        started_by = launch.display().to_string();
        args.insert(0, &started_by);
        args.splice(0..0, script.iter().map(String::as_str));
        launch = PathBuf::from("/bin/sh");
    }
    let env: Vec<(&str, String)> = env.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let stop = AtomicBool::new(false);
    let cancel = run.cancel;
    let (ran, told) = thread::scope(|scope| {
        let running = scope.spawn(|| {
            let mode = Mode::Run { ports };
            boxed.run(&mode, &launch, &args, &env, &Limits::default(), &stop)
        });
        let at = Talk {
            boxed: &boxed,
            port: asked,
            cancel,
        };
        let started = Instant::now();
        let mut up = false;
        while !up && !running.is_finished() && started.elapsed() < WAIT {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            // A front answers before the app behind it does: 502 until then.
            up = at
                .send("GET", "/", None, None)
                .is_some_and(|r| app.front.is_none() || r.status != 502);
            if !up {
                thread::sleep(Duration::from_millis(100));
            }
        }
        let told = up.then(|| talk(&at));
        stop.store(true, Ordering::SeqCst);
        (running.join(), told)
    });
    let ran = ran
        .map_err(|_| "the run broke off".to_string())?
        .map_err(|e| e.to_string())?;
    if let Some(why) = oldapp::stopped(&ran).filter(|_| ran.stopped != Some(Stop::Cancelled)) {
        return Err(format!("it was ended while running: {why}"));
    }
    let Some(told) = told else {
        if cancel.load(Ordering::Relaxed) {
            return Err("you stopped the run".into());
        }
        let last = oldapp::errors(&boxed, &ran);
        return Err(did_not_start(&ran, &last));
    };
    let rows = after(run, &boxed)?;
    let places = vec![
        (boxed.root().display().to_string(), "<folder>"),
        (format!("127.0.0.1:{}", port.number()), "<this app>"),
        (format!("localhost:{}", port.number()), "<this app>"),
        (format!("127.0.0.1:{}", asked.number()), "<this app>"),
        (format!("localhost:{}", asked.number()), "<this app>"),
    ];
    if let Err(e) = boxed.close() {
        let e = e.to_string();
        if survived(&e).is_some() {
            return Err(e);
        }
        run.left_behind.push(e);
    }
    Ok((told, rows, places))
}

/// A program of a box that could not be ended makes the whole run a failure:
/// nothing more is started, and nothing found counts.
fn survived(why: &str) -> Option<String> {
    ["may still be running", "would not end"]
        .iter()
        .any(|sign| why.contains(sign))
        .then(|| {
            "programs of the locked box could not all be ended and may still be running. \
             The comparison was stopped; restart the computer"
                .into()
        })
}

/// The first files that were not copied, in plain words.
fn left_out(which: &str, all: &[String]) -> Option<String> {
    const SHOWN: usize = 12;
    let shown: Vec<String> = all.iter().take(SHOWN).map(|l| judge::plain(l)).collect();
    let more = match all.len().saturating_sub(SHOWN) {
        0 => String::new(),
        n => format!("; and {n} more"),
    };
    (!all.is_empty()).then(|| {
        format!(
            "Not copied into the box from the {which} app: {}{more}.",
            shown.join("; ")
        )
    })
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// The login with one sign in the middle of its signature changed: an app that
/// checks signatures turns it down.
fn tampered(login: &str) -> String {
    let signature = login.rfind('.').map_or(0, |at| at + 1);
    let middle = signature + (login.len() - signature) / 2;
    login
        .char_indices()
        .map(|(at, c)| match c {
            _ if at != middle => c,
            'A' => 'B',
            _ => 'A',
        })
        .collect()
}

/// Why an app never answered, also when it said nothing.
fn did_not_start(ran: &Outcome, said: &[String]) -> String {
    let how = match (ran.stopped, ran.exit_code) {
        // The only stop left here is the tool's own, at the end of the wait.
        (Some(_), _) => format!("it did not answer in {} s", WAIT.as_secs()),
        (None, Some(code)) => format!("it ended by itself with code {code}"),
        (None, None) => "it was ended by a crash or a signal".into(),
    };
    match said {
        [] => format!("it did not start: {how} and wrote nothing"),
        said => format!("it did not start: {how}: {}", said.join("; ")),
    }
}

/// Who a request is made as.
#[derive(Clone, Copy)]
enum As {
    Nobody,
    /// A made-up user, else a made-up token.
    User(usize),
    /// A token that no app gave.
    Wrong,
    /// The first user's login with one sign changed.
    Changed,
    /// The first user's login with one thing wrong ([`tokens`]).
    Bad(usize),
}

impl As {
    fn needs_a_user(self) -> bool {
        matches!(self, As::User(_) | As::Changed | As::Bad(_))
    }
}

/// One request of the plan: who asks, and what is sent.
struct Asker<'a> {
    who: &'a str,
    by: As,
    body: Option<String>,
    /// Method and path, where the request is not to the route that is asked.
    to: Option<(String, String)>,
}

const WRONG: &str = "Authorization: Bearer made-up-token";

/// How a made-up user gets a login from an app. Made from the plan.
#[derive(Default, Clone)]
struct SignIn {
    /// For the new app only: the logins that the old app gave at the start.
    /// Behind the front every login comes from the old app, and the new app is
    /// to take it; the two share the key and the users.
    kept: Vec<String>,
    register: Option<(String, Body)>,
    login: Option<(String, Body)>,
    /// Routes behind a login, which show how a token is to be written.
    probes: Vec<String>,
    /// `Bearer`, unless the document says it is written otherwise.
    word: &'static str,
    /// The document says which word.
    documented: bool,
}

impl SignIn {
    fn of(document: Option<&Value>, planned: &[Planned]) -> Self {
        let one = |ends: &[&str]| {
            planned
                .iter()
                .find(|p| requests::is_one_of(p, ends))
                .map(|p| (p.sent.clone(), p.body.clone()))
        };
        let documented = document
            .and_then(|d| d.pointer("/components/securitySchemes"))
            .is_some_and(|s| s.to_string().contains("Token "));
        let word = if documented { "Token" } else { "Bearer" };
        let probes = planned
            .iter()
            .filter(|p| p.guarded && p.method == "GET" && !p.path.contains('{'))
            .take(4)
            .map(|p| p.sent.clone())
            .collect();
        Self {
            register: one(&["register", "signup", "users"]),
            login: one(&["login", "signin", "token"]),
            probes,
            word,
            documented,
            kept: Vec::new(),
        }
    }

    /// The token written the way the app takes it, and whether that is a guess:
    /// neither seen from an answer of the app nor said by its document.
    fn written(&self, at: &Talk<'_>, token: &str) -> (String, bool) {
        let line = |word: &str| format!("Authorization: {word} {token}");
        let other = if self.word == "Token" {
            "Bearer"
        } else {
            "Token"
        };
        let refused = |probe: &str, word: &str| {
            let reply = at.send("GET", probe, Some(&line(word)), None)?;
            Some(matches!(reply.status, 401 | 403))
        };
        // A route that lets both through, or neither, shows nothing.
        for probe in &self.probes {
            match (refused(probe, self.word), refused(probe, other)) {
                (Some(true), Some(false)) => return (line(other), false),
                (Some(false), Some(true)) => return (line(self.word), false),
                _ => {}
            }
        }
        (line(self.word), !self.documented)
    }

    /// Makes two users and signs them in: the header each one's requests carry.
    /// Also in words what the app answered, without any value, and whether how a
    /// token is written was guessed.
    fn users(&self, at: &Talk<'_>) -> (Vec<String>, String, bool) {
        let mut said = Vec::new();
        let mut guessed = false;
        let mut users: Vec<String> = ["made-up-user-a", "made-up-user-b"]
            .iter()
            .filter_map(|who| {
                let mut ask = |name: &str, path: &str, body: &Body| {
                    let body = requests::as_user(body, who).to_string();
                    let found = at.exchange("POST", path, None, Some(&body));
                    said.push(match &found {
                        Some((reply, _)) => format!("{name} answered {}", reply.status),
                        None => format!("{name} gave no answer"),
                    });
                    found
                };
                let token = |found: &Option<(Reply, Option<String>)>| {
                    let body = &found.as_ref()?.0.body;
                    token_in(&serde_json::from_slice(body).ok()?, 0)
                };
                let registered = self
                    .register
                    .as_ref()
                    .map(|(path, body)| ask("registering", path, body));
                let login = self.login.as_ref();
                let signed = login.map(|(path, body)| ask("signing in", path, body));
                let found = signed
                    .as_ref()
                    .and_then(&token)
                    .or_else(|| registered.as_ref().and_then(&token));
                if let Some(found) = found {
                    let (line, guess) = self.written(at, &found);
                    guessed |= guess;
                    return Some(line);
                }
                // No token: the app may sign in with a cookie.
                let (path, body) = login?;
                let joined = if path.contains('?') { '&' } else { '?' };
                let path = format!("{path}{joined}useCookies=true");
                let (reply, cookies) = ask("signing in for a cookie", &path, body)?;
                let cookies = cookies.filter(|_| reply.status / 100 == 2)?;
                Some(format!("Cookie: {cookies}"))
            })
            .collect();
        // An app that cannot sign a user in is asked with the old app's login.
        if users.len() < self.kept.len() {
            users.clone_from(&self.kept);
        }
        said.dedup();
        said.truncate(6);
        (users, said.join(", "), guessed)
    }
}

/// What one run of an app left.
struct Visit {
    replies: Vec<Option<Reply>>,
    rows: Rows,
    places: Places,
    users: usize,
}

/// The tokens and cookie values in the login headers of one run.
fn secrets(users: &[String]) -> impl Iterator<Item = String> + '_ {
    users
        .iter()
        .flat_map(|line| line.split([' ', ';']))
        .map(|part| {
            part.split_once('=')
                .map_or(part, |(_, value)| value)
                .to_string()
        })
        .filter(|s| s.len() >= 8 && !s.ends_with(':'))
}

/// One run: the app starts, the users sign in, the requests are made, and the
/// databases are read after it has ended.
fn visit(
    run: &mut Run<'_>,
    app: &App,
    sign: Option<&SignIn>,
    route: Option<&Planned>,
    asks: &[Asker<'_>],
) -> Result<Visit, String> {
    let connections = app.needs.files();
    let key = run.key.clone();
    let mut sign = sign.cloned();
    if let Some(sign) = sign.as_mut().filter(|s| !s.kept.is_empty())
        && let Some(logins) = fresh(run)?
    {
        sign.kept = logins;
    }
    let sign = sign.as_ref();
    let ((replies, users, ran_out), rows, mut places) = session(
        run,
        app,
        |at| {
            let users = sign.map(|s| s.users(at).0).unwrap_or_default();
            let first = users.first().map(String::as_str);
            let changed = first.map(tampered);
            let bad = first.and_then(|line| tokens::bad(line, &key).ok());
            let mut ran_out = 0;
            let replies = asks
                .iter()
                .map(|a| {
                    let route = route?;
                    let login = match a.by {
                        As::Nobody => None,
                        As::User(n) => Some(users.get(n).map_or(WRONG, String::as_str)),
                        As::Wrong => Some(WRONG),
                        As::Changed => Some(changed.as_deref().unwrap_or(WRONG)),
                        As::Bad(n) => Some(bad.as_ref()?.get(n)?.1.as_str()),
                    };
                    let (method, path) =
                        a.to.as_ref()
                            .map_or((&route.method, &route.sent), |(m, p)| (m, p));
                    let reply = at.send(method, path, login, a.body.as_deref());
                    let ended = matches!(a.by, As::User(_))
                        && login.is_some_and(|line| tokens::ran_out(line, now()));
                    ran_out +=
                        usize::from(ended && reply.as_ref().is_some_and(|r| r.status == 401));
                    reply
                })
                .collect::<Vec<_>>();
            (replies, users, ran_out)
        },
        |run, boxed| read_rows(run, boxed, connections),
    )?;
    run.ran_out += ran_out;
    // A new app that signed its users in itself needs none of the old app's.
    if let Some(again) = run.again.as_mut()
        && sign.is_some_and(|s| !s.kept.is_empty() && !users.is_empty() && users != s.kept)
    {
        again.own = true;
    }
    // An app may write what was sent to it, as an error page does: the logins of
    // this run are neither compared nor shown.
    let changed = users.first().map(|first| tampered(first));
    let bad = users
        .first()
        .and_then(|first| tokens::bad(first, &run.key).ok());
    let bad = bad.into_iter().flatten().map(|(_, line)| line);
    let sent: Vec<String> = users.iter().cloned().chain(changed).chain(bad).collect();
    places.extend(secrets(&sent).map(|s| (s, judge::LOGIN)));
    Ok(Visit {
        replies,
        rows,
        places,
        users: users.len(),
    })
}

/// The key that a new app refused to start without, in the words the generated
/// app says it. What it says is data: only the name of a key is taken.
fn asked_key(why: &str) -> Option<String> {
    let (_, rest) = why.split_once("Start stopped: the setting ")?;
    let (name, _) = rest.split_once(" is not set")?;
    let low = name.to_ascii_lowercase();
    let plain = name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_:-".contains(c));
    let key = ["key", "secret", "password"]
        .iter()
        .any(|word| low.contains(word));
    (plain && key).then(|| name.to_owned())
}

/// Whether `app` is now given the key it asked for in `why`: a test key, as
/// every other key of the check run.
fn given(app: &mut App, why: &str) -> Option<String> {
    let name = asked_key(why).filter(|name| !app.needs.settings.contains(name))?;
    app.needs.settings.push(name.clone());
    Some(name)
}

/// What the result says about a key that was made up.
fn made_up(name: &str) -> String {
    format!(
        "The new app was given a made-up value for {name}. What it does with the real one is not \
         compared."
    )
}

/// The databases of an app before any request: two runs with nothing asked.
fn start(run: &mut Run<'_>, app: &App, sign: Option<&SignIn>) -> Result<Start, String> {
    let first = visit(run, app, sign, None, &[])?.rows;
    let second = visit(run, app, sign, None, &[])?.rows;
    Ok(Start::new(first, &second))
}

/// What one side needs for every route.
#[derive(Clone, Copy)]
struct Against<'a> {
    app: &'a App,
    sign: Option<&'a SignIn>,
    start: &'a Start,
}

fn observe(
    run: &mut Run<'_>,
    side: &Against<'_>,
    route: &Planned,
    asks: &[Asker<'_>],
) -> Result<Seen, String> {
    let left = visit(run, side.app, side.sign, Some(route), asks)?;
    let changes = side.start.changes(&left.rows);
    Ok(Seen {
        replies: left.replies,
        after: left.rows,
        rows: changes.rows,
        hashed: changes.hashed,
        places: left.places,
        users: left.users,
    })
}

/// What each request did by itself. The database is only read after the app has
/// ended, so each step is a run of its own with the requests up to it.
fn steps(
    run: &mut Run<'_>,
    side: &Against<'_>,
    route: &Planned,
    asks: &[Asker<'_>],
    all: &Rows,
) -> Result<Vec<Rows>, String> {
    let mut before = side.start.rows().clone();
    let mut steps = Vec::new();
    for sent in 1..=asks.len() {
        let after = if sent == asks.len() {
            all.clone()
        } else {
            visit(run, side.app, side.sign, Some(route), &asks[..sent])?.rows
        };
        steps.push(side.start.step(&before, &after).rows);
        before = after;
    }
    Ok(steps)
}

/// Both apps request by request: where they differ, and whether the second
/// user wrote their own rows and nobody else wrote without a good login.
fn one_by_one(
    run: &mut Run<'_>,
    sides: [(&Against<'_>, &Seen); 2],
    route: &Planned,
    asks: &[Asker<'_>],
    users: &Users,
    now: u64,
) -> Result<(Vec<String>, Result<(), String>), String> {
    let [(old, first), (new, seen)] = sides;
    let theirs = steps(run, new, route, asks, &seen.after)?;
    let ours = steps(run, old, route, asks, &first.after)?;
    let mut differences = Vec::new();
    let mut verdict = Ok(());
    for ((ask, a), b) in asks.iter().zip(&ours).zip(&theirs) {
        let even = |places: &Places, rows: &Rows| Evener::new(places.clone(), now).rows(rows);
        let said = judge::rows(&even(&first.places, a), &even(&seen.places, b));
        differences.extend(said.iter().map(|d| format!("{} (by itself): {d}", ask.who)));
        for rows in [a, b] {
            let said = match ask.who {
                "another user" => users.second_wrote_their_own(rows),
                "no login" | "a changed login" if !rows.is_empty() => {
                    Err(format!("the request of \"{}\" changed a row", ask.who))
                }
                _ => Ok(()),
            };
            verdict = verdict.and(said);
        }
    }
    Ok((differences, verdict))
}

const TAKEN: &str = "another user, with the same values";

/// After a write that stores a password: both apps are asked the same once
/// more, then to sign in with the password that was sent and with a wrong one.
/// What differs, and why the stored value was not tried, if it was not.
fn signed_in(
    run: &mut Run<'_>,
    [old, new]: [&Against<'_>; 2],
    route: &Planned,
    asks: &[Asker<'_>],
    first: &Seen,
    found: &Found,
) -> Result<(Vec<String>, Option<String>), String> {
    let not = |why: &str| {
        Ok((
            Vec::new(),
            Some(format!("it stores a password hash, and {why}")),
        ))
    };
    let Some((path, template @ Body::Json(_))) = &found.sign.login else {
        return not("the project has no login address to try it with");
    };
    let accepted = asks.iter().zip(&first.replies).find_map(|(ask, reply)| {
        reply.as_ref().filter(|r| r.status / 100 == 2)?;
        serde_json::from_str::<Value>(ask.body.as_deref()?).ok()
    });
    let Some(written) = accepted else {
        return not("no accepted request sent a password");
    };
    let mut right = requests::as_user(template, "made-up-user-a");
    requests::signing_in(&mut right, &written);
    let mut wrong_one = written.clone();
    requests::marked_passwords(&mut wrong_one, "-wrong");
    let mut wrong = right.clone();
    requests::signing_in(&mut wrong, &wrong_one);
    let mut tried: Vec<Asker<'_>> = asks
        .iter()
        .filter(|a| a.who != TAKEN)
        .map(|a| Asker {
            who: a.who,
            by: a.by,
            body: a.body.clone(),
            to: None,
        })
        .collect();
    for (who, body) in [("the right password", right), ("a wrong password", wrong)] {
        tried.push(Asker {
            who,
            by: As::Nobody,
            body: Some(body.to_string()),
            to: Some(("POST".into(), path.clone())),
        });
    }
    let theirs = observe(run, old, route, &tried)?;
    let ours = observe(run, new, route, &tried)?;
    let now = now();
    let (before, _) = theirs.evened(now);
    let (after, _) = ours.evened(now);
    let at = tried.len() - 2;
    let status = |seen: &Seen, n: usize| seen.replies[n].as_ref().map(|r| r.status);
    if status(&ours, at) == Some(501) {
        return not("its login address is not converted");
    }
    let mut differences = Vec::new();
    for n in at..tried.len() {
        let said = judge::replies(before[n].as_ref(), after[n].as_ref());
        differences.extend(
            said.iter()
                .map(|d| format!("signing in after it, {}: {d}", tried[n].who)),
        );
    }
    let ok = |n| status(&theirs, n).is_some_and(|s| s / 100 == 2);
    if !ok(at) {
        return not("the old app did not take the password that was sent at its login address");
    }
    if ok(at + 1) {
        return not("the old app takes a wrong password at its login address too");
    }
    Ok((differences, None))
}

/// The token of an answer that signs a user in.
fn token_in(value: &Value, depth: u8) -> Option<String> {
    let object = value.as_object()?;
    for (name, value) in object {
        let name = name.to_ascii_lowercase().replace('_', "");
        if ["token", "accesstoken", "jwt", "jwttoken"].contains(&name.as_str())
            && let Some(token) = value.as_str()
            && (8..4096).contains(&token.len())
            && token.chars().all(|c| c.is_ascii_graphic())
        {
            return Some(token.to_string());
        }
        if depth < 2
            && let Some(found) = token_in(value, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

/// What the run on the old app that makes the start of all others found.
#[derive(Default)]
struct Found {
    document: Option<Value>,
    sign: SignIn,
    /// How many made-up users could sign in to the old app.
    users: usize,
    registers: bool,
    /// What the app answered when a user was to be made.
    answered: String,
    /// How the old app takes a token was not seen.
    guessed: bool,
    /// The rows that are in the database each run starts with.
    known: requests::Known,
    /// The logins of the made-up users, as the old app gave them.
    logins: Vec<String>,
    /// Which columns name which of them.
    named: Users,
}

fn first_look(at: &Talk<'_>, routes: &[Route], actions: &[bodies::Action]) -> Found {
    let mut found = Found {
        document: DOCUMENTS.iter().find_map(|path| {
            let reply = at
                .send("GET", path, None, None)
                .filter(|r| r.status == 200)?;
            let value: Value = serde_json::from_slice(&reply.body).ok()?;
            value.get("paths")?.is_object().then_some(value)
        }),
        ..Found::default()
    };
    let mut planned = requests::plan(found.document.as_ref(), routes);
    if found.document.is_none() {
        requests::typed(&mut planned, actions);
    }
    found.sign = SignIn::of(found.document.as_ref(), &planned);
    found.registers = found.sign.register.is_some() || found.sign.login.is_some();
    let (users, answered, guessed) = found.sign.users(at);
    found.users = users.len();
    found.answered = answered;
    found.guessed = guessed;
    found
}

/// What is asked: the plan, with the rows of the start in its paths.
fn plan_of(found: &Found, routes: &[Route], actions: &[bodies::Action]) -> Vec<Planned> {
    let mut planned = requests::plan(found.document.as_ref(), routes);
    if found.document.is_none() {
        requests::typed(&mut planned, actions);
    }
    requests::changed(&mut planned);
    found.known.put(&mut planned);
    planned
}

/// Makes rows through the app's own routes, as the first user, and reads its
/// lists: they become part of the start of every run, so that both apps are
/// asked about rows that are there.
fn rows_made(at: &Talk<'_>, found: &mut Found, routes: &[Route], actions: &[bodies::Action]) {
    let users = found.sign.users(at).0;
    found.logins.clone_from(&users);
    let login = users.first().map(String::as_str);
    let mut planned = requests::plan(found.document.as_ref(), routes);
    if found.document.is_none() {
        requests::typed(&mut planned, actions);
    }
    // What made the users told who they are.
    for (path, body) in [&found.sign.register, &found.sign.login]
        .into_iter()
        .flatten()
    {
        let body = requests::as_user(body, "made-up-user-a").to_string();
        if let Some(reply) = at
            .send("POST", path, None, Some(&body))
            .filter(|r| r.status / 100 == 2)
        {
            found.known.add(path, &reply.body);
        }
    }
    for route in requests::creates(&planned) {
        let Body::Json(body) = &route.body else {
            continue;
        };
        let path = match route.path.contains('{') {
            false => route.sent.clone(),
            true => match found.known.fill(&route.path) {
                Some(path) => path,
                None => continue,
            },
        };
        let reply = at.send("POST", &path, login, Some(&body.to_string()));
        if let Some(reply) = reply.filter(|r| r.status / 100 == 2) {
            found.known.add(&route.path, &reply.body);
        }
    }
    for route in planned
        .iter()
        .filter(|p| p.method == "GET" && !p.path.contains('{'))
        .take(MOST_ROUTES)
    {
        let reply = at.send("GET", &route.sent, login, None);
        if let Some(reply) = reply.filter(|r| r.status / 100 == 2) {
            found.known.add(&route.path, &reply.body);
        }
    }
}

/// The database as the old app leaves it after its start and after the made-up
/// users were made, and what was found on the way.
fn seed(
    run: &mut Run<'_>,
    old: &App,
    routes: &[Route],
    actions: &[bodies::Action],
) -> Result<Found, String> {
    let connections = old.needs.files();
    let mut seeds = Vec::new();
    let mut named = Users::default();
    let (found, _, _) = session(
        run,
        old,
        |at| {
            let mut found = first_look(at, routes, actions);
            rows_made(at, &mut found, routes, actions);
            found
        },
        |run, boxed| {
            seeds = copied(run, boxed, connections)?;
            let rows = read_rows(run, boxed, connections)?;
            named = Users::of(&rows, &links(run, boxed, connections)?);
            Ok(Rows::new())
        },
    )?;
    run.seed = seeds;
    Ok(Found { named, ..found })
}

/// The databases of a box as the start of later runs.
fn copied(
    run: &Run<'_>,
    boxed: &LockedBox,
    connections: usize,
) -> Result<Vec<Option<Vec<u8>>>, String> {
    let mut seeds = Vec::new();
    for number in 0..connections {
        let file = database(&boxed.source_dir(), number);
        if !file.is_file() {
            seeds.push(None);
            continue;
        }
        // One file that holds all, whatever journal was left.
        let whole = boxed.source_dir().join(format!("{DATA}/seed-{number}.db"));
        let sql = format!("vacuum into '{}'", whole.display());
        query(run, boxed, &file, &sql)?;
        let inside = Path::new(DATA).join(format!("seed-{number}.db"));
        let bytes = boxed
            .read_output(&inside, SEED)
            .map_err(|e| format!("the test database cannot be copied: {e}"))?;
        seeds.push(Some(bytes));
    }
    Ok(seeds)
}

/// The foreign keys of the databases; tables are named as [`read_rows`] does.
fn links(run: &Run<'_>, boxed: &LockedBox, connections: usize) -> Result<Vec<Link>, String> {
    let mut links = Vec::new();
    for number in 0..connections {
        let file = database(&boxed.source_dir(), number);
        if !file.is_file() {
            continue;
        }
        let found = query(
            run,
            boxed,
            &file,
            "select m.name as t, f.\"from\" as c, f.\"table\" as tt, f.\"to\" as tc \
             from sqlite_master m join pragma_foreign_key_list(m.name) f \
             where m.type='table'",
        )?;
        for one in listed(&found)? {
            let of = |name: &str| one[name].as_str().map(str::to_string);
            let (Some(table), Some(column), Some(to_table), Some(to)) =
                (of("t"), of("c"), of("tt"), of("tc"))
            else {
                continue;
            };
            let named = |table: String| match connections {
                1 => table,
                _ => format!("{number}.{table}"),
            };
            links.push(Link {
                table: named(table),
                column,
                to_table: named(to_table),
                to,
            });
        }
    }
    Ok(links)
}

/// The start with relations in it, made by the old app's own addresses: both
/// users follow, favourite and the like, and the second user has rows of their
/// own, which the first one is in no relation to.
fn related(
    run: &mut Run<'_>,
    old: &App,
    found: &Found,
    planned: &[Planned],
) -> Result<Vec<Option<Vec<u8>>>, String> {
    let connections = old.needs.files();
    let mut seeds = Vec::new();
    session(
        run,
        old,
        |at| {
            let users = found.sign.users(at).0;
            let send = |user: &String, route: &Planned, body: Option<String>| {
                let path = match route.path.contains('{') {
                    false => Some(route.sent.clone()),
                    true => found.known.fill(&route.path),
                };
                if let Some(path) = path {
                    at.send("POST", &path, Some(user), body.as_deref());
                }
            };
            if let Some(second) = users.get(1) {
                for route in requests::creates(planned) {
                    let Body::Json(body) = &route.body else {
                        continue;
                    };
                    let mut body = body.clone();
                    requests::marked(&mut body, "-second");
                    send(second, route, Some(body.to_string()));
                }
            }
            for route in requests::relations(planned) {
                for user in users.iter().take(2) {
                    send(user, route, None);
                }
            }
        },
        |run, boxed| {
            seeds = copied(run, boxed, connections)?;
            Ok(Rows::new())
        },
    )?;
    Ok(seeds)
}

/// What could not be asked from the start with relations is not proven.
fn unseen(one: &mut Judged, why: String) {
    if one.state == State::Proven {
        one.state = State::NotProven;
        one.proof = why;
    } else {
        one.proof = format!("{}; {why}", one.proof);
    }
}

fn not_compared(route: &Planned, why: impl Into<String>, requests: usize) -> Judged {
    let why = why.into();
    Judged {
        state: match requests {
            0 => State::NotTried,
            _ => State::NotProven,
        },
        proof: why.clone(),
        answered: 0,
        refused: 0,
        method: route.method.clone(),
        path: route.path.clone(),
        verdict: Verdict::NotCompared,
        requests,
        asked: Vec::new(),
        skipped: Vec::new(),
        why,
        differences: Vec::new(),
    }
}

/// The start with relations in it, and what each app's databases hold then.
struct Related {
    seed: Vec<Option<Vec<u8>>>,
    old: Start,
    new: Start,
}

/// Whether an address that was the same is asked once more with relations made
/// before: every GET, which may show by them (a `following`, a list), and a
/// removal of one that was not proven.
fn needs_relations(one: &Judged, route: &Planned, planned: &[Planned]) -> bool {
    one.verdict == Verdict::Same
        && match route.method.as_str() {
            "GET" => matches!(one.state, State::Proven | State::NotProven),
            "DELETE" => {
                one.state == State::NotProven
                    && requests::relations(planned)
                        .iter()
                        .any(|r| requests::same_path(r, route))
            }
            _ => false,
        }
}

fn with_relations(
    run: &mut Run<'_>,
    sides: [&Against<'_>; 2],
    found: &Found,
    planned: &[Planned],
) -> Result<Related, String> {
    let [old, new] = sides;
    let seed = related(run, old.app, found, planned)?;
    let base = std::mem::replace(&mut run.seed, seed);
    let starts =
        start(run, old.app, old.sign).and_then(|a| Ok((a, start(run, new.app, new.sign)?)));
    let seed = std::mem::replace(&mut run.seed, base);
    let (old, new) = starts?;
    Ok(Related { seed, old, new })
}

/// The address asked once more from the start with relations.
fn judged_again(
    run: &mut Run<'_>,
    sides: [&Against<'_>; 2],
    related: &Related,
    route: &Planned,
    found: &Found,
) -> Result<Judged, String> {
    let [old, new] = sides;
    let old = Against {
        start: &related.old,
        ..*old
    };
    let new = Ok(Against {
        start: &related.new,
        ..*new
    });
    let base = std::mem::replace(&mut run.seed, related.seed.clone());
    let again = judged(run, &old, &new, route, found, true);
    run.seed = base;
    again
}

/// Whether the old app takes a token that an answer of the new app holds.
fn token_taken(
    run: &mut Run<'_>,
    old: &App,
    found: &Found,
    route: &Planned,
    asks: &[Asker<'_>],
    replies: &[Option<Reply>],
) -> Result<Option<bool>, String> {
    let token = replies.iter().enumerate().find_map(|(at, r)| {
        let r = r.as_ref().filter(|r| r.status / 100 == 2)?;
        Some((at, token_in(&serde_json::from_slice(&r.body).ok()?, 0)?))
    });
    let Some((at_ask, token)) = token else {
        return Ok(None);
    };
    // The user a token is of may be one that a request made: the old app is
    // asked the same up to there first.
    let before = match writes(route) || route.method == "POST" {
        true => &asks[..asks.len().min(at_ask + 1)],
        false => &[],
    };
    let (taken, _, _) = session(
        run,
        old,
        |at| {
            if !before.is_empty() {
                let users = found.sign.users(at).0;
                for ask in before {
                    let login = match ask.by {
                        As::User(n) => users.get(n).map(String::as_str),
                        _ => None,
                    };
                    at.send(&route.method, &route.sent, login, ask.body.as_deref());
                }
            }
            let (line, _) = found.sign.written(at, &token);
            let changed = tampered(&line);
            found.sign.probes.iter().any(|probe| {
                let ask = |login: &str| at.send("GET", probe, Some(login), None);
                ask(&line).is_some_and(|r| r.status / 100 == 2)
                    && ask(&changed).is_some_and(|r| proven::turned_down(r.status))
            })
        },
        |_, _| Ok(Rows::new()),
    )?;
    Ok(Some(taken))
}

const RAN_OUT: &str = "the login ran out during the comparison";

/// [`judged_once`]; where a request was turned down because its login had
/// ended, once more with new logins. That is never a fault of the new app.
fn judged(
    run: &mut Run<'_>,
    old: &Against<'_>,
    new: &Result<Against<'_>, String>,
    route: &Planned,
    found: &Found,
    login: bool,
) -> Result<Judged, String> {
    let before = run.ran_out;
    let first = judged_once(run, old, new, route, found, login)?;
    if run.ran_out == before || first.state == State::Proven {
        return Ok(first);
    }
    if let Some(again) = run.again.as_mut() {
        again.until = None;
    }
    let before = run.ran_out;
    let second = judged_once(run, old, new, route, found, login)?;
    if run.ran_out == before || second.state == State::Proven {
        return Ok(second);
    }
    let mut none = not_compared(route, RAN_OUT, second.requests);
    none.asked = second.asked;
    Ok(none)
}

fn judged_once(
    run: &mut Run<'_>,
    old: &Against<'_>,
    new: &Result<Against<'_>, String>,
    route: &Planned,
    found: &Found,
    login: bool,
) -> Result<Judged, String> {
    if route.body == Body::Unknown {
        let why = route.why.as_deref().map(|w| format!(": {w}"));
        let why = format!("no request body is known for it{}", why.unwrap_or_default());
        return Ok(not_compared(route, why, 0));
    }
    let rows_before = old.start.rows();
    // Each request sends values of its own, the same to both apps.
    let body = |tag: &str| match &route.body {
        // A user that is not there yet is made; one that is there signs in.
        body @ Body::Json(_) if requests::is_one_of(route, &["register", "signup", "users"]) => {
            Some(requests::as_user(body, &format!("made-up-new-{tag}")).to_string())
        }
        body @ Body::Json(_) if requests::is_one_of(route, &["login", "signin"]) => {
            Some(requests::as_user(body, "made-up-user-a").to_string())
        }
        Body::Json(value) => Some(requests::own(value, tag, rows_before).to_string()),
        _ => None,
    };
    let asker = |who, by, body: Option<String>| Asker {
        who,
        by,
        body,
        to: None,
    };
    let mut asks = vec![asker("no login", As::Nobody, body("n"))];
    let users = found.users;
    if users > 0 {
        asks.push(asker("a user", As::User(0), body("a")));
        asks.push(asker("another user", As::User(1), body("b")));
        asks.push(asker("a changed login", As::Changed, body("c")));
    } else if login {
        asks.push(asker("a made-up login", As::Wrong, body("w")));
    }
    // A row of the first user: the others are asked before its owner, who may
    // delete it.
    if requests::names_a_row(route, rows_before) && writes(route) && users > 0 {
        asks.swap(1, 3);
    }
    // What one user has taken, another asks for.
    let taken = Some(&route.body)
        .filter(|b| matches!(b, Body::Json(v) if requests::holds_a_name(v)))
        .filter(|_| writes(route) && users > 1);
    if taken.is_some() {
        asks.push(asker(TAKEN, As::User(1), body("a")));
    }
    let by = if users > 0 { As::User(0) } else { As::Nobody };
    for (who, other) in &route.others {
        asks.push(asker(who, by, Some(other.to_string())));
    }

    // A guarded address is also asked with tokens that are to be turned down.
    let bad = match found.logins.first() {
        Some(line) if users > 0 => tokens::bad(line, &run.key).map(|_| ()),
        _ => Err("no made-up user has a token".into()),
    };
    let with_bad = |asks: &mut Vec<_>| {
        if bad.is_ok() {
            let more = tokens::PROBES.iter().enumerate();
            let sent = more.map(|(n, who)| asker(who, As::Bad(n), body(&format!("e{n}"))));
            asks.splice(1..1, sent);
        }
    };
    if route.checked {
        with_bad(&mut asks);
    }

    // Order of proof: the old app against itself first.
    let mut first = observe(run, old, route, &asks)?;
    // A check that no source showed: the request without a login did.
    let turned_down = first.replies.first().and_then(Option::as_ref);
    if !route.checked && bad.is_ok() && turned_down.is_some_and(|r| proven::turned_down(r.status)) {
        with_bad(&mut asks);
        first = observe(run, old, route, &asks)?;
    }
    let again = observe(run, old, route, &asks)?;
    let now = now();
    let (replies, rows) = first.evened(now);
    let (replies_again, rows_again) = again.evened(now);
    if first.users < users || again.users < users {
        let why = "the made-up user could not sign in to the old app again";
        return Ok(not_compared(route, why, 0));
    }
    let mut unstable = Vec::new();
    for ((ask, a), b) in asks.iter().zip(&replies).zip(&replies_again) {
        let said = judge::replies(a.as_ref(), b.as_ref());
        unstable.extend(said.iter().map(|d| format!("{}: {d}", ask.who)));
    }
    unstable.extend(judge::rows(&rows, &rows_again));
    if let Some(one) = unstable.first() {
        let said = one.replace("old ", "first ").replace("new ", "then ");
        let why = format!("the old app does not answer the same twice ({said})");
        return Ok(not_compared(route, why, 0));
    }
    if replies.iter().any(Option::is_none) {
        return Ok(not_compared(route, "the old app gave no answer", 0));
    }

    let new = new.as_ref().map_err(Clone::clone)?;
    let seen = observe(run, new, route, &asks)?;
    let (theirs, their_rows) = seen.evened(now);
    // What a user does cannot be compared where that user cannot sign in.
    let no_login = seen.users < users;
    let mut differences = Vec::new();
    let asked: Vec<String> = asks.iter().map(|a| a.who.to_string()).collect();
    let (mut compared, mut unserved, mut unsigned) = (0, 0, 0);
    for ((ask, a), b) in asks.iter().zip(&replies).zip(&theirs) {
        if b.as_ref().is_some_and(|b| b.status == 501) {
            unserved += 1;
            continue;
        }
        if no_login && ask.by.needs_a_user() {
            unsigned += 1;
            continue;
        }
        compared += 1;
        let said = judge::replies(a.as_ref(), b.as_ref());
        differences.extend(said.iter().map(|d| format!("{}: {d}", ask.who)));
    }
    // What a route that is not served did not write says nothing.
    if unserved == 0 && unsigned == 0 {
        differences.extend(judge::rows(&rows, &their_rows));
    }
    // Where the old app lets the second user write another's address, the
    // sum of all requests is not enough.
    let accepted = |who: &str| {
        let mut of = asks.iter().zip(&replies);
        of.any(|(a, r)| a.who == who && r.as_ref().is_some_and(|r| r.status / 100 == 2))
    };
    let mut any_user = None;
    if differences.is_empty()
        && unserved == 0
        && unsigned == 0
        && writes(route)
        && requests::names_a_row(route, rows_before)
        && accepted("another user")
        && accepted("a user")
        && !rows.is_empty()
    {
        let sides = [(old, &first), (new, &seen)];
        let (more, said) = one_by_one(run, sides, route, &asks, &found.named, now)?;
        differences.extend(more);
        any_user = Some(said);
    }
    let mut hash = None;
    if first.hashed || seen.hashed {
        hash = Some("it stores a password hash, and signing in after it was not tried".into());
        if differences.is_empty() && unserved == 0 && unsigned == 0 {
            let sides = [(old, &first), (new, &seen)];
            let (more, why) =
                signed_in(run, [sides[0].0, sides[1].0], route, &asks, &first, found)?;
            differences.extend(more);
            hash = why;
        }
    }
    let reached = replies.iter().flatten().any(|r| r.status / 100 == 2);
    let (verdict, mut why) = if !differences.is_empty() {
        (
            Verdict::Different,
            "the new app does not do the same".into(),
        )
    } else if unserved > 0 {
        let old: Vec<String> = replies
            .iter()
            .flatten()
            .map(|r| r.status.to_string())
            .collect();
        (
            Verdict::NotCompared,
            format!(
                "the new app does not serve it: it answers 501; the old app answered {} the same \
                 twice",
                old.join(", ")
            ),
        )
    } else if unsigned > 0 {
        (
            Verdict::NotCompared,
            format!(
                "the made-up user could not sign in to the new app; the {compared} requests \
                 without that user were the same"
            ),
        )
    } else if !reached {
        (
            Verdict::NotCompared,
            format!(
                "the old app turned all {compared} requests down, the same as the new one, so \
                 what the route does was not seen"
            ),
        )
    } else if login && users == 0 {
        (
            Verdict::NotCompared,
            format!("no valid user could be made; the {compared} requests made were the same"),
        )
    } else {
        (
            Verdict::Same,
            format!("the same for {compared} requests ({})", asked.join(", ")),
        )
    };
    let (state, proof, answered, refused) = {
        let asked: Vec<proven::Asked<'_>> = asks
            .iter()
            .zip(&first.replies)
            .filter_map(|(ask, reply)| {
                let reply = reply.as_ref()?;
                Some(proven::Asked {
                    who: ask.who,
                    status: reply.status,
                    content: proven::content(&reply.body),
                })
            })
            .collect();
        let answered = asked
            .iter()
            .filter(|a| a.status / 100 == 2 && a.content)
            .count();
        let refused = asked
            .iter()
            .filter(|a| proven::turned_down(a.status))
            .count();
        let (state, proof) = match verdict {
            Verdict::Different => (State::Different, differences.join("; ")),
            Verdict::NotCompared if compared == 0 || unserved > 0 => (State::NotTried, why.clone()),
            Verdict::NotCompared => (State::NotProven, why.clone()),
            Verdict::Same => {
                let token = token_taken(run, old.app, found, route, &asks, &seen.replies)?;
                let no = proven::refused(&proven::Seen {
                    write: writes(route),
                    of_a_row: requests::names_a_row(route, rows_before),
                    guarded: route.checked
                        || asked
                            .iter()
                            .any(|a| a.who == "no login" && proven::turned_down(a.status)),
                    asked: &asked,
                    wrote: rows.values().any(|r| !r.is_empty()),
                    hashed: hash.clone(),
                    token,
                    any_user,
                    bad_tokens: bad.clone(),
                });
                match no {
                    Some(why) => (State::NotProven, why),
                    None => (State::Proven, why.clone()),
                }
            }
        };
        (state, proof, answered, refused)
    };
    let mut skipped = Vec::new();
    if found.guessed {
        if !reached {
            why.push_str(&format!("; {GUESSED}"));
        }
        if route.guarded || !reached {
            skipped.push(format!("what a signed-in user gets: {GUESSED}"));
        }
    }
    if first.hashed || seen.hashed {
        why.push_str("; a password hash was stored: changed, value not compared");
        skipped.push("the value of a stored password hash".to_string());
    }
    let rows_compared = unserved == 0 && unsigned == 0;
    if !(old.start.is_empty() && new.start.is_empty()) {
        if rows_compared {
            why.push_str("; rows are compared by what the requests changed");
            let made = old.start.made_at_start();
            if !made.is_empty() {
                let mut tables: Vec<&str> = made
                    .iter()
                    .filter_map(|c| c.rsplit_once('.').map(|(table, _)| table))
                    .collect();
                tables.dedup();
                skipped.push(format!(
                    "values that the app makes anew at each start, in rows that were there before \
                     (tables {})",
                    tables.join(", ")
                ));
            }
        } else {
            skipped.push("the rows of the databases".to_string());
        }
    } else {
        why.push_str("; no database was seen, so no rows were compared");
    }
    Ok(Judged {
        method: route.method.clone(),
        path: route.path.clone(),
        verdict,
        requests: compared,
        asked,
        skipped,
        why,
        differences,
        state,
        proof,
        answered,
        refused,
    })
}

/// Whether a request of this kind is to change data. A sign-in is not: it
/// changes a row only where a password hash is made anew.
fn writes(route: &Planned) -> bool {
    !["GET", "HEAD"].contains(&route.method.as_str())
        && !requests::is_one_of(route, &["login", "signin", "token"])
}

/// Builds both apps, asks them the same and says, route by route, whether they
/// did the same. It never fails the run.
pub fn compare(
    consent: Consent,
    old_source: &Path,
    ask: &Ask<'_>,
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
) -> Comparison {
    let mut done = Comparison::default();
    if let Err(e) = compared(consent, old_source, ask, cancel, show, &mut done) {
        done.failed = Some(e);
    }
    done
}

fn compared(
    consent: Consent,
    old_source: &Path,
    ask: &Ask<'_>,
    cancel: &AtomicBool,
    show: &mut dyn FnMut(&str),
    done: &mut Comparison,
) -> Result<(), String> {
    let dotnet = preflight::dotnet_root().ok_or(".NET is not installed")?;
    let old = built(consent, old_source, ask.app, cancel, show)
        .map_err(|e| format!("the old app: {e}"))?;
    let mut new = match ask.new {
        Side::DotNet { source, app } => built(consent, source, app, cancel, show),
        Side::Program(program) => staged(program, &old),
    }
    .map_err(|e| format!("the new app: {e}"))?;
    let mut run = Run {
        consent,
        dotnet,
        key: oldapp::test_key().map_err(|e| format!("no test key: {e}"))?,
        seed: Vec::new(),
        cancel,
        left_behind: Vec::new(),
        again: None,
        ran_out: 0,
    };
    let actions = bodies::actions(old_source);
    let found =
        seed(&mut run, &old, ask.routes, &actions).map_err(|e| format!("the old app: {e}"))?;
    let planned = plan_of(&found, ask.routes, &actions);
    let login = found.registers || planned.iter().any(|p| p.guarded);
    done.notes.push(if found.document.is_some() {
        "Requests come from the old app's OpenAPI document and the routes of the graph.".into()
    } else {
        "The old app has no OpenAPI document: requests come from the routes of the graph, and \
         request bodies from the types of its controller actions where those are certain."
            .into()
    });
    let engines = &old.needs.databases;
    if !engines.is_empty() && !engines.iter().any(|d| d == "SQLite") {
        done.notes.push(format!(
            "The old app uses {} and has no SQLite provider: its own settings cannot switch it \
             to SQLite. No database was given to it.",
            engines.join(", ")
        ));
    }
    for (which, app) in [("old", &old), ("new", &new)] {
        done.notes.extend(left_out(which, &app.not_copied));
    }
    done.notes.push(match (login, found.users) {
        (false, _) => "No login was found: every request is made without one.".into(),
        (true, 0) => {
            let answered = match found.answered.as_str() {
                "" => "no route that makes or signs in a user was found".to_string(),
                said => said.to_string(),
            };
            format!("No valid user could be made ({answered}): no route behind a login is proven.")
        }
        (true, n) => format!(
            "{n} made-up users were made in the old app. A new app that cannot sign them in is \
             asked with the old app's logins, as behind the front."
        ),
    });
    if found.guessed {
        done.notes.push(format!("Login: {GUESSED}."));
    }
    done.notes.push(
        "Each run starts with the database as the old app makes it, with made-up users. Your own \
         data is not used. Evened out: ids and times made by a run, token signatures and trace ids. \
         Rows are compared by what the requests changed, each app against its own start; a \
         password hash that a request stores is changed, value not compared."
            .into(),
    );
    done.notes.push(format!(
        "Same means the same on the requests tried, for what is listed: status, body, database \
         rows and these headers: {}. Not checked: times up to half an hour apart, seconds against \
         milliseconds, which fixed id is used, other headers, cookie values and end dates, unsigned \
         tokens (guarded addresses get an expired one, a wrong issuer and audience and another \
         key) and requests of a web \
         page from another address.",
        judge::HEADERS.join(", ")
    ));

    let sign = (found.users > 0).then_some(&found.sign);
    show("Reading what each app's databases hold before any request");
    let old_start = start(&mut run, &old, sign).map_err(|e| format!("the old app: {e}"))?;
    let new_sign = sign.map(|s| SignIn {
        kept: found.logins.clone(),
        ..s.clone()
    });
    let new_sign = new_sign.as_ref();
    run.again = sign.map(|s| Again {
        old: &old,
        sign: s.clone(),
        logins: found.logins.clone(),
        until: None,
        own: false,
    });
    let mut new_start = start(&mut run, &new, new_sign);
    while let Some(name) = new_start
        .as_ref()
        .err()
        .and_then(|why| given(&mut new, why))
    {
        done.notes.push(made_up(&name));
        new_start = start(&mut run, &new, new_sign);
    }
    let new_start = new_start.map_err(|e| format!("the new app: {e}"));
    let old_side = Against {
        app: &old,
        sign,
        start: &old_start,
    };
    let new_side = match &new_start {
        Ok(start) => Ok(Against {
            app: &new,
            sign: new_sign,
            start,
        }),
        Err(why) => Err(why.clone()),
    };

    let started = Instant::now();
    let mut relations: Option<Result<Related, String>> = None;
    for (number, route) in planned.iter().enumerate() {
        let mut one = if cancel.load(Ordering::Relaxed) {
            not_compared(route, "you stopped the run", 0)
        } else if number >= MOST_ROUTES || started.elapsed() > WHOLE {
            not_compared(route, "more routes than one run covers", 0)
        } else {
            let asks_login = login || route.guarded;
            judged(&mut run, &old_side, &new_side, route, &found, asks_login)
                .unwrap_or_else(|e| not_compared(route, format!("it could not be run: {e}"), 0))
        };
        if let Ok(new_side) = &new_side
            && found.users > 1
            && !cancel.load(Ordering::Relaxed)
            && needs_relations(&one, route, &planned)
            && !requests::relations(&planned).is_empty()
        {
            let sides = [&old_side, new_side];
            let related = relations.get_or_insert_with(|| {
                show("Making relations in the old app for the addresses that need them");
                with_relations(&mut run, sides, &found, &planned)
            });
            let again = match related {
                Ok(related) => judged_again(&mut run, sides, related, route, &found),
                Err(why) => Err(why.clone()),
            };
            match again {
                Ok(mut again) if again.verdict != Verdict::NotCompared => {
                    let said = "with relations made before the requests";
                    again.why = format!("{}; {said}", again.why);
                    again.proof = format!("{}; {said}", again.proof);
                    one = again;
                }
                Ok(again) => unseen(&mut one, format!("with relations: {}", again.why)),
                Err(why) => unseen(&mut one, format!("no relations: {why}")),
            }
        }
        show(&format!(
            "{} {}: {}",
            one.method,
            one.path,
            match one.verdict {
                Verdict::Same => "same",
                Verdict::Different => "different",
                Verdict::NotCompared => "not compared",
            }
        ));
        if let Some(why) = survived(&one.why) {
            done.routes.clear();
            return Err(why);
        }
        done.routes.push(one);
    }
    done.left_behind = run.left_behind;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxed::BoxError;

    /// N13: the run does not go on, and does not end as a normal result.
    #[test]
    fn a_program_that_could_not_be_ended_ends_the_run() {
        let e = BoxError::Sweep {
            source: std::io::Error::other("processes of the box would not end"),
        };
        for why in [
            format!("it could not be run: {e}"),
            "the box: processes of the box would not end".into(),
        ] {
            assert!(survived(&why).unwrap().contains("restart"), "{why}");
        }
        assert_eq!(survived("it could not be run: it did not start"), None);
    }

    #[test]
    fn rows_read_together_are_told_apart_by_the_mark() {
        let out = "[{\"m\":1}]\n[{\"Id\":1},\n{\"Id\":2}]\n[{\"m\":1}]\n[{\"m\":1}]\n[{\"n\":1}]\n";
        let found = sections(out, "m", 3).unwrap();
        assert_eq!(found.iter().map(Vec::len).collect::<Vec<_>>(), [2, 0, 1]);
        // A table missing, and rows with no table: read one by one instead.
        assert_eq!(sections(out, "m", 4), None);
        assert_eq!(sections("[{\"Id\":1}]", "m", 1), None);
        assert_eq!(sections("[{\"m\":1}]\n[{\"Id\"", "m", 1), None);
    }

    /// "it did not start: " with nothing after it told the user nothing.
    #[test]
    fn a_start_that_failed_always_says_how() {
        let ran = |exit_code, stopped| Outcome {
            exit_code,
            stdout: String::new(),
            stderr: String::new(),
            stopped,
            swept: 0,
            refused: Vec::new(),
            sent: 0,
        };
        let said = |code, stopped| did_not_start(&ran(code, stopped), &[]);
        assert!(said(Some(3), None).contains("with code 3 and wrote nothing"));
        assert!(said(None, None).contains("a crash or a signal"));
        assert!(said(None, Some(Stop::Cancelled)).contains("did not answer in 90 s"));
        let lines = ["made-up: no port".to_string()];
        assert!(did_not_start(&ran(Some(1), None), &lines).ends_with("code 1: made-up: no port"));
    }

    #[test]
    fn only_the_name_of_a_key_is_taken_from_what_a_new_app_says() {
        let said =
            |name: &str| format!("it did not start: Start stopped: the setting {name} is not set");
        assert_eq!(
            asked_key(&said("PasswordHasher:LegacyKey")).as_deref(),
            Some("PasswordHasher:LegacyKey")
        );
        for name in ["Jwt:Issuer", "a key", "x=Key", &"Key".repeat(40)] {
            assert_eq!(asked_key(&said(name)), None, "{name}");
        }
        assert_eq!(asked_key("it did not start: Key is not set"), None);
    }
}
