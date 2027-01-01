//! Row 2917: a .NET build writes where the web files are (static web assets) as
//! whole paths of the box that built, some below `obj` or the box's package
//! folder. A second box has another path and no `obj`, so the app would not
//! start in it. The folders that the copy leaves behind are put inside the
//! source by the box itself, and the list is written again for each new box.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::Value;

use crate::boxed::{Limits, LockedBox, Mode};

/// The list ends like this, next to the app.
const LIST: &str = ".staticwebassets.runtime.json";
const LARGEST: u64 = 4 * 1024 * 1024;
const MOST_FOLDERS: usize = 200;
/// Inside the source of the box that built.
const KEPT: &str = "conv-assets";

#[derive(Debug, Default)]
pub(crate) struct Assets {
    /// The lists, below the source folder.
    lists: Vec<PathBuf>,
    /// The path a list holds, and the folder below the source that takes its
    /// place.
    folders: Vec<(String, PathBuf)>,
}

fn bad() -> String {
    "the list of the app's web files cannot be read".into()
}

fn read(boxed: &LockedBox, list: &Path) -> Result<Value, String> {
    let bytes = boxed.read_output(list, LARGEST).map_err(|_| bad())?;
    serde_json::from_slice(&bytes).map_err(|_| bad())
}

/// Where `root` of the box that built is found in a copy of its source: the same
/// folder, or one of `KEPT` for what the copy leaves behind. `None`: outside the
/// box, so the same for every box.
fn place(boxed: &Path, root: &str, number: usize) -> Option<(PathBuf, bool)> {
    let inside = Path::new(root).strip_prefix(boxed).ok()?;
    if !inside
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let copied = inside.strip_prefix("src").ok().filter(|below| {
        !below.components().any(|c| {
            [".git", "bin", "obj", "node_modules"]
                .iter()
                .any(|n| c.as_os_str() == *n)
        })
    });
    Some(match copied {
        Some(below) => (below.to_path_buf(), false),
        None => (Path::new(KEPT).join(number.to_string()), true),
    })
}

/// Reads the lists of the app built into `out` of this box, and keeps inside
/// its source what a copy would leave behind. Nothing may run in the box.
pub(crate) fn keep(boxed: &LockedBox, out: &Path, cancel: &AtomicBool) -> Result<Assets, String> {
    let mut assets = Assets::default();
    let source = boxed.source_dir();
    let below = out.strip_prefix(&source).map_err(|_| bad())?;
    for entry in fs::read_dir(out).map_err(|_| bad())?.flatten() {
        if !entry.file_name().to_string_lossy().ends_with(LIST) {
            continue;
        }
        let list = below.join(entry.file_name());
        let value = read(boxed, &list)?;
        let roots = value["ContentRoots"].as_array().ok_or_else(bad)?;
        for root in roots.iter().filter_map(Value::as_str) {
            if assets.folders.iter().any(|(there, _)| there == root) {
                continue;
            }
            if assets.folders.len() >= MOST_FOLDERS {
                return Err("the app has too many folders of web files".into());
            }
            let number = assets.folders.len();
            let Some((to, left_behind)) = place(boxed.root(), root, number) else {
                continue;
            };
            if left_behind {
                copy(boxed, Path::new(root), &source.join(&to), cancel)?;
            }
            assets.folders.push((root.to_string(), to));
        }
        assets.lists.push(list);
    }
    Ok(assets)
}

/// Done by the box's own programs, so a link the build made leads nowhere it
/// could not go itself.
fn copy(boxed: &LockedBox, from: &Path, to: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let failed = || "the app's web files could not be kept".to_string();
    let run = |program: &str, args: &[&str]| {
        let done = boxed
            .run(
                &Mode::Build,
                Path::new(program),
                args,
                &[],
                &Limits::default(),
                cancel,
            )
            .map_err(|e| e.to_string())?;
        (done.exit_code == Some(0) && done.stopped.is_none())
            .then_some(())
            .ok_or_else(failed)
    };
    let target = to.display().to_string();
    run("/bin/mkdir", &["-p", &target])?;
    // A folder the list names but the build did not make stays empty.
    if !from.is_dir() {
        return Ok(());
    }
    let all = format!("{}/.", from.display());
    run("/bin/cp", &["-R", "-P", &all, &target])
}

impl Assets {
    /// Writes the lists of a new copy again, for its own path. Nothing has run
    /// in this box yet: its source is as the copy made it, without links.
    pub(crate) fn settle(&self, boxed: &LockedBox) -> Result<(), String> {
        let source = boxed.source_dir();
        for list in &self.lists {
            let mut value = read(boxed, list)?;
            for root in value["ContentRoots"].as_array_mut().ok_or_else(bad)? {
                let Some((_, to)) = self.folders.iter().find(|(old, _)| root == old.as_str())
                else {
                    continue;
                };
                let folder = source.join(to);
                // A folder with nothing to copy is still there.
                fs::create_dir_all(&folder).map_err(|_| bad())?;
                *root = Value::String(format!("{}/", folder.display()));
            }
            fs::write(source.join(list), value.to_string()).map_err(|_| bad())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_copy_leaves_behind_is_kept_and_nothing_outside_the_box() {
        let boxed = Path::new("/made/box");
        let at = |root: &str| place(boxed, root, 3);
        assert_eq!(
            at("/made/box/src/App/wwwroot/"),
            Some(("App/wwwroot".into(), false))
        );
        for left in [
            "/made/box/src/App/obj/Release/net10.0/compressed/",
            "/made/box/nuget/packages/made.up/1.0.0/staticwebassets/",
        ] {
            assert_eq!(at(left), Some(("conv-assets/3".into(), true)), "{left}");
        }
        for outside in ["/made/other/src/", "/made/box/src/../../x", "relative"] {
            assert_eq!(at(outside), None, "{outside}");
        }
    }
}
