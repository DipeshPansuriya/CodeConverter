//! Project walk and inventory; the source is read only.
//!
//! Nothing is dropped silently: every file ends up in `Project::files` or in
//! `Project::skipped`. A skipped folder is one entry ending in `/`.

use std::ffi::OsStr;
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::model::{Project, Skipped, SourceFile};

/// Larger files are not hand-written source.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("cannot read the source folder {}: {source}", path.display())]
pub struct ScanError {
    pub path: PathBuf,
    pub source: std::io::Error,
}

/// Reads the source folder. `.gitignore`, `.ignore` and `.git/info/exclude`
/// apply, also those of the repository the folder sits in. Symbolic links are
/// not followed.
pub fn scan(root: &Path) -> Result<Project, ScanError> {
    let error = |source| ScanError {
        path: root.to_path_buf(),
        source,
    };
    let root = root.canonicalize().map_err(error)?;
    let entries = entries(&root).map_err(error)?;

    let mut rules = Vec::new();
    if let Some(depth) = root.ancestors().position(|a| a.join(".git").exists()) {
        let above: Vec<&Path> = root.ancestors().take(depth + 1).skip(1).collect();
        for dir in above.into_iter().rev() {
            add_rules(dir, &mut rules);
        }
    }

    let mut project = Project {
        root: root.clone(),
        files: Vec::new(),
        skipped: Vec::new(),
    };
    walk(&root, "", entries, &mut rules, &mut project);
    project.files.sort_by(|a, b| a.path.cmp(&b.path));
    project.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(project)
}

/// Every entry, including the ones that cannot be read.
fn entries(dir: &Path) -> std::io::Result<Vec<std::io::Result<DirEntry>>> {
    Ok(fs::read_dir(dir)?.collect())
}

fn add_rules(dir: &Path, rules: &mut Vec<Gitignore>) {
    // Lowest priority first.
    for name in [".git/info/exclude", ".gitignore", ".ignore"] {
        let file = dir.join(name);
        if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut builder = GitignoreBuilder::new(dir);
        // A bad line only means that line excludes nothing.
        let _ = builder.add(&file);
        if let Ok(matcher) = builder.build() {
            rules.push(matcher);
        }
    }
}

/// The nearest rule that says anything wins.
fn is_ignored(rules: &[Gitignore], path: &Path, is_dir: bool) -> bool {
    rules
        .iter()
        .rev()
        .map(|r| r.matched(path, is_dir))
        .find(|m| !m.is_none())
        .is_some_and(|m| m.is_ignore())
}

/// `bin` and `obj` are build output only beside a project file.
fn folder_reason(name: &str, beside_project: bool) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "bin" | "obj" if beside_project => Some(Skipped::BUILD_OUTPUT),
        "node_modules" => Some(Skipped::PACKAGES),
        ".git" | ".hg" | ".svn" => Some(Skipped::VERSION_CONTROL),
        ".converter" => Some(Skipped::TOOL_FOLDER),
        _ => None,
    }
}

fn has_extension(name: &OsStr, extensions: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|x| extensions.iter().any(|e| x.eq_ignore_ascii_case(e)))
}

/// `.cs` files in a folder that is skipped; symbolic links are not followed.
fn count_sources(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => count_sources(&entry.path()),
            Ok(kind) => usize::from(kind.is_file() && has_extension(&entry.file_name(), &["cs"])),
            Err(_) => 0,
        })
        .sum()
}

fn skip_folder(project: &mut Project, folder: String, full: &Path, reason: &str) {
    let reason = match count_sources(full) {
        0 => reason.to_owned(),
        1 => format!("{reason}, holds 1 .cs file"),
        n => format!("{reason}, holds {n} .cs files"),
    };
    skip(project, folder, reason);
}

fn may_hold_secrets(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == ".env" || (name.starts_with(".env.") && !name.ends_with(".example"))
}

fn walk(
    dir: &Path,
    prefix: &str,
    entries: Vec<std::io::Result<DirEntry>>,
    rules: &mut Vec<Gitignore>,
    project: &mut Project,
) {
    let outer = rules.len();
    add_rules(dir, rules);
    let beside_project = entries
        .iter()
        .flatten()
        .any(|e| has_extension(&e.file_name(), &["csproj", "fsproj", "vbproj"]));
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                skip(project, format!("{prefix}?"), format!("cannot read: {e}"));
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            let path = format!("{prefix}{}", name.to_string_lossy());
            skip(project, path, "name is not UTF-8");
            continue;
        };
        let path = format!("{prefix}{name}");
        let full = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(e) => {
                skip(project, path, format!("cannot read: {e}"));
                continue;
            }
        };
        if kind.is_symlink() {
            skip(project, path, "symbolic link, not followed");
        } else if kind.is_dir() {
            let folder = format!("{path}/");
            if let Some(reason) = folder_reason(name, beside_project) {
                skip_folder(project, folder, &full, reason);
            } else if is_ignored(rules, &full, true) {
                skip_folder(project, folder, &full, Skipped::IGNORED);
            } else {
                match self::entries(&full) {
                    Ok(inner) => walk(&full, &folder, inner, rules, project),
                    Err(e) => skip(project, folder, format!("cannot read: {e}")),
                }
            }
        } else if !kind.is_file() {
            skip(project, path, "not a regular file");
        } else if is_ignored(rules, &full, false) {
            skip(project, path, Skipped::IGNORED);
        } else if may_hold_secrets(name) {
            skip(project, path, "may hold secrets, not read");
        } else {
            match read_text(&full) {
                Ok(text) => project.files.push(SourceFile::new(path, text)),
                Err(reason) => skip(project, path, reason),
            }
        }
    }
    rules.truncate(outer);
}

fn read_text(path: &Path) -> Result<String, String> {
    let cannot = |e: std::io::Error| format!("cannot read: {e}");
    if fs::metadata(path).map_err(cannot)?.len() > MAX_FILE_BYTES {
        return Err(format!("larger than {MAX_FILE_BYTES} bytes"));
    }
    String::from_utf8(fs::read(path).map_err(cannot)?).map_err(|_| "not UTF-8 text".to_owned())
}

fn skip(project: &mut Project, path: String, reason: impl Into<String>) {
    project.skipped.push(Skipped {
        path,
        reason: reason.into(),
    });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn put(root: &Path, path: &str, content: &[u8]) {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, content).unwrap();
    }

    fn files(project: &Project) -> Vec<&str> {
        project.files.iter().map(|f| f.path.as_str()).collect()
    }

    fn reason<'a>(project: &'a Project, path: &str) -> &'a str {
        &project
            .skipped
            .iter()
            .find(|s| s.path == path)
            .unwrap_or_else(|| panic!("{path} is not listed: {:?}", project.skipped))
            .reason
    }

    #[test]
    fn ignore_rules_are_obeyed_and_every_skip_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, ".gitignore", b"*.log\ngen/\n");
        put(root, "src/.gitignore", b"local.cs\n!keep.log\n");
        put(root, "src/A.cs", b"class A {}");
        put(root, "src/local.cs", b"x");
        put(root, "src/keep.log", b"kept");
        put(root, "trace.log", b"x");
        put(root, "gen/G.cs", b"x");

        let project = scan(root).unwrap();

        assert_eq!(
            files(&project),
            [".gitignore", "src/.gitignore", "src/A.cs", "src/keep.log"]
        );
        assert_eq!(reason(&project, "src/local.cs"), Skipped::IGNORED);
        assert_eq!(reason(&project, "trace.log"), Skipped::IGNORED);
        assert_eq!(
            reason(&project, "gen/"),
            "excluded by an ignore rule, holds 1 .cs file"
        );
        assert_eq!(project.skipped.len(), 3);
    }

    #[test]
    fn rules_of_the_repository_above_the_source_apply() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        put(dir.path(), ".gitignore", b"*.tmp\n");
        put(dir.path(), "app/x.tmp", b"x");
        put(dir.path(), "app/A.cs", b"x");

        let project = scan(&dir.path().join("app")).unwrap();

        assert_eq!(files(&project), ["A.cs"]);
        assert_eq!(reason(&project, "x.tmp"), Skipped::IGNORED);
    }

    #[test]
    fn build_output_and_version_control_folders_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "Api/A.cs", b"x");
        put(root, "Api/Api.csproj", b"<Project/>");
        put(root, "Api/bin/Debug/a.dll", b"x");
        put(root, "Api/Obj/project.assets.json", b"x");
        put(root, "node_modules/p/index.js", b"x");
        put(root, ".git/config", b"x");
        put(root, "Scripts/bin", b"a file called bin is kept");

        let project = scan(root).unwrap();

        assert_eq!(
            files(&project),
            ["Api/A.cs", "Api/Api.csproj", "Scripts/bin"]
        );
        for folder in ["Api/bin/", "Api/Obj/", "node_modules/", ".git/"] {
            assert!(!reason(&project, folder).is_empty());
        }
    }

    #[test]
    fn bin_and_obj_are_skipped_only_beside_a_project_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "Features/Bin/BinController.cs", b"x");
        put(root, "Features/obj/Item.cs", b"x");
        put(root, "Api/Api.CSPROJ", b"<Project/>");
        put(root, "Api/obj/Debug/A.g.cs", b"x");
        put(root, "Api/obj/B.CS", b"x");
        put(root, "Api/bin/a.dll", b"x");

        let project = scan(root).unwrap();

        assert_eq!(
            files(&project),
            [
                "Api/Api.CSPROJ",
                "Features/Bin/BinController.cs",
                "Features/obj/Item.cs"
            ]
        );
        assert_eq!(
            reason(&project, "Api/obj/"),
            "build output folder, holds 2 .cs files"
        );
        assert_eq!(reason(&project, "Api/bin/"), "build output folder");
    }

    #[test]
    fn unreadable_content_is_listed_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "latin1.cs", b"// caf\xe9");
        put(root, "big.cs", &vec![b'a'; MAX_FILE_BYTES as usize + 1]);
        put(root, ".env", b"KEY=value");
        put(root, "bom.cs", b"\xef\xbb\xbfclass B {}");

        let project = scan(root).unwrap();

        assert_eq!(files(&project), ["bom.cs"]);
        assert_eq!(project.files[0].text, "\u{feff}class B {}");
        assert_eq!(reason(&project, "latin1.cs"), "not UTF-8 text");
        assert!(reason(&project, "big.cs").starts_with("larger than"));
        assert!(reason(&project, ".env").contains("secrets"));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_listed_and_never_followed() {
        let outside = tempfile::tempdir().unwrap();
        put(outside.path(), "secret.cs", b"x");
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();

        let project = scan(dir.path()).unwrap();

        assert!(project.files.is_empty());
        assert_eq!(reason(&project, "link"), "symbolic link, not followed");
    }

    #[test]
    fn a_missing_source_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scan(&dir.path().join("nope")).is_err());
    }
}
