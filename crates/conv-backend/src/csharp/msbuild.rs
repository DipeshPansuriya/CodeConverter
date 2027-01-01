//! What a C# build reads that the scan of the source folder did not give: the
//! build files in the folders above it, and what a restore keeps under `obj`
//! (rule book 2.13). Read only; a link is never followed.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use conv_core::model::Project;
use conv_core::scan::MAX_FILE_BYTES;

use super::detect::{self, CsProj};

/// The files MSBuild looks for from a project folder upwards: the first of each
/// name is the one it takes.
const NEAREST: &[&str] = &[
    "Directory.Build.props",
    "Directory.Build.targets",
    "Directory.Packages.props",
    "Directory.Build.rsp",
];
/// NuGet merges every one of these up to the root.
pub(super) const NUGET: &[&str] = &["nuget.config", "NuGet.config", "NuGet.Config"];

/// A file that is not part of the source files, or why it cannot be judged.
pub(super) struct Found {
    /// How the report names it.
    pub(super) path: String,
    pub(super) text: Result<String, String>,
    /// Above the source folder, not under an `obj` folder of it.
    pub(super) above: bool,
}

/// The file, `None` if there is none.
fn look(path: &Path, shown: String, above: bool) -> Option<Found> {
    let text = match fs::symlink_metadata(path) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return None;
        }
        Err(e) => Err(format!("it cannot be looked at: {e}")),
        Ok(meta) if !meta.is_file() => Err("it is a link or not a plain file, not read".into()),
        Ok(meta) if meta.len() > MAX_FILE_BYTES => Err("it is too large to read".into()),
        Ok(_) => fs::read(path)
            .map_err(|e| format!("it cannot be read: {e}"))
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".into())),
    };
    Some(Found {
        path: shown,
        text,
        above,
    })
}

/// The build files above the source folder that apply to the projects.
pub(super) fn above(project: &Project, compiled: &[&str]) -> Vec<Found> {
    let root = &project.root;
    if !root.is_absolute() {
        return Vec::new();
    }
    // Those the source folder holds itself are source files.
    let held = |dir: &str, name: &str| {
        let mut dir = dir;
        loop {
            let wanted = if dir.is_empty() {
                name.to_owned()
            } else {
                format!("{dir}/{name}")
            };
            if project
                .files
                .iter()
                .any(|f| f.path.eq_ignore_ascii_case(&wanted))
            {
                return true;
            }
            if dir.is_empty() {
                return false;
            }
            dir = detect::folder(dir);
        }
    };
    let mut found = Vec::new();
    for name in NEAREST {
        if compiled.iter().all(|dir| held(dir, name)) {
            continue;
        }
        for dir in root.ancestors().skip(1) {
            let path = dir.join(name);
            if let Some(file) = look(&path, path.display().to_string(), true) {
                found.push(file);
                break;
            }
        }
    }
    for dir in root.ancestors().skip(1) {
        let one = NUGET.iter().find_map(|name| {
            let path = dir.join(name);
            look(&path, path.display().to_string(), true)
        });
        found.extend(one);
    }
    found
}

/// The files under `obj` that MSBuild imports into a project:
/// `obj/<project file>.*.props` and `.targets`.
pub(super) fn under_obj(project: &Project, projects: &[&CsProj<'_>]) -> Vec<Found> {
    let root = &project.root;
    if !root.is_absolute() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for one in projects {
        let dir = detect::folder(one.path);
        let file = one.path.rsplit('/').next().unwrap_or(one.path);
        let prefix = format!("{}.", file.to_ascii_lowercase());
        for obj in entries(&root.join(dir), &mut found) {
            if !obj.eq_ignore_ascii_case("obj") {
                continue;
            }
            let obj = root.join(dir).join(obj);
            for name in entries(&obj, &mut found) {
                let lower = name.to_ascii_lowercase();
                let imported = lower.starts_with(&prefix)
                    && (lower.ends_with(".props") || lower.ends_with(".targets"));
                if !imported {
                    continue;
                }
                let path = obj.join(&name);
                let shown = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                found.extend(look(&path, shown, false));
            }
        }
    }
    found
}

/// The names in a folder; a folder that is a link or cannot be listed is a
/// finding of its own.
fn entries(dir: &Path, found: &mut Vec<Found>) -> Vec<String> {
    let lost = |why: String| Found {
        path: dir.display().to_string(),
        text: Err(why),
        above: false,
    };
    match fs::symlink_metadata(dir) {
        Err(_) => return Vec::new(),
        Ok(meta) if meta.file_type().is_symlink() => {
            found.push(lost("it is a link, not followed".into()));
            return Vec::new();
        }
        Ok(_) => {}
    }
    let listed = fs::read_dir(dir).and_then(|all| {
        all.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<Vec<_>, _>>()
    });
    match listed {
        Ok(mut names) => {
            names.sort();
            names
        }
        Err(e) => {
            found.push(lost(format!("it cannot be listed: {e}")));
            Vec::new()
        }
    }
}
