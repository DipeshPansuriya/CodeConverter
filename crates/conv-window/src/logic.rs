//! What the window knows and says, with no drawing: tested without a screen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use conv_core::model::{CheckOutcome, Report, RouteAccess, Status};
use conv_core::progress::Event;
use conv_core::report::{self, TOKEN_CHECKED};
use conv_core::shares;

/// The new folder, beside the source: `<name>-rs`, and `-2`, `-3` if `taken`.
pub fn proposed_output(source: &Path, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let name = source.file_name()?.to_string_lossy().into_owned();
    let parent = source.parent()?;
    (1..100)
        .map(|n| match n {
            1 => parent.join(format!("{name}-rs")),
            n => parent.join(format!("{name}-rs-{n}")),
        })
        .find(|out| !taken(out))
}

/// Why the chosen output folder cannot be used; `None` if it can. The paths
/// are compared as given: the caller resolves links first.
pub fn refuse_output(source: &Path, out: &Path) -> Option<&'static str> {
    if out.starts_with(source) {
        Some("The new code cannot go inside your app's folder. Choose a folder outside it.")
    } else if source.starts_with(out) {
        Some("That folder holds your app. Choose another one.")
    } else {
        None
    }
}

/// A path that may wrap: a break chance after each `/`, nothing cut.
pub fn wrappable(path: &str) -> String {
    path.replace('/', "/\u{200b}")
}

/// The home folder written as `~`.
pub fn short_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Web addresses of a report, by what a caller gets.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    /// Found in the old app.
    pub found: usize,
    /// Answering with real code, in a project that builds.
    pub working: usize,
}

pub fn addresses(report: &Report) -> Addresses {
    let working = match report.check {
        Some(CheckOutcome::Passed) => report
            .routes
            .iter()
            .filter(|r| !r.verb.is_empty() && r.open && r.reach.is_none())
            .count(),
        _ => 0,
    };
    Addresses {
        found: report::routes_found(report),
        working,
    }
}

/// The two lines at the top of the result.
pub fn headline(report: &Report) -> (String, String) {
    let at = addresses(report);
    let (top, under) = match report.check {
        Some(CheckOutcome::Cancelled) => (
            "You stopped it.".to_owned(),
            "The new project is not finished. Your old app was not changed.",
        ),
        Some(CheckOutcome::Failed) => (
            "The new project does not build yet.".to_owned(),
            "Keep using your old app. It was not changed.",
        ),
        Some(CheckOutcome::NotRun) | None => (
            "The new code is written, but not checked.".to_owned(),
            "The build could not run. Is Rust installed? Your old app was not changed.",
        ),
        Some(CheckOutcome::Passed) if at.working == 0 && at.found == 0 => (
            "Your new project is built.".to_owned(),
            "I found no web address in your app. Your old app was not changed.",
        ),
        Some(CheckOutcome::Passed) if at.working == 0 => (
            "Your new project is built.\nIt does not answer yet.".to_owned(),
            "Keep using your old app. It was not changed.",
        ),
        Some(CheckOutcome::Passed) => (
            format!(
                "{} of {} web addresses {} real Rust code.",
                at.working,
                at.found,
                if at.working == 1 { "has" } else { "have" }
            ),
            "It builds. It has not been compared with your old app, so keep using that.",
        ),
    };
    (top, under.to_owned())
}

/// Why Run is off; `None` if at least one address really works.
pub fn run_blocked(report: &Report) -> Option<&'static str> {
    match report.check {
        Some(CheckOutcome::Passed) if addresses(report).working > 0 => None,
        Some(CheckOutcome::Passed) => Some("Run is off: no web address works yet."),
        _ => Some("Run is off: the new project has not been built."),
    }
}

/// One cause of work that is left.
#[derive(Debug)]
pub struct Cause {
    pub title: &'static str,
    pub what: &'static str,
    pub next: &'static str,
    /// Written and waiting for a look, not missing.
    pub written: bool,
    pub functions: Vec<Left>,
}

/// One function that is left for the person.
#[derive(Debug, Clone)]
pub struct Left {
    /// What is shown: no two in one report are the same.
    pub name: String,
    /// The id the tool knows it by.
    pub symbol: String,
    pub source_path: String,
    pub output_path: String,
    /// Has Rust code that only needs a look.
    pub written: bool,
    /// The cause, in plain words.
    pub title: &'static str,
    pub what: &'static str,
}

/// Plain words for a cause; `None` is code that was written.
fn words(code: Option<&str>) -> (&'static str, &'static str, &'static str) {
    match code {
        None => (
            "Written, please check",
            "Rust code exists. Nobody has compared what it does yet.",
            "Read it beside your C#, then keep it or change it.",
        ),
        Some("BE-X002") => (
            "Database code",
            "Your database stays as it is. This code is not converted yet.",
            "Write the database calls by hand in the new project.",
        ),
        Some("BE-X003") => (
            "Needs a helper your app makes when it starts",
            "The converter does not make these helpers yet.",
            "Pass what the class needs by hand.",
        ),
        Some("BE-X004") => (
            "Steps that run around every request",
            "Code that runs before or after each request is not converted yet.",
            "Write these steps by hand in the new project.",
        ),
        Some("BE-X006") => (
            "Builds on another class",
            "This class takes over or changes what another class does.",
            "Write the class by hand, with everything it needs in one place.",
        ),
        Some("BE-X008") => (
            "A kind of data has no match in Rust",
            "The converter does not know what to use for it in Rust.",
            "Choose a Rust type (a kind of data) and write the code by hand.",
        ),
        Some("BE-X009" | "BE-X013") => (
            "A web address could not be converted",
            "The address was found, but its code was not converted.",
            "Write the code that answers it by hand in the new project.",
        ),
        Some("BE-X010") => (
            "Who may call it",
            "Something limits who may call this, and that is not converted.",
            "Write the check of who may call first, then the code that answers.",
        ),
        Some(_) => (
            "No rule for this kind of code yet",
            "The converter has not learnt this pattern.",
            "Write it by hand from the C# beside it.",
        ),
    }
}

/// What is left, grouped by cause, biggest first. A function counts once.
pub fn causes(report: &Report) -> Vec<Cause> {
    let api = shares::is_api(report);
    let mut groups: BTreeMap<&'static str, Cause> = BTreeMap::new();
    let left = report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| matches!(f.status, Status::Manual | Status::NeedsReview))
        .filter(|f| !report::is_declaration(f) && api(f));
    for function in left {
        let code = function
            .codes
            .iter()
            .map(|c| c.0.as_str())
            .find(|c| c.starts_with("BE-X"))
            .or_else(|| (function.status == Status::Manual).then_some(""));
        let (title, what, next) = words(code);
        groups
            .entry(title)
            .or_insert_with(|| Cause {
                title,
                what,
                next,
                written: code.is_none(),
                functions: Vec::new(),
            })
            .functions
            .push(Left {
                name: function_name(&function.symbol.0),
                symbol: function.symbol.0.clone(),
                source_path: function.source_path.clone(),
                output_path: function.output_path.clone(),
                written: function.status == Status::NeedsReview,
                title,
                what,
            });
    }
    let mut causes: Vec<Cause> = groups.into_values().collect();
    // What is missing before what only needs a look; then biggest first.
    causes.sort_by_key(|c| (c.written, usize::MAX - c.functions.len()));
    tell_apart(&mut causes);
    causes
}

/// Gives functions that read the same their file, and then a number.
fn tell_apart(causes: &mut [Cause]) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for left in causes.iter().flat_map(|c| &c.functions) {
        *seen.entry(left.name.clone()).or_default() += 1;
    }
    let mut given: BTreeMap<String, usize> = BTreeMap::new();
    for left in causes.iter_mut().flat_map(|c| &mut c.functions) {
        if seen[&left.name] < 2 {
            continue;
        }
        let file = left.source_path.rsplit('/').next().unwrap_or_default();
        let named = format!("{} (in {file})", left.name);
        let nth = given.entry(named.clone()).or_default();
        *nth += 1;
        left.name = match *nth {
            1 => named,
            n => format!("{named}, number {n}"),
        };
    }
}

/// `Type.Name` out of a symbol id.
pub fn function_name(id: &str) -> String {
    let id = id.rsplit_once("::").map_or(id, |(_, name)| name);
    let id = id.rsplit_once('#').map_or(id, |(_, name)| name);
    let id = id.split(['(', '~', '`']).next().unwrap_or(id);
    let parts: Vec<&str> = id.split('.').collect();
    parts[parts.len().saturating_sub(2)..].join(".")
}

/// The folder meant by what was typed or pasted: quotes and `~` as a terminal
/// or a file manager give them.
pub fn typed_path(typed: &str, home: Option<&Path>) -> Option<PathBuf> {
    let text = typed.trim().trim_matches(['"', '\'']).trim();
    if text.is_empty() {
        return None;
    }
    // What some programs give when a folder is copied or dragged.
    if let Some(rest) = text.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(percent_decoded(rest).into());
    }
    let text = if cfg!(windows) {
        text.to_owned()
    } else {
        text.replace("\\ ", " ")
    };
    match (text.strip_prefix('~'), home) {
        (Some(rest), Some(home)) => Some(home.join(rest.trim_start_matches('/'))),
        _ => Some(text.into()),
    }
}

/// `%20` as a space; what is no such code stays.
fn percent_decoded(text: &str) -> String {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let hex = part
            .get(..2)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                out.extend(&part.as_bytes()[2..]);
            }
            None => {
                out.push(b'%');
                out.extend(part.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Why a folder was not taken. `None`: it opened, and is a file.
pub fn cannot_open(folder: &Path, error: Option<std::io::ErrorKind>) -> String {
    use std::io::ErrorKind;
    match error {
        Some(ErrorKind::NotFound) => {
            format!(
                "There is no folder at {}. Check the path.",
                folder.display()
            )
        }
        Some(ErrorKind::PermissionDenied) => NOT_ALLOWED.into(),
        Some(_) => "That folder could not be opened.".into(),
        None => "That is a file. Give me the folder that holds your app.".into(),
    }
}

const NOT_ALLOWED: &str = "I am not allowed to read that folder. Give yourself permission to \
                           read it, or move your app, then try again.";

/// An error of the tool without the system's codes.
pub fn plain_error(why: &str) -> String {
    if why.contains("os error 13") {
        NOT_ALLOWED.into()
    } else if why.contains("os error 2)") {
        "A file or folder of your app is not there any more.".into()
    } else if why.contains("os error 28") {
        "The disk is full.".into()
    } else {
        why.to_owned()
    }
}

/// The same words and numbers as the terminal and the report.
pub fn plain(report: &Report) -> shares::Plain {
    shares::plain(report)
}

/// What the addresses wait for, the biggest first.
pub fn addresses_wait(report: &Report) -> Vec<String> {
    let causes = shares::causes(report).into_iter().filter(|c| c.routes > 0);
    causes
        .take(3)
        .map(|c| {
            let s = if c.routes == 1 { "" } else { "es" };
            format!("{} address{s}: {}", c.routes, c.title)
        })
        .collect()
}

/// What the AI did in this run. It never says AI wrote what no model wrote.
pub fn ai_said(report: &Report) -> String {
    let wrote = report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| f.llm_model.is_some())
        .count();
    let down = report
        .diagnostics
        .iter()
        .any(|d| d.message.starts_with("No local model answered"));
    let wrote_said = match wrote {
        0 => "AI wrote nothing".to_owned(),
        1 => "AI wrote only 1 function".to_owned(),
        n => format!("AI wrote only {n} functions"),
    };
    match (down, wrote) {
        (true, _) => format!("{NO_MODEL} So {wrote_said}. {START_MODEL}"),
        (false, 0) => "No AI wrote code in this run. Fixed rules did the work.".to_owned(),
        (false, 1) => "AI on this computer wrote 1 function. Please check it.".to_owned(),
        (false, n) => format!("AI on this computer wrote {n} functions. Please check them."),
    }
}

pub const NO_MODEL: &str = "No AI model answered on this computer.";
pub const START_MODEL: &str = "To use AI: start Splash or Ollama (AI programs that run on this computer), \
     then choose Convert again.";

/// An address that answers anyone: no login check is done.
fn unchecked(route: &RouteAccess) -> bool {
    !route.verb.is_empty() && report::opens(route) && route.why != TOKEN_CHECKED
}

/// How many web addresses answer anyone.
pub fn open_addresses(report: &Report) -> usize {
    report.routes.iter().filter(|r| unchecked(r)).count()
}

pub fn warning(report: &Report) -> Option<String> {
    let open = open_addresses(report);
    (open > 0).then(|| {
        format!(
            "{open} web {} no login check: anyone who can reach the app may call {}.",
            if open == 1 {
                "address has"
            } else {
                "addresses have"
            },
            if open == 1 { "it" } else { "them" },
        )
    })
}

/// An address of the running app to name: one a browser can open if there is
/// one. The flag says so.
pub fn working_address(report: &Report) -> Option<(String, String, bool)> {
    let works = || {
        report
            .routes
            .iter()
            .filter(|r| !r.verb.is_empty() && r.open && r.reach.is_none())
    };
    let browsable =
        |r: &&RouteAccess| r.verb.eq_ignore_ascii_case("GET") && !r.path.contains(['{', ':', '*']);
    let found = works().find(browsable);
    let can_open = found.is_some();
    let route = found.or_else(|| works().next())?;
    let path = format!("/{}", route.path.trim_start_matches('/'));
    Some((route.verb.clone(), path, can_open))
}

/// Why the started app ended, in our own words only: what it wrote may hold
/// settings, and is shown only on request (`details`).
pub fn why_it_ended(errors: &[String]) -> String {
    let all = errors.join("\n");
    if all.contains("Address already in use") {
        return "Another program took the port first. Press Run again.".into();
    }
    if all.contains("could not compile") {
        return "The new project did not build. Open the report.".into();
    }
    if all.trim().is_empty() {
        return "It ended without saying why.".into();
    }
    "It started and then stopped with an error.".into()
}

/// What the terminal warns of before the app is shared, but for the open
/// addresses, which [`warning`] says.
pub fn share_warning(report: &Report) -> Option<String> {
    let sharing = report.sharing.as_ref()?;
    let mut said = Vec::new();
    match sharing.left_in_src.len() {
        0 => {}
        1 => said.push("1 secret is written in the new code".to_owned()),
        n => said.push(format!("{n} secrets are written in the new code")),
    }
    match sharing.access.len() {
        0 => {}
        1 => said.push("1 function decides who gets in".to_owned()),
        n => said.push(format!("{n} functions decide who gets in")),
    }
    match sharing.unread.len() {
        0 => {}
        1 => said.push("1 source file was not fully checked".to_owned()),
        n => said.push(format!("{n} source files were not fully checked")),
    }
    (!said.is_empty()).then(|| format!("Before you share this app: {}.", said.join(", and ")))
}

/// The group of addresses that are not called open and are still to be read.
pub const STOPPING_UNCHECKED: &str = "No login check, and they stop on a part not converted";

/// The places behind both warnings: names and places, never a value.
pub fn share_places(report: &Report) -> Vec<(&'static str, Vec<String>)> {
    let mut groups = Vec::new();
    if let Some(sharing) = &report.sharing {
        let secrets = sharing.left_in_src.iter().map(|w| {
            let name = w.name.as_deref().unwrap_or("looks like a secret");
            format!("{} line {}: {name}", w.file, w.line)
        });
        groups.push(("Secrets written in the new code", secrets.collect()));
        let access = sharing.access.iter().map(|a| {
            let name = function_name(&a.symbol.0);
            format!("{name}, {} line {}: {}", a.file, a.line, a.why)
        });
        groups.push(("Functions that decide who gets in", access.collect()));
        groups.push(("Files not fully checked", sharing.unread.clone()));
    }
    if let Some(sharing) = &report.sharing {
        let handled = sharing.handled.iter().map(|w| {
            let name = w.name.as_deref().unwrap_or("a setting");
            format!("{} line {}: {name}", w.file, w.line)
        });
        groups.push(("Places that handle secrets", handled.collect()));
    }
    let open = report
        .routes
        .iter()
        .filter(|r| unchecked(r))
        .map(|r| format!("{} /{}", r.verb, r.path.trim_start_matches('/')));
    groups.push(("Web addresses with no login check", open.collect()));
    let stops = report::stopping_routes(report)
        .into_iter()
        .filter(|r| !r.verb.is_empty() && r.why != TOKEN_CHECKED)
        .map(|r| format!("{} /{}", r.verb, r.path.trim_start_matches('/')));
    groups.push((STOPPING_UNCHECKED, stops.collect()));
    groups.retain(|(_, places): &(_, Vec<String>)| !places.is_empty());
    groups
}

/// Why a folder is clearly not one app: the person is asked first.
pub fn wrong_folder(folder: &Path, home: Option<&Path>) -> Option<&'static str> {
    if folder.parent().is_none() {
        return Some("That is your whole computer, not one app.");
    }
    let home = home?;
    let home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    if folder == home {
        return Some("That is your whole home folder, not one app.");
    }
    home.starts_with(folder)
        .then_some("That folder holds your home folder, not one app.")
}

/// Where a run is, from its events.
#[derive(Debug, Default)]
pub struct Working {
    /// 0 read, 1 map, 2 write, 3 check.
    pub step: usize,
    pub item: String,
    pub done: Option<(u64, u64)>,
    /// Functions to write, once known.
    pub functions: Option<u64>,
    /// Functions that have Rust code so far.
    pub written: Option<u64>,
}

impl Working {
    pub fn take(&mut self, event: &Event) {
        let step = match event.stage.as_str() {
            "scan" | "parse" => 0,
            "graph" | "skeleton" => 1,
            "convert" => 2,
            "check" | "repair" | "report" => 3,
            _ => self.step,
        };
        // A repair round goes back to writing in the pipeline, not for a person.
        self.step = self.step.max(step);
        if let Some(item) = &event.item {
            self.item = conv_core::progress::printable(item, 200);
        }
        self.done = event.done.zip(event.total).filter(|(_, total)| *total > 0);
        let count = |name: &str| event.counts.get(name).copied();
        // Set once, when the declarations are known, so that it stays still.
        if let (None, Some(all), Some(declared)) =
            (self.functions, count("functions"), count("declarations"))
        {
            self.functions = Some(all.saturating_sub(declared));
        }
        if let Some(written) = count("has_code") {
            self.written = Some(written);
        }
    }

    pub fn sentence(&self) -> &'static str {
        match self.step {
            0 => "I am reading your app",
            1 => "I am drawing a map of your app",
            2 => "I am writing your Rust code",
            _ => "I am checking that it builds",
        }
    }
}

#[cfg(test)]
mod tests;
