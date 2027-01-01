//! Live progress of a run: one typed event per step, given to a listener and
//! appended to `<out>/.converter/progress.jsonl` (docs/API.md).
//!
//! Stage, unit and state are open words and the counts an open map, so a new
//! one breaks no reader. An event holds names of files and functions and
//! numbers: never source text, a prompt or a setting value.
//!
//! The run holds a lock on the file while it lives, which the system frees
//! when the process dies in any way. So a reader can tell a running run from
//! a dead one. A progress file that cannot be written stops the file only,
//! never the run.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fsio::{TOOL_DIR, not_special};

pub const FILE: &str = "progress.jsonl";
const SCHEMA: u32 = 1;

pub const RUNNING: &str = "running";
pub const FINISHED: &str = "finished";
pub const CANCELLED: &str = "cancelled";
pub const FAILED: &str = "failed";

/// Longest name kept in `item`.
const ITEM: usize = 200;
/// Most that is read of a progress file; the newest part counts.
const READ_LIMIT: u64 = 64 * 1024 * 1024;

/// One line of `progress.jsonl`. Fields a reader does not know are ignored,
/// and every field but `schema` and `stage` may be missing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    pub schema: u32,
    /// The same on every line of one run.
    pub run: String,
    /// Milliseconds since 1970.
    pub at: u64,
    /// `running`, `finished`, `cancelled` or `failed`.
    pub state: String,
    pub stage: String,
    pub language: String,
    /// `file`, `function`, `route` or `package`: what `done` and `total` count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The file or function in hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// A count that was not measured is absent.
    pub counts: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// Status of single items, by symbol id: the last one said wins.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemStatus {
    pub id: String,
    /// A `Status` of the report, or `waiting` or `working` during the run.
    pub status: String,
}

/// A line of the file; `None` if it is no event (torn, or not ours).
pub fn parse(line: &str) -> Option<Event> {
    serde_json::from_str::<Event>(line)
        .ok()
        .filter(|e| e.schema > 0 && !e.stage.is_empty())
}

/// `text` for a terminal: no control or escape characters, nothing that hides
/// or reorders text, at most `max` characters.
pub fn printable(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| match c {
            c if c.is_control() => ' ',
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c => c,
        })
        .take(max)
        .collect()
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

struct Inner {
    run: String,
    language: String,
    stage: String,
    counts: BTreeMap<String, u64>,
    sink: Sink,
    ended: bool,
}

enum Sink {
    /// Lines from before the output folder was open.
    Waiting(String),
    /// `broken` after a failed write: nothing more is added, but the file is
    /// kept open and so stays locked until the run ends.
    Open { file: File, broken: bool },
    /// No file for this run.
    Off,
}

/// The progress of one run, as the pipeline writes it.
pub(crate) struct Recorder<'a> {
    listener: &'a (dyn Fn(&Event) + Sync),
    inner: Mutex<Inner>,
}

impl<'a> Recorder<'a> {
    pub(crate) fn new(listener: &'a (dyn Fn(&Event) + Sync)) -> Self {
        Self {
            listener,
            inner: Mutex::new(Inner {
                run: format!("{:x}-{:x}", now(), std::process::id()),
                language: String::new(),
                stage: String::new(),
                counts: BTreeMap::new(),
                sink: Sink::Waiting(String::new()),
                ended: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the file in an open output folder. A file that is not ours, or
    /// that another run holds, is left alone and nothing is written.
    pub(crate) fn attach(&self, root: &Path) {
        let mut inner = self.lock();
        if let Sink::Waiting(lines) = &inner.sink {
            inner.sink = match create(&root.join(TOOL_DIR), &inner.run, lines) {
                Ok(file) => Sink::Open {
                    file,
                    broken: false,
                },
                Err(_) => Sink::Off,
            };
        }
    }

    pub(crate) fn language(&self, language: &str) {
        self.lock().language = language.into();
    }

    pub(crate) fn count(&self, name: &str, value: usize) {
        self.lock().counts.insert(name.into(), value as u64);
    }

    /// One event of `stage`; `fill` sets what it is about.
    pub(crate) fn emit(&self, stage: &str, fill: impl FnOnce(&mut Event)) {
        let mut inner = self.lock();
        inner.stage = stage.into();
        self.send(&mut inner, RUNNING, fill);
    }

    /// The last event: how the run ended, and the measured counts.
    pub(crate) fn end(&self, state: &str, counts: BTreeMap<String, u64>) {
        let mut inner = self.lock();
        inner.counts = counts;
        inner.ended = true;
        self.send(&mut inner, state, |_| {});
    }

    fn send(&self, inner: &mut Inner, state: &str, fill: impl FnOnce(&mut Event)) {
        let mut event = Event {
            schema: SCHEMA,
            run: inner.run.clone(),
            at: (now() / 1_000_000) as u64,
            state: state.into(),
            stage: inner.stage.clone(),
            language: inner.language.clone(),
            counts: inner.counts.clone(),
            ..Event::default()
        };
        fill(&mut event);
        event.item = event.item.map(|item| printable(&item, ITEM));
        if let Ok(mut line) = serde_json::to_string(&event) {
            line.push('\n');
            match &mut inner.sink {
                Sink::Waiting(lines) => lines.push_str(&line),
                Sink::Open { file, broken } => {
                    *broken = *broken || file.write_all(line.as_bytes()).is_err();
                }
                Sink::Off => {}
            }
        }
        (self.listener)(&event);
    }
}

/// A run that stopped with an error says so. The lock is given up, not left to
/// the closing of the file: a child process that is just starting has a copy of
/// the handle, and would keep the run looking alive.
impl Drop for Recorder<'_> {
    fn drop(&mut self) {
        let mut inner = self.lock();
        if !inner.ended {
            inner.ended = true;
            self.send(&mut inner, FAILED, |_| {});
        }
        if let Sink::Open { file, .. } = &inner.sink {
            let _ = file.unlock();
        }
    }
}

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_owned())
}

/// Whether a file may be replaced: a plain file of our own that no run holds.
fn replaceable(path: &Path) -> io::Result<()> {
    let found = match path.symlink_metadata() {
        Ok(found) => found,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !found.is_file() {
        return Err(refused("not a plain file"));
    }
    let file = File::open(path)?;
    if matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)) {
        return Err(refused("another run is writing it"));
    }
    let mut first = String::new();
    BufReader::new(file.take(64 * 1024)).read_line(&mut first)?;
    if !first.is_empty() && parse(&first).is_none() {
        return Err(refused("not written by this tool"));
    }
    Ok(())
}

/// A new file, locked before it takes its name, so that no reader sees it
/// without its lock. A link at the name is never written through.
fn create(dir: &Path, run: &str, lines: &str) -> io::Result<File> {
    if !dir.symlink_metadata()?.is_dir() {
        return Err(refused("the tool folder is not a plain folder"));
    }
    let path = dir.join(FILE);
    replaceable(&path)?;
    let temp = dir.join(format!(".progress-{run}.tmp"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let done = file.write_all(lines.as_bytes()).and_then(|()| {
        // A disk without locks still gets the file.
        let _ = file.try_lock();
        fs::rename(&temp, &path)
    });
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done.map(|()| file)
}

/// The progress of the last run of an output folder.
#[derive(Debug)]
pub struct Log {
    pub events: Vec<Event>,
    /// Whether a process still holds the file; `None` if that cannot be told.
    pub alive: Option<bool>,
}

/// `Ok(None)` if no run was recorded. The folder may be anybody's: links and
/// anything but a plain file are refused.
pub fn read(out: &Path) -> io::Result<Option<Log>> {
    let dir = out.join(TOOL_DIR);
    let path = dir.join(FILE);
    let found = match path.symlink_metadata() {
        Ok(found) => found,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !found.is_file() || !dir.symlink_metadata()?.is_dir() {
        return Err(refused("progress.jsonl is not a plain file"));
    }
    not_special(&path)?;
    let mut file = File::open(&path)?;
    // Asked before reading: a run that is gone by now has written everything.
    let alive = match file.try_lock_shared() {
        Ok(()) => {
            file.unlock()?;
            Some(false)
        }
        Err(TryLockError::WouldBlock) => Some(true),
        Err(TryLockError::Error(_)) => None,
    };
    file.seek(SeekFrom::Start(found.len().saturating_sub(READ_LIMIT)))?;
    let mut bytes = Vec::new();
    file.take(READ_LIMIT).read_to_end(&mut bytes)?;
    let events = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(parse)
        .collect();
    Ok(Some(Log { events, alive }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_stage_an_extra_field_and_a_torn_line_break_no_reader() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(TOOL_DIR)).unwrap();
        let text = "{\"schema\":1,\"stage\":\"translate-templates\",\"unit\":\"screen\",\
                    \"counts\":{\"screens\":4},\"new_field\":{\"a\":[1]},\
                    \"items\":[{\"id\":\"x\",\"status\":\"new\",\"why\":1}]}\n{\"schema\":1,\"sta";
        fs::write(tmp.path().join(TOOL_DIR).join(FILE), text).unwrap();

        let log = read(tmp.path()).unwrap().unwrap();

        assert_eq!(log.alive, Some(false));
        assert_eq!(log.events.len(), 1);
        assert_eq!(log.events[0].stage, "translate-templates");
        assert_eq!(log.events[0].counts["screens"], 4);
        assert_eq!(log.events[0].items[0].status, "new");
    }

    #[test]
    fn a_run_holds_its_file_and_a_second_run_leaves_it_alone() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(TOOL_DIR)).unwrap();
        let first = Recorder::new(&|_| {});
        first.emit("scan", |_| {});
        first.attach(tmp.path());
        let second = Recorder::new(&|_| {});
        second.emit("parse", |_| {});
        second.attach(tmp.path());
        second.end(FINISHED, BTreeMap::new());

        let log = read(tmp.path()).unwrap().unwrap();
        assert_eq!(log.alive, Some(true));
        assert_eq!(log.events.len(), 1);
        drop(first);
        let log = read(tmp.path()).unwrap().unwrap();
        assert_eq!(log.alive, Some(false));
        assert_eq!(log.events.last().unwrap().state, FAILED);
    }

    #[test]
    fn a_run_that_is_over_holds_nothing_while_a_child_still_has_its_file() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(TOOL_DIR)).unwrap();
        let first = Recorder::new(&|_| {});
        first.emit("scan", |_| {});
        first.attach(tmp.path());
        // What a child process has from its start until its program runs: a
        // second handle on the same open file, and so on the same lock.
        let copy = match &first.lock().sink {
            Sink::Open { file, .. } => file.try_clone().unwrap(),
            _ => panic!("no file"),
        };
        drop(first);

        let log = read(tmp.path()).unwrap().unwrap();
        assert_eq!(log.alive, Some(false), "a run that is over is not running");
        let next = Recorder::new(&|_| {});
        next.emit("parse", |_| {});
        next.attach(tmp.path());
        next.end(FINISHED, BTreeMap::new());
        let log = read(tmp.path()).unwrap().unwrap();
        assert_eq!(log.events[0].stage, "parse", "the next run writes its own");
        drop(copy);
    }

    #[test]
    fn names_from_source_cannot_steer_a_terminal() {
        let odd = "a\u{1b}[2Jb\r\nc\u{202e}d\u{9b}e";
        let clean = printable(odd, 100);
        assert_eq!(clean, "a [2Jb  c d e");
        assert_eq!(printable("abcdef", 3), "abc");
    }
}
