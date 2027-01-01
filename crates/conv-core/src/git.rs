//! Git commits in the output folder, with the `git` command.
//!
//! The output folder may come from someone else, and a repository's own files
//! (config, hooks, attributes) can name programs for git to run. So git never
//! reads `<out>/.git` as its repository. It runs inside a fresh private one,
//! made for the commit, which is only given the object folder of the output;
//! files are stored byte for byte (`--no-filters`), and the branch and the
//! index of `<out>/.git` are replaced by this code. No setting of the output,
//! of the user or of the system is loaded, so none needs to be listed here.
//! The user commits in `<out>` as usual, with their own settings.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::fsio::{not_special, parts};

/// Author and committer of every commit.
pub const IDENTITY: &str = "CodeConverter <converter@localhost>";

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("cannot run git: {0}")]
    Run(#[from] io::Error),
    #[error("git {command} failed: {stderr}")]
    Failed { command: String, stderr: String },
    #[error("{} is not a plain git folder: it is, or holds, a link or a pointer elsewhere", .0.display())]
    Redirected(PathBuf),
    #[error("{} is not a file of its own, so it is not written to", .0.display())]
    Shared(PathBuf),
    #[error("{0} is not a path inside the output folder")]
    BadPath(String),
    #[error("this repository has a format that the tool does not write to ({0}); commit by hand")]
    Format(&'static str),
    #[error("{} exists: another git command is running, or one stopped half way", .0.display())]
    Busy(PathBuf),
    #[error(
        "the git index could not be updated (a split index, say), so nothing was committed: {0}"
    )]
    Index(Box<GitError>),
}

/// The repository of the output folder.
#[derive(Debug)]
pub struct Repo {
    out: PathBuf,
}

impl Repo {
    /// Creates the repository when `<out>/.git` does not exist.
    pub fn open(out: &Path) -> Result<Self, GitError> {
        let out = out.canonicalize()?;
        let repo = Self { out };
        let dot_git = repo.dot_git();
        match dot_git.symlink_metadata() {
            // A `.git` file or link points at a repository somewhere else.
            Ok(meta) if !meta.is_dir() => return Err(GitError::Redirected(dot_git)),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let private = Private::new(&repo.out)?;
                let mut init = private.command();
                init.args(["init", "-q", "--template=", "--initial-branch=main"])
                    .arg(&repo.out);
                run("init", init)?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(repo)
    }

    /// Commits these files and nothing else. `None` if none of them changed.
    pub fn commit(&self, paths: &[&str], message: &str) -> Result<Option<String>, GitError> {
        // A line break would end the path in the lists given to git.
        if let Some(bad) = paths
            .iter()
            .find(|p| parts(p).is_none() || p.contains(['\n', '\r']))
        {
            return Err(GitError::BadPath((*bad).to_owned()));
        }
        if paths.is_empty() {
            return Ok(None);
        }
        self.plain()?;
        // Held to the end: no `git commit` of the user runs in between.
        let index = self.dot_git().join("index");
        let index_lock = Lock::take(self.dot_git().join("index.lock"))?;
        let head = self.head()?;

        let private = Private::new(&self.out)?;
        let repo = private.dir.join("repo");
        let mut init = private.command();
        init.args(["init", "-q", "--bare", "--template="])
            .arg(&repo);
        run("init", init)?;
        let objects = self.dot_git().join("objects");
        let git = |index: &Path, args: &[&str]| {
            let mut command = private.command();
            command
                .args(args)
                .env("GIT_DIR", &repo)
                .env("GIT_OBJECT_DIRECTORY", &objects)
                .env("GIT_INDEX_FILE", index);
            command
        };

        let entries = private.dir.join("entries");
        let ours = private.dir.join("index");
        let list = self.store(&private, paths, git(&ours, &[]))?;
        fs::write(&entries, list)?;

        let mut before = None;
        if let Some(parent) = &head.commit {
            run("read-tree", git(&ours, &["read-tree", parent]))?;
            let tree = format!("{parent}^{{tree}}");
            before = Some(run("rev-parse", git(&ours, &["rev-parse", &tree]))?);
        }
        let add = |index: &Path| {
            let mut command = git(index, &["update-index", "-z", "--index-info"]);
            command.stdin(File::open(&entries)?);
            run("update-index", command)
        };
        add(&ours)?;
        let tree = run("write-tree", git(&ours, &["write-tree"]))?;
        if before.as_ref() == Some(&tree) {
            return Ok(None);
        }
        let mut commit = git(&ours, &["commit-tree", &tree, "-m", message]);
        if let Some(parent) = &head.commit {
            commit.args(["-p", parent]);
        }
        let commit = run("commit-tree", commit)?;

        // What the user staged stays staged.
        not_special(&index)?;
        let new_index = match index.symlink_metadata() {
            Ok(_) => {
                let theirs = private.dir.join("theirs");
                fs::copy(&index, &theirs)?;
                add(&theirs).map_err(|e| GitError::Index(Box::new(e)))?;
                theirs
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => ours,
            Err(e) => return Err(e.into()),
        };
        let new_index = fs::read(new_index)?;

        self.set_head(&head, &commit, message)?;
        index_lock.replace(&index, &new_index)?;
        Ok(Some(commit))
    }

    fn dot_git(&self) -> PathBuf {
        self.out.join(".git")
    }

    /// Refuses a repository that would lead reading or writing elsewhere, or
    /// that this code cannot write to.
    fn plain(&self) -> Result<(), GitError> {
        let dot_git = self.dot_git();
        let redirected = || GitError::Redirected(dot_git.clone());
        for name in ["commondir", "objects/info/alternates"] {
            if dot_git.join(name).symlink_metadata().is_ok() {
                return Err(redirected());
            }
        }
        for name in [
            "HEAD",
            "config",
            "index",
            "packed-refs",
            "objects",
            "objects/info",
            "refs",
            "refs/heads",
            "logs",
            "logs/HEAD",
        ] {
            no_links(&self.out, &format!(".git/{name}"))?;
        }
        // git writes into these folders.
        for entry in fs::read_dir(dot_git.join("objects"))? {
            if entry?.file_type()?.is_symlink() {
                return Err(redirected());
            }
        }
        // Read as text only; git never loads it.
        let config = read_plain(&dot_git.join("config"))?.unwrap_or_default();
        let config = config.to_ascii_lowercase();
        if config.contains("objectformat") {
            return Err(GitError::Format("object format"));
        }
        if config.contains("refstorage") {
            return Err(GitError::Format("ref storage format"));
        }
        Ok(())
    }

    fn head(&self) -> Result<Head, GitError> {
        let dot_git = self.dot_git();
        let broken = || GitError::Format("unreadable HEAD");
        let head = read_plain(&dot_git.join("HEAD"))?.ok_or_else(broken)?;
        let head = head.trim_end();
        let Some(branch) = head.strip_prefix("ref: ") else {
            return Ok(Head {
                file: "HEAD".into(),
                commit: Some(hash(head).ok_or_else(broken)?),
            });
        };
        if !branch.starts_with("refs/heads/") || parts(branch).is_none() {
            return Err(broken());
        }
        no_links(&self.out, &format!(".git/{branch}"))?;
        no_links(&self.out, &format!(".git/logs/{branch}"))?;
        // Before anything is written, so that a refusal commits nothing.
        own_log(&dot_git.join("logs/HEAD"))?;
        own_log(&dot_git.join("logs").join(branch))?;
        let commit = match read_plain(&dot_git.join(branch))? {
            Some(text) => Some(hash(text.trim_end()).ok_or_else(broken)?),
            None => read_plain(&dot_git.join("packed-refs"))?
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.split_once(' '))
                .find(|(_, name)| *name == branch)
                .map(|(id, _)| hash(id).ok_or_else(broken))
                .transpose()?,
        };
        Ok(Head {
            file: branch.to_owned(),
            commit,
        })
    }

    /// Stores the files as they are and returns the input for
    /// `update-index --index-info`.
    fn store(
        &self,
        private: &Private,
        paths: &[&str],
        mut git: Command,
    ) -> Result<Vec<u8>, GitError> {
        let mut names = Vec::new();
        for path in paths {
            no_links(&self.out, path)?;
            let file = self.out.join(path);
            // A pipe in place of a file would never end.
            if !file.symlink_metadata()?.is_file() {
                return Err(GitError::BadPath((*path).to_owned()));
            }
            names.extend_from_slice(file.as_os_str().as_encoded_bytes());
            names.push(b'\n');
        }
        let list = private.dir.join("names");
        fs::write(&list, names)?;
        git.args(["hash-object", "-w", "--no-filters", "--stdin-paths"])
            .stdin(File::open(list)?);
        let ids = run("hash-object", git)?;
        let mut entries = Vec::new();
        for (path, id) in paths.iter().zip(ids.lines()) {
            write!(entries, "100644 {id}\t{path}\0")?;
        }
        Ok(entries)
    }

    /// Moves the branch (or a detached `HEAD`) to `commit`, with its log line.
    fn set_head(&self, head: &Head, commit: &str, message: &str) -> Result<(), GitError> {
        let dot_git = self.dot_git();
        let file = dot_git.join(&head.file);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut lock = file.clone().into_os_string();
        lock.push(".lock");
        Lock::take(lock.into())?.replace(&file, format!("{commit}\n").as_bytes())?;

        let old = head
            .commit
            .clone()
            .unwrap_or_else(|| "0".repeat(commit.len()));
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let subject = message.lines().next().unwrap_or_default();
        let line = format!("{old} {commit} {IDENTITY} {time} +0000\tcommit: {subject}\n");
        let mut logs = vec!["HEAD"];
        if head.file != "HEAD" {
            logs.push(&head.file);
        }
        for name in logs {
            let log = dot_git.join("logs").join(name);
            if let Some(parent) = log.parent() {
                fs::create_dir_all(parent)?;
            }
            own_log(&log)?;
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)?
                .write_all(line.as_bytes())?;
        }
        Ok(())
    }
}

/// Where the next commit goes.
struct Head {
    /// `HEAD` or the branch, below `.git`.
    file: String,
    /// `None` before the first commit.
    commit: Option<String>,
}

fn hash(text: &str) -> Option<String> {
    (text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
}

/// Refuses a link anywhere on the relative path below `root`.
fn no_links(root: &Path, path: &str) -> Result<(), GitError> {
    let mut full = root.to_path_buf();
    for part in path.split('/') {
        full.push(part);
        if full.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err(GitError::Redirected(full));
        }
    }
    Ok(())
}

/// A log is appended to in place: a FIFO would block the run, a hard link
/// would write into a file elsewhere.
fn own_log(path: &Path) -> Result<(), GitError> {
    match path.symlink_metadata() {
        Ok(meta) if !own_file(&meta) => Err(GitError::Shared(path.to_path_buf())),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn own_file(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        meta.is_file() && meta.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The text of a regular file; `None` if there is none.
fn read_plain(path: &Path) -> Result<Option<String>, GitError> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            Ok(Some(String::from_utf8_lossy(&fs::read(path)?).into_owned()))
        }
        Ok(_) => Err(GitError::Redirected(path.to_path_buf())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A git lock file, removed unless it replaced its target.
struct Lock {
    path: PathBuf,
}

impl Lock {
    fn take(path: PathBuf) -> Result<Self, GitError> {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => Ok(Self { path }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(GitError::Busy(path)),
            Err(e) => Err(e.into()),
        }
    }

    fn replace(self, target: &Path, content: &[u8]) -> io::Result<()> {
        fs::write(&self.path, content)?;
        fs::rename(&self.path, target)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Gone already after `replace`.
        let _ = fs::remove_file(&self.path);
    }
}

/// A new folder of this process only, outside the output folder, removed again.
struct Private {
    dir: PathBuf,
    out: PathBuf,
}

impl Private {
    fn new(out: &Path) -> Result<Self, GitError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().canonicalize()?.join(format!(
            "codeconverter-git-{}-{time}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        if dir.starts_with(out) {
            return Err(GitError::Redirected(dir));
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if the folder exists, so nothing can be waiting in it.
        builder.create(&dir)?;
        Ok(Self {
            dir,
            out: out.to_path_buf(),
        })
    }

    /// `git` started in this folder, with no config of the user or the system
    /// and none of their `GIT_*` variables.
    fn command(&self) -> Command {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        // A `PATH` entry inside the output folder could stand in for git.
        if let Some(path) = std::env::var_os("PATH") {
            let kept = std::env::split_paths(&path)
                .filter(|d| d.is_absolute() && !d.starts_with(&self.out));
            command.env(
                "PATH",
                std::env::join_paths(kept).unwrap_or_else(|_| OsString::new()),
            );
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .current_dir(&self.dir)
            .stdin(Stdio::null());
        let (name, email) = IDENTITY
            .trim_end_matches('>')
            .split_once(" <")
            .unwrap_or((IDENTITY, ""));
        for setting in [
            &format!("user.name={name}"),
            &format!("user.email={email}"),
            "core.hooksPath=/dev/null",
            "core.attributesFile=/dev/null",
            "core.fsmonitor=false",
            "gc.auto=0",
        ] {
            command.args(["-c", setting]);
        }
        command
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The trimmed output of a git command that succeeded.
fn run(name: &str, mut command: Command) -> Result<String, GitError> {
    let output = command.output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(GitError::Failed {
            command: name.to_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("a.rs"), "one").unwrap();
        (tmp, out)
    }

    #[test]
    fn a_new_repository_gets_one_commit_under_the_tool_identity() {
        let (_tmp, out) = folder();
        fs::create_dir(out.join(".converter")).unwrap();
        fs::write(out.join(".converter/state.json"), "{}").unwrap();

        let repo = Repo::open(&out).unwrap();
        let id = repo.commit(&["a.rs"], "batch 1").unwrap().unwrap();

        assert_eq!(git(&out, &["rev-list", "--count", "HEAD"]), "1");
        assert_eq!(git(&out, &["rev-parse", "HEAD"]), id);
        assert_eq!(git(&out, &["log", "--format=%an <%ae>"]), IDENTITY);
        assert_eq!(git(&out, &["ls-files"]), "a.rs");
        assert_eq!(repo.commit(&["a.rs"], "again").unwrap(), None);
        assert_eq!(Repo::open(&out).unwrap().commit(&[], "none").unwrap(), None);
    }

    #[test]
    fn only_the_given_paths_are_committed() {
        let (_tmp, out) = folder();
        fs::write(out.join(".gitignore"), "*.lock\n").unwrap();
        fs::write(out.join("Cargo.lock"), "x").unwrap();
        fs::write(out.join("user.txt"), "x").unwrap();
        fs::write(out.join("*.rs"), "literal name").unwrap();
        let repo = Repo::open(&out).unwrap();
        git(&out, &["add", "user.txt"]);

        repo.commit(&["a.rs", "Cargo.lock"], "batch").unwrap();

        assert_eq!(
            git(&out, &["ls-tree", "--name-only", "HEAD"]),
            "Cargo.lock\na.rs"
        );
        assert!(repo.commit(&["../x"], "bad").is_err());
    }

    #[test]
    fn a_parent_repository_is_never_touched() {
        let (tmp, out) = folder();
        git(tmp.path(), &["init", "-q"]);

        Repo::open(&out)
            .unwrap()
            .commit(&["a.rs"], "batch")
            .unwrap();

        assert!(out.join(".git").is_dir());
        assert_eq!(git(tmp.path(), &["rev-list", "--all", "--count"]), "0");
        assert_eq!(git(tmp.path(), &["ls-files"]), "");
    }

    #[test]
    fn a_broken_or_redirected_git_folder_is_an_error() {
        let (tmp, out) = folder();
        git(tmp.path(), &["init", "-q"]);
        fs::create_dir(out.join(".git")).unwrap();
        let result = Repo::open(&out).and_then(|r| r.commit(&["a.rs"], "batch"));
        assert!(result.is_err());

        fs::remove_dir_all(out.join(".git")).unwrap();
        fs::write(out.join(".git"), "gitdir: ../.git\n").unwrap();
        assert!(Repo::open(&out).is_err());
        assert_eq!(git(tmp.path(), &["rev-list", "--all", "--count"]), "0");
    }

    #[test]
    fn the_environment_and_global_config_are_shut_out() {
        let (_tmp, out) = folder();
        let private = Private::new(&out).unwrap();
        let command = private.command();
        let env: Vec<_> = command.get_envs().collect();
        for name in ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"] {
            assert!(env.iter().any(|(k, v)| *k == name && v.is_some()));
        }
        assert_eq!(command.get_current_dir(), Some(private.dir.as_path()));
        assert!(!private.dir.starts_with(&out));
        let dir = private.dir.clone();
        drop(private);
        assert!(!dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn hooks_are_not_run() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, out) = folder();
        let repo = Repo::open(&out).unwrap();
        let marker = tmp.path().join("ran");
        let hooks = tmp.path().join("hooks");
        for dir in [hooks.clone(), out.join(".git/hooks")] {
            fs::create_dir_all(&dir).unwrap();
            for name in ["pre-commit", "commit-msg", "post-commit"] {
                let hook = dir.join(name);
                let script = format!("#!/bin/sh\necho {name} >> '{}'\n", marker.display());
                fs::write(&hook, script).unwrap();
                fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        repo.commit(&["a.rs"], "one").unwrap().unwrap();
        git(&out, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
        fs::write(out.join("a.rs"), "two").unwrap();
        repo.commit(&["a.rs"], "two").unwrap().unwrap();

        assert!(!marker.exists());
    }

    /// A program that leaves `name` in the marker file and passes its input on.
    #[cfg(unix)]
    fn program(dir: &Path, name: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(format!("{name}.sh"));
        let marker = dir.join("ran");
        let script = format!(
            "#!/bin/sh\necho {name} >> '{}'\ncat 2>/dev/null\n",
            marker.display()
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    fn append(path: &Path, text: &str) {
        let mut all = fs::read_to_string(path).unwrap_or_default();
        all.push_str(text);
        fs::write(path, all).unwrap();
    }

    /// Every way a repository's own files name a program.
    #[cfg(unix)]
    #[test]
    fn a_planted_git_folder_and_attributes_run_nothing() {
        let (tmp, out) = folder();
        let dir = tmp.path();
        let repo = Repo::open(&out).unwrap();
        repo.commit(&["a.rs"], "one").unwrap().unwrap();
        let p = |name: &str| program(dir, name);
        let included = dir.join("included");
        fs::write(
            &included,
            format!("[filter \"i\"]\nclean = {}\n", p("include")),
        )
        .unwrap();
        append(
            &out.join(".git/config"),
            &format!(
                "[core]\nfsmonitor = {}\nsshCommand = {}\neditor = {}\npager = {}\n\
                 [credential]\nhelper = !{}\n[commit]\ngpgsign = true\n[gpg]\nprogram = {}\n\
                 [diff]\nexternal = {}\n[diff \"x\"]\ntextconv = {}\ncommand = {}\n\
                 [merge \"x\"]\ndriver = {}\n[filter \"x\"]\nclean = {}\nsmudge = {}\n\
                 [filter \"p\"]\nprocess = {}\nrequired = true\n[include]\npath = {}\n",
                p("fsmonitor"),
                p("ssh"),
                p("editor"),
                p("pager"),
                p("credential"),
                p("gpg"),
                p("external"),
                p("textconv"),
                p("diffcommand"),
                p("merge"),
                p("clean"),
                p("smudge"),
                p("process"),
                included.display(),
            ),
        );
        fs::create_dir_all(out.join(".git/hooks")).unwrap();
        for name in [
            "pre-commit",
            "commit-msg",
            "post-commit",
            "reference-transaction",
            "post-index-change",
        ] {
            fs::copy(p(name), out.join(".git/hooks").join(name)).unwrap();
        }
        fs::create_dir_all(out.join(".git/info")).unwrap();
        fs::write(out.join(".git/info/attributes"), "c.rs filter=p\n").unwrap();
        fs::write(
            out.join(".gitattributes"),
            "a.rs filter=x diff=x merge=x\nb.rs filter=i\n",
        )
        .unwrap();
        for name in ["a.rs", "b.rs", "c.rs"] {
            fs::write(out.join(name), "new").unwrap();
        }

        let id = Repo::open(&out)
            .unwrap()
            .commit(&["a.rs", "b.rs", "c.rs"], "two")
            .unwrap()
            .unwrap();

        let ran = fs::read_to_string(dir.join("ran")).unwrap_or_default();
        assert_eq!(ran, "", "planted programs ran");
        assert_eq!(
            fs::read_to_string(out.join(".git/HEAD")).unwrap(),
            "ref: refs/heads/main\n"
        );
        assert_eq!(
            fs::read_to_string(out.join(".git/refs/heads/main"))
                .unwrap()
                .trim(),
            id
        );
    }

    #[test]
    fn attributes_do_not_change_what_is_stored() {
        let (_tmp, out) = folder();
        fs::write(
            out.join(".gitattributes"),
            "* text eol=lf ident working-tree-encoding=UTF-16\n",
        )
        .unwrap();
        fs::write(out.join("a.rs"), "one\r\n$Id$\r\n").unwrap();
        Repo::open(&out)
            .unwrap()
            .commit(&["a.rs"], "one")
            .unwrap()
            .unwrap();

        let stored = Command::new("git")
            .arg("-C")
            .arg(&out)
            .args(["cat-file", "blob", "HEAD:a.rs"])
            .output()
            .unwrap();
        assert_eq!(stored.stdout, b"one\r\n$Id$\r\n");
    }

    #[test]
    fn the_user_commits_by_hand_between_two_runs() {
        let (_tmp, out) = folder();
        Repo::open(&out)
            .unwrap()
            .commit(&["a.rs"], "run one")
            .unwrap()
            .unwrap();
        for (key, value) in [
            ("user.name", "Me"),
            ("user.email", "me@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "input"),
        ] {
            git(&out, &["config", key, value]);
        }
        fs::write(out.join("mine.txt"), "mine").unwrap();
        git(&out, &["add", "mine.txt"]);
        git(&out, &["commit", "-qm", "by hand"]);
        git(&out, &["pack-refs", "--all"]);
        git(&out, &["gc", "-q"]);
        fs::write(out.join("staged.txt"), "staged").unwrap();
        git(&out, &["add", "staged.txt"]);

        fs::write(out.join("a.rs"), "two").unwrap();
        fs::create_dir(out.join("sub")).unwrap();
        fs::write(out.join("sub/b.rs"), "b").unwrap();
        let id = Repo::open(&out)
            .unwrap()
            .commit(&["a.rs", "sub/b.rs"], "run two")
            .unwrap()
            .unwrap();

        assert_eq!(git(&out, &["rev-parse", "HEAD"]), id);
        assert_eq!(
            git(&out, &["log", "--format=%s|%an"]),
            "run two|CodeConverter\nby hand|Me\nrun one|CodeConverter"
        );
        assert_eq!(
            git(&out, &["ls-tree", "-r", "--name-only", "HEAD"]),
            "a.rs\nmine.txt\nsub/b.rs"
        );
        // Nothing of ours looks changed, and what was staged still is.
        assert_eq!(git(&out, &["status", "--porcelain"]), "A  staged.txt");
        assert_eq!(git(&out, &["rev-parse", "HEAD@{0}"]), id);
        git(&out, &["fsck", "--strict"]);
    }

    /// Nothing is written, and the message says why.
    fn assert_skipped(out: &Path, why: &str) {
        let before = git(out, &["rev-parse", "HEAD"]);
        fs::write(out.join("a.rs"), "changed").unwrap();
        let error = Repo::open(out)
            .and_then(|r| r.commit(&["a.rs"], "two"))
            .unwrap_err()
            .to_string();
        assert!(error.contains(why), "{error}");
        assert_eq!(git(out, &["rev-parse", "HEAD"]), before);
    }

    fn committed() -> (tempfile::TempDir, PathBuf) {
        let (tmp, out) = folder();
        Repo::open(&out)
            .unwrap()
            .commit(&["a.rs"], "one")
            .unwrap()
            .unwrap();
        (tmp, out)
    }

    #[cfg(unix)]
    #[test]
    fn a_git_folder_that_leads_elsewhere_is_left_alone() {
        use std::os::unix::fs::symlink;
        for (file, text) in [
            (".git/objects/info/alternates", "/elsewhere\n"),
            (".git/commondir", "../..\n"),
        ] {
            let (_tmp, out) = committed();
            fs::create_dir_all(out.join(".git/objects/info")).unwrap();
            fs::write(out.join(file), text).unwrap();
            let error = Repo::open(&out)
                .and_then(|r| r.commit(&["a.rs"], "two"))
                .unwrap_err();
            assert!(matches!(error, GitError::Redirected(_)), "{error}");
        }
        for link in [
            ".git/refs/heads/main",
            ".git/index",
            ".git/objects",
            ".git/HEAD",
            ".git/logs",
        ] {
            let (tmp, out) = committed();
            let away = tmp.path().join("away");
            fs::rename(out.join(link), &away).unwrap();
            symlink(&away, out.join(link)).unwrap();
            assert_skipped(&out, "link");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_log_that_is_not_a_plain_file_of_its_own_is_not_written() {
        // A hard link: the line must not reach the file outside.
        for name in ["HEAD", "refs/heads/main"] {
            let (tmp, out) = committed();
            let log = out.join(".git/logs").join(name);
            let outside = tmp.path().join("outside");
            fs::write(&outside, "mine\n").unwrap();
            fs::remove_file(&log).unwrap();
            fs::hard_link(&outside, &log).unwrap();
            assert_skipped(&out, "not a file of its own");
            assert_eq!(fs::read_to_string(&outside).unwrap(), "mine\n");
        }
        // A FIFO: opening it would wait for ever.
        let (_tmp, out) = committed();
        let log = out.join(".git/logs/HEAD");
        fs::remove_file(&log).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&log)
            .status()
            .unwrap();
        assert!(made.success());
        assert_skipped(&out, "not a file of its own");
    }

    #[test]
    fn a_repository_the_tool_cannot_add_to_safely_is_said_plainly() {
        let (_tmp, out) = committed();
        fs::write(out.join(".git/index.lock"), "").unwrap();
        assert_skipped(&out, "index.lock");
        assert!(out.join(".git/index.lock").exists());

        let (_tmp, out) = committed();
        git(&out, &["update-index", "--split-index"]);
        assert_skipped(&out, "index");
        assert!(!out.join(".git/index.lock").exists());

        let (_tmp, out) = committed();
        append(
            &out.join(".git/config"),
            "[extensions]\nrefStorage = reftable\n",
        );
        fs::write(out.join("a.rs"), "changed").unwrap();
        let error = Repo::open(&out)
            .and_then(|r| r.commit(&["a.rs"], "two"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("format"), "{error}");
    }
}
