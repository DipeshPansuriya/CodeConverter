//! Safe writer: implements `convert::OutputStore`.
//!
//! `<out>/.converter/written.log` records the hash of every text the tool wrote
//! (one line before the file is replaced, one after). It marks the folder as an
//! earlier run, and a file whose hash it does not know was edited by the user.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::convert::{OutputStore, StoreError};
use crate::model::{OutputState, sha256_hex};

/// Folder of the tool's own files, inside the output folder.
pub const TOOL_DIR: &str = ".converter";
const LOG: &str = "written.log";
/// Folders of the tool that hold source text: kept out of git and readable by
/// the user only.
const PRIVATE: [&str; 2] = ["prompts", "cache"];

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("the output folder {} and the source folder {} must not contain each other", out.display(), source_dir.display())]
    Overlaps { out: PathBuf, source_dir: PathBuf },
    #[error("{} is not empty and not an earlier run of this tool", .0.display())]
    NotOurs(PathBuf),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

#[derive(Serialize, Deserialize)]
struct Line {
    path: String,
    hash: String,
    done: bool,
}

#[derive(Default)]
struct Written {
    done: Option<String>,
    /// Announced but not confirmed: the run stopped in between.
    pending: Option<String>,
}

struct Journal {
    file: File,
    entries: BTreeMap<String, Written>,
    /// Paths written through this handle, by their lower case spelling.
    spelled: BTreeMap<String, String>,
}

impl Journal {
    fn apply(&mut self, line: Line) {
        let entry = self.entries.entry(line.path).or_default();
        if line.done {
            entry.done = Some(line.hash);
            entry.pending = None;
        } else {
            entry.pending = Some(line.hash);
        }
    }

    fn record(&mut self, path: &str, hash: &str, done: bool) -> io::Result<()> {
        let line = Line {
            path: path.to_owned(),
            hash: hash.to_owned(),
            done,
        };
        let mut text = serde_json::to_string(&line)?;
        text.push('\n');
        self.file.write_all(text.as_bytes())?;
        self.apply(line);
        Ok(())
    }
}

/// The output folder of one run.
pub struct OutputFolder {
    root: PathBuf,
    journal: Mutex<Journal>,
}

impl OutputFolder {
    /// Opens or creates `out` for the project in `source`. Nothing is created
    /// when the folder is refused.
    pub fn open(source: &Path, out: &Path) -> Result<Self, OpenError> {
        let io_at = |path: &Path| {
            let path = path.to_path_buf();
            move |source| OpenError::Io { path, source }
        };
        let source = source.canonicalize().map_err(io_at(source))?;
        let root = resolve(out).map_err(io_at(out))?;
        if inside(&root, &source) || inside(&source, &root) {
            return Err(OpenError::Overlaps {
                out: root,
                source_dir: source,
            });
        }

        let tool_dir = root.join(TOOL_DIR);
        let log = tool_dir.join(LOG);
        if is_symlink(&tool_dir) || is_symlink(&log) {
            return Err(OpenError::NotOurs(root));
        }
        if root.exists() && !log.is_file() && !is_empty(&root).map_err(io_at(&root))? {
            return Err(OpenError::NotOurs(root));
        }

        // Before the first byte is written or believed.
        for path in [root.join(".gitignore"), tool_dir.clone()] {
            all_own(&path).map_err(io_at(&path))?;
        }
        fs::create_dir_all(&tool_dir).map_err(io_at(&tool_dir))?;
        let journal = load_journal(&log).map_err(io_at(&log))?;
        Ok(Self {
            root,
            journal: Mutex::new(journal),
        })
    }

    /// For a run that writes source text: the folders of prompts and replies,
    /// also those of an earlier run, are made the user's own and kept out of
    /// git.
    pub fn keep_source_text_private(&self) -> Result<(), OpenError> {
        let io_at = |path: PathBuf| move |source| OpenError::Io { path, source };
        for name in PRIVATE {
            let folder = self.root.join(TOOL_DIR).join(name);
            keep_private(&folder).map_err(io_at(folder.clone()))?;
        }
        let ignore = self.root.join(".gitignore");
        ignore_private(&ignore).map_err(io_at(ignore.clone()))
    }

    /// Canonical path of the folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The files the tool wrote, for `State::outputs`; `commit` is left `None`.
    pub fn outputs(&self) -> Vec<OutputState> {
        let journal = self.journal.lock().unwrap_or_else(PoisonError::into_inner);
        journal
            .entries
            .iter()
            .filter(|(path, _)| !is_tool_path(path))
            .filter_map(|(path, written)| {
                written.done.as_ref().map(|hash| OutputState {
                    path: path.clone(),
                    hash: hash.clone(),
                    commit: None,
                })
            })
            .collect()
    }

    /// The full path, if `path` stays inside the folder. Any symbolic link on
    /// the way is refused.
    fn locate(&self, path: &str) -> Result<PathBuf, StoreError> {
        let outside = || StoreError::Outside(path.to_owned());
        let mut full = self.root.clone();
        for part in parts(path).ok_or_else(outside)? {
            full.push(part);
            if is_symlink(&full) {
                return Err(outside());
            }
        }
        not_special(&full).map_err(|source| StoreError::Io {
            path: path.to_owned(),
            source,
        })?;
        Ok(full)
    }
}

impl OutputStore for OutputFolder {
    fn read(&self, path: &str) -> Result<Option<String>, StoreError> {
        match fs::read_to_string(self.locate(path)?) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(StoreError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    fn write(&self, path: &str, content: &str) -> Result<(), StoreError> {
        let full = self.locate(path)?;
        // The journal and the state file have their own writers.
        let mut names = path.split('/');
        if names
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(TOOL_DIR))
            && names
                .next()
                .is_none_or(|n| n.eq_ignore_ascii_case(LOG) || n.eq_ignore_ascii_case("state.json"))
        {
            return Err(StoreError::Outside(path.to_owned()));
        }
        let failed = |source| StoreError::Io {
            path: path.to_owned(),
            source,
        };
        let new = sha256_hex(content.as_bytes());
        let mut journal = self.journal.lock().unwrap_or_else(PoisonError::into_inner);

        // One file on a case insensitive disk: the second would replace the
        // first, or look like an edit of the user.
        let spelled = journal
            .spelled
            .entry(path.to_lowercase())
            .or_insert_with(|| path.to_owned());
        if spelled != path {
            let message = format!("differs only in case from {spelled}, written before");
            return Err(failed(io::Error::new(
                io::ErrorKind::AlreadyExists,
                message,
            )));
        }

        let disk = match fs::read(&full) {
            Ok(bytes) => Some(sha256_hex(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(failed(e)),
        };
        if let Some(disk) = disk {
            let known = journal.entries.get(path);
            let done = known.is_some_and(|w| w.done.as_ref() == Some(&disk));
            let pending = known.is_some_and(|w| w.pending.as_ref() == Some(&disk));
            if !done && !pending && disk != new {
                return Err(StoreError::UserEdited(path.to_owned()));
            }
            if !done {
                journal.record(path, &disk, true).map_err(failed)?;
            }
            if disk == new {
                return Ok(());
            }
        }

        journal.record(path, &new, false).map_err(failed)?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        atomic_write(&full, content.as_bytes()).map_err(failed)?;
        journal.record(path, &new, true).map_err(failed)
    }
}

/// The names of a relative `/` path that cannot leave its folder or reach into
/// a git folder.
pub(crate) fn parts(path: &str) -> Option<Vec<&str>> {
    path.split('/')
        .map(|part| {
            let bad = matches!(part, "" | "." | "..")
                || part.eq_ignore_ascii_case(".git")
                || part.contains(['\\', '\0']);
            (!bad).then_some(part)
        })
        .collect()
}

/// Writes a new file beside `path` and renames it over `path`.
pub(crate) fn atomic_write(path: &Path, content: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_file_name(format!(
        ".write-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// The one question asked of a path of the output folder before the tool reads,
/// appends to or believes it. A pipe, device or socket is refused, so that
/// nothing ever waits on one, and so is a file with more than one hard link: it
/// is also a file somewhere else. A missing path, a folder or a link to a file
/// or folder is left to the caller.
// ponytail: asked before the open; a swap in between needs a process that
// already runs as the user, and `O_NONBLOCK` would need `libc`.
pub fn not_special(path: &Path) -> io::Result<()> {
    let refused = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} {why}", path.display()),
        ))
    };
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() && linked_twice(&meta) => refused(
            "has more than one hard link, so it is also a file somewhere else and is not used. \
             Delete it, or name a new output folder, and run again",
        ),
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(()),
        Ok(_) => refused("is not a regular file"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn linked_twice(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::nlink(meta) > 1
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// [`not_special`] for every file at and below a path that has a second hard
/// link; links are not followed. A pipe is left to the one who opens it.
fn all_own(path: &Path) -> io::Result<()> {
    let meta = match path.symlink_metadata() {
        Ok(meta) if !meta.is_symlink() => meta,
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => return Ok(()),
    };
    if meta.is_file() && linked_twice(&meta) {
        not_special(path)?;
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            all_own(&entry?.path())?;
        }
    }
    Ok(())
}

/// The text of a regular file of the output folder.
pub fn read_text(path: &Path) -> io::Result<String> {
    not_special(path)?;
    fs::read_to_string(path)
}

/// The folder of an earlier run can be open to others: it and its files are
/// made the user's own. Links, and files that are also somewhere else, are not
/// touched.
fn keep_private(folder: &Path) -> io::Result<()> {
    if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let meta = path.symlink_metadata()?;
            if meta.is_file() && meta.nlink() == 1 {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            }
        }
    }
    Ok(())
}

/// Adds the private folders to the output's `.gitignore`; the lines that are
/// there stay. A linked one is refused rather than written through.
fn ignore_private(path: &Path) -> io::Result<()> {
    if is_symlink(path) {
        return Err(io::Error::other("is a symbolic link"));
    }
    let mut text = match read_text(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let missing: Vec<String> = PRIVATE
        .iter()
        .map(|name| format!("{TOOL_DIR}/{name}/"))
        .filter(|line| !text.lines().any(|l| l.trim() == line))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in missing {
        text.push_str(&line);
        text.push('\n');
    }
    atomic_write(path, text.as_bytes())
}

fn load_journal(log: &Path) -> io::Result<Journal> {
    not_special(log)?;
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(log)?;
    let bytes = fs::read(log)?;
    // A torn last line must not swallow the next one.
    if bytes.last().is_some_and(|&b| b != b'\n') {
        file.write_all(b"\n")?;
    }
    let mut journal = Journal {
        file,
        entries: BTreeMap::new(),
        spelled: BTreeMap::new(),
    };
    // A line that does not parse is ignored: at worst a file counts as edited.
    for line in String::from_utf8_lossy(&bytes).lines() {
        if let Ok(line) = serde_json::from_str(line) {
            journal.apply(line);
        }
    }
    Ok(journal)
}

/// Absolute path with links and `..` resolved; the end of it need not exist.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut real = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            Component::ParentDir => {
                real.pop();
            }
            Component::CurDir => {}
            other => {
                real.push(other);
                if real.symlink_metadata().is_ok() {
                    real = real.canonicalize()?;
                }
            }
        }
    }
    Ok(real)
}

/// Whether `child` is `parent` or lies in it.
fn inside(child: &Path, parent: &Path) -> bool {
    child.ancestors().any(|a| same_folder(a, parent))
}

/// Also true for two spellings of one folder on a case insensitive disk.
fn same_folder(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (a.metadata(), b.metadata()) {
            return (a.dev(), a.ino()) == (b.dev(), b.ino());
        }
    }
    a == b
}

fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_symlink())
}

/// Nothing but Finder's file and an empty tool folder.
fn is_empty(dir: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let harmless = name == ".DS_Store"
            || (name == TOOL_DIR && fs::read_dir(entry.path())?.next().is_none());
        if !harmless {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_tool_path(path: &str) -> bool {
    path.split('/')
        .next()
        .is_some_and(|n| n.eq_ignore_ascii_case(TOOL_DIR))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::model::sha256_hex;
    use crate::scan::scan;

    struct Dirs {
        _tmp: tempfile::TempDir,
        base: PathBuf,
        src: PathBuf,
        out: PathBuf,
    }

    fn dirs() -> Dirs {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let src = base.join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("A.cs"), "class A {}").unwrap();
        let out = base.join("out");
        Dirs {
            _tmp: tmp,
            base,
            src,
            out,
        }
    }

    fn tree(root: &Path) -> BTreeMap<PathBuf, String> {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                all.extend(tree(&path));
            } else {
                all.insert(path.clone(), sha256_hex(&fs::read(path).unwrap()));
            }
        }
        all
    }

    #[test]
    fn writes_nested_files_and_leaves_the_source_unchanged() {
        let d = dirs();
        let before = tree(&d.src);
        scan(&d.src).unwrap();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();

        store.write("src/a.rs", "one").unwrap();
        store.write("src/a.rs", "two").unwrap();

        assert_eq!(store.read("src/a.rs").unwrap().as_deref(), Some("two"));
        assert_eq!(store.read("src/none.rs").unwrap(), None);
        assert_eq!(fs::read_dir(d.out.join("src")).unwrap().count(), 1);
        assert_eq!(tree(&d.src), before);
        let outputs = store.outputs();
        assert_eq!(outputs.len(), 1);
        assert_eq!(outputs[0].path, "src/a.rs");
        assert_eq!(outputs[0].hash, sha256_hex(b"two"));
    }

    #[test]
    fn a_path_that_differs_only_in_case_is_refused_not_called_edited() {
        let d = dirs();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        store.write("src/User.rs", "one").unwrap();

        let error = store.write("src/user.rs", "two").unwrap_err();

        assert!(matches!(error, StoreError::Io { .. }), "{error:?}");
        assert!(format!("{error}").contains("src/User.rs"), "{error}");
        assert_eq!(store.read("src/User.rs").unwrap().as_deref(), Some("one"));
        store.write("src/User.rs", "three").unwrap();
    }

    #[test]
    fn paths_outside_the_folder_are_refused() {
        let d = dirs();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        let absolute = d.base.join("evil.rs").display().to_string();

        for path in [
            "../evil.rs",
            "a/../../evil.rs",
            "a/../b.rs",
            "./a.rs",
            "",
            &absolute,
            ".git/hooks/pre-commit",
            "sub/.GIT/config",
            ".converter/written.log",
            ".converter/state.json",
        ] {
            assert!(
                matches!(store.write(path, "x"), Err(StoreError::Outside(_))),
                "{path} was accepted"
            );
        }
        assert!(matches!(
            store.read("../src/A.cs"),
            Err(StoreError::Outside(_))
        ));
        assert!(!d.base.join("evil.rs").exists());
        store.write(".converter/report.json", "{}").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_that_lead_out_are_refused() {
        use std::os::unix::fs::symlink;
        let d = dirs();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        symlink(&d.src, d.out.join("dir")).unwrap();
        symlink(d.src.join("A.cs"), d.out.join("file.rs")).unwrap();
        symlink(d.base.join("dangling"), d.out.join("gone.rs")).unwrap();

        for path in ["dir/A.cs", "dir/new.rs", "file.rs", "gone.rs"] {
            assert!(
                matches!(store.write(path, "x"), Err(StoreError::Outside(_))),
                "{path} was accepted"
            );
        }
        assert_eq!(
            fs::read_to_string(d.src.join("A.cs")).unwrap(),
            "class A {}"
        );
        assert!(!d.base.join("dangling").exists());
    }

    #[test]
    fn output_and_source_must_not_contain_each_other() {
        let d = dirs();
        for out in [
            d.src.clone(),
            d.src.join("out"),
            d.src.join("new/deeper"),
            d.base.clone(),
            d.base.join("new/../src/out"),
        ] {
            assert!(
                OutputFolder::open(&d.src, &out).is_err(),
                "{} was accepted",
                out.display()
            );
        }
        assert!(!d.src.join("out").exists());
        assert!(!d.src.join("new").exists());
    }

    #[test]
    fn a_folder_that_is_not_an_earlier_run_is_refused() {
        let d = dirs();
        fs::create_dir(&d.out).unwrap();
        fs::write(d.out.join("mine.txt"), "x").unwrap();

        assert!(matches!(
            OutputFolder::open(&d.src, &d.out),
            Err(OpenError::NotOurs(_))
        ));
        assert_eq!(tree(&d.out).len(), 1);
    }

    #[test]
    fn a_file_the_user_edited_is_never_overwritten() {
        let d = dirs();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        store.write("a.rs", "tool").unwrap();
        fs::write(d.out.join("a.rs"), "mine").unwrap();
        fs::write(d.out.join("own.rs"), "also mine").unwrap();

        // In the same run and in the next one.
        for store in [store, OutputFolder::open(&d.src, &d.out).unwrap()] {
            for path in ["a.rs", "own.rs"] {
                assert!(matches!(
                    store.write(path, "new"),
                    Err(StoreError::UserEdited(_))
                ));
            }
        }
        assert_eq!(fs::read_to_string(d.out.join("a.rs")).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(d.out.join("own.rs")).unwrap(),
            "also mine"
        );
    }

    #[test]
    fn a_later_run_overwrites_its_own_files_after_a_crash_too() {
        let d = dirs();
        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        store.write("a.rs", "one").unwrap();
        store.write("b.rs", "one").unwrap();
        drop(store);
        // Crash after the intent line: a.rs still old, b.rs already new, and
        // the last line torn.
        let log = d.out.join(".converter/written.log");
        let mut text = fs::read_to_string(&log).unwrap();
        for name in ["a.rs", "b.rs"] {
            let hash = sha256_hex(b"two");
            text.push_str(&format!(
                "{{\"path\":\"{name}\",\"hash\":\"{hash}\",\"done\":false}}\n"
            ));
        }
        text.push_str("{\"path\":\"a.r");
        fs::write(&log, text).unwrap();
        fs::write(d.out.join("b.rs"), "two").unwrap();

        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        store.write("a.rs", "three").unwrap();
        store.write("b.rs", "three").unwrap();
        drop(store);

        let store = OutputFolder::open(&d.src, &d.out).unwrap();
        store.write("a.rs", "four").unwrap();
    }

    #[cfg(unix)]
    fn fifo(path: &Path) {
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
    }

    /// Fails instead of hanging if something waits on a pipe.
    #[cfg(unix)]
    fn ends<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(job()));
        result
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("it waited on a pipe")
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_or_a_socket_in_the_output_folder_is_refused_not_waited_on() {
        let d = dirs();
        OutputFolder::open(&d.src, &d.out).unwrap();
        fs::create_dir_all(d.out.join("analysis")).unwrap();
        fifo(&d.out.join("analysis/graph.html"));
        fifo(&d.out.join(".converter/name-map.json"));
        fifo(&d.out.join(".converter/state.json"));
        let _socket = std::os::unix::net::UnixListener::bind(d.out.join("s.rs")).unwrap();
        let (src, out) = (d.src.clone(), d.out.clone());
        ends(move || {
            let store = OutputFolder::open(&src, &out).unwrap();
            for path in ["analysis/graph.html", ".converter/name-map.json", "s.rs"] {
                assert!(store.write(path, "x").is_err(), "{path}");
                assert!(store.read(path).is_err(), "{path}");
            }
            assert!(crate::state::load(&out).is_err());
        });
        for name in [".gitignore", ".converter/written.log"] {
            let path = d.out.join(name);
            let _ = fs::remove_file(&path);
            fifo(&path);
            let (src, out) = (d.src.clone(), d.out.clone());
            let refused = ends(move || {
                OutputFolder::open(&src, &out)
                    .and_then(|folder| folder.keep_source_text_private())
                    .is_err()
            });
            assert!(refused, "{name}");
            fs::remove_file(&path).unwrap();
            fs::write(&path, "").unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn source_text_is_ignored_by_git_and_private_also_after_an_earlier_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = dirs();
        let protect = || {
            let folder = OutputFolder::open(&d.src, &d.out).unwrap();
            folder.keep_source_text_private().unwrap();
        };
        protect();
        let ignore = d.out.join(".gitignore");
        assert_eq!(
            fs::read_to_string(&ignore).unwrap(),
            ".converter/prompts/\n.converter/cache/\n"
        );
        fs::write(&ignore, "mine.txt\n.converter/cache/").unwrap();
        let prompts = d.out.join(".converter/prompts");
        fs::create_dir(&prompts).unwrap();
        fs::write(prompts.join("old.json"), "x").unwrap();
        fs::set_permissions(&prompts, fs::Permissions::from_mode(0o755)).unwrap();

        protect();

        assert_eq!(
            fs::read_to_string(&ignore).unwrap(),
            "mine.txt\n.converter/cache/\n.converter/prompts/\n"
        );
        let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&prompts), 0o700);
        assert_eq!(mode(&prompts.join("old.json")), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_a_second_hard_link_is_refused_and_left_as_it_is() {
        for name in [
            ".converter/written.log",
            ".converter/state.json",
            ".converter/progress.jsonl",
            ".converter/report.json",
            ".converter/cache/a.json",
            ".gitignore",
            "src/a.rs",
        ] {
            let d = dirs();
            OutputFolder::open(&d.src, &d.out)
                .unwrap()
                .write("src/a.rs", "one")
                .unwrap();
            let outside = d.base.join("outside");
            fs::write(&outside, "mine\n").unwrap();
            let linked = d.out.join(name);
            fs::create_dir_all(linked.parent().unwrap()).unwrap();
            let _ = fs::remove_file(&linked);
            fs::hard_link(&outside, &linked).unwrap();

            let said = match OutputFolder::open(&d.src, &d.out) {
                Err(e) => e.to_string(),
                Ok(store) => match store.write("src/a.rs", "two") {
                    Err(e) => e.to_string(),
                    Ok(()) => panic!("{name} was accepted"),
                },
            };
            assert!(said.contains("hard link"), "{name}: {said}");
            assert_eq!(fs::read_to_string(&outside).unwrap(), "mine\n", "{name}");
        }
    }
}
