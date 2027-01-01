//! What a person reads about a run: the live line of `convert` and the answer
//! of `status`, both made from progress events. Every text of an event goes
//! through [`printable`], as names come from source and a folder from anybody.

use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use conv_core::progress::{self, Event, Log, printable};
use conv_core::report::Counts;

/// The live line must not wrap, or it cannot be written over.
const WIDTH: usize = 79;

fn title(event: &Event) -> String {
    let functions = event.unit.as_deref() == Some("function");
    match event.stage.as_str() {
        "scan" => "Looking at the project",
        "parse" => "Reading the source files",
        "graph" => "Drawing the project graph",
        "skeleton" => "Setting up the new project",
        "convert" if functions => "Writing functions with the local model",
        "convert" => "Converting files by rules",
        "check" => "Building the new project to check it",
        "repair" => "Repairing what did not build",
        "report" => "Writing the report",
        other => return printable(other, 60),
    }
    .into()
}

/// Functions the run has to convert.
fn needed(event: &Event) -> Option<u64> {
    let all = event.counts.get("functions")?;
    let count = |name| event.counts.get(name).copied().unwrap_or(0);
    Some(all.saturating_sub(count("not_needed") + count("declarations")))
}

/// Stage, done of total and the item in hand.
fn step(event: &Event) -> String {
    let mut text = title(event);
    match (event.done, event.total) {
        (Some(done), Some(total)) => {
            let _ = write!(text, ": {done} of {total}");
        }
        (Some(done), None) => {
            let _ = write!(text, ": {done} done");
        }
        _ => {}
    }
    if let Some(item) = &event.item {
        let _ = write!(text, ", {}", printable(item, 60));
    }
    text
}

fn line(event: &Event) -> String {
    let mut text = String::new();
    // First, so that a long name is what gets cut.
    if let (Some(code), Some(all)) = (event.counts.get("has_code"), needed(event)) {
        let _ = write!(text, "[{code}/{all} with code] ");
    }
    text.push_str(&step(event));
    text
}

fn last_of_stage(event: &Event) -> bool {
    event.total.is_some() && event.done == event.total && event.item.is_some()
}

#[derive(Default)]
struct Shown {
    stage: (String, Option<String>),
    download_said: bool,
}

/// Writes a run to stderr: one line written over in a terminal, plain lines
/// elsewhere. A line that cannot be written is dropped.
#[derive(Default)]
pub struct Live(Mutex<Shown>);

impl Live {
    pub fn show(&self, event: &Event) {
        let mut shown = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = io::stderr().lock();
        let tty = out.is_terminal();
        let clear = if tty { "\r\u{1b}[2K" } else { "" };
        if event.state != progress::RUNNING {
            let _ = write!(out, "{clear}");
            return;
        }
        if event.stage == "check" && !shown.download_said {
            shown.download_said = true;
            let _ = writeln!(
                out,
                "{clear}The first build of an output project downloads public crates from \
                 crates.io. It can take a few minutes."
            );
        }
        let stage = (event.stage.clone(), event.unit.clone());
        // A call to the model takes long enough to be worth a line of its own.
        let model_call = event.items.iter().any(|i| i.status == "working");
        if tty {
            let text: String = line(event).chars().take(WIDTH).collect();
            let _ = write!(out, "{clear}{text}");
            let _ = out.flush();
        } else if shown.stage != stage || model_call || last_of_stage(event) {
            let _ = writeln!(out, "{}", line(event));
        }
        shown.stage = stage;
    }
}

fn ago(at: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let seconds = now.saturating_sub(at) / 1000;
    match seconds {
        0..120 => format!("{seconds} s ago"),
        _ => format!("{} min ago", seconds / 60),
    }
}

/// The five rungs, never one percentage.
fn ladder(event: &Event, text: &mut String) {
    let count = |name: &str| event.counts.get(name).copied();
    let of_functions = |name: &str| match (count(name), needed(event)) {
        (Some(n), Some(all)) => format!("{n} of {all} functions"),
        _ => "not measured".into(),
    };
    let _ = writeln!(text, "Has code: {}", of_functions("has_code"));
    let project = match count("project_builds") {
        Some(0) => " (the project does not build)",
        Some(_) => " (the project builds)",
        None => "",
    };
    let _ = writeln!(text, "Builds: {}{project}", of_functions("builds"));
    let starts = match count("starts") {
        Some(0) => "no",
        Some(_) => "yes",
        None => "not measured",
    };
    let _ = writeln!(text, "Starts: {starts}");
    for (title, name) in [
        ("Route served by Rust", "route_served"),
        ("Proven same", "proven_same"),
    ] {
        let value = match (count(name), count("routes")) {
            (Some(n), Some(all)) => format!("{n} of {all} routes"),
            _ => "not measured".into(),
        };
        let _ = writeln!(text, "{title}: {value}");
    }
    for (title, name) in [
        ("Stubbed", "stubbed"),
        ("Forwarded to the old app", "forwarded"),
        ("Wrapped", "wrapped"),
        ("Not needed (reclassified, not converted)", "not_needed"),
        (
            "Declarations without a body (not converted)",
            "declarations",
        ),
    ] {
        if let Some(n) = count(name) {
            let _ = writeln!(text, "{title}: {n}");
        }
    }
    if let Some(counts) = Counts::of_event(&event.counts) {
        let _ = writeln!(text, "{}", counts.sentence());
    }
}

/// The answer of `status`; `None` if the log holds no event.
pub fn status(log: &Log) -> Option<String> {
    let last = log.events.last()?;
    let mut text = String::new();
    match (last.state.as_str(), log.alive) {
        (progress::FINISHED, _) => text.push_str("Finished.\n"),
        (progress::CANCELLED, _) => text.push_str("Stopped: the run was cancelled.\n"),
        (progress::FAILED, _) => text.push_str("Stopped: the run failed.\n"),
        (progress::RUNNING, Some(true)) => {
            let _ = writeln!(text, "Running (last update {}).", ago(last.at));
            let _ = writeln!(text, "{}", step(last));
        }
        (progress::RUNNING, Some(false)) => {
            let _ = writeln!(
                text,
                "Stopped before it finished: the program ended without saying why (last update {}).",
                ago(last.at)
            );
            let _ = writeln!(text, "Last step: {}", step(last));
        }
        _ => {
            let _ = writeln!(
                text,
                "Not finished, and it cannot be told whether it still runs (last update {}).",
                ago(last.at)
            );
            let _ = writeln!(text, "Last step: {}", step(last));
        }
    }
    ladder(last, &mut text);
    Some(text)
}
