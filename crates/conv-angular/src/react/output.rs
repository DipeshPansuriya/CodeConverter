//! The output folder: only ours is written, never through a link, and never
//! over a file that was changed since the last run.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component as Part, Path, PathBuf};

use super::{CONVERTER, TOOL};

/// What the last run wrote: path to a hash of its bytes.
const WRITTEN: &str = "written.json";
/// `npm install` rewrites it.
const REMADE: &str = "package-lock.json";

pub(crate) struct Out {
    pub root: PathBuf,
    before: BTreeMap<String, u64>,
    now: RefCell<BTreeMap<String, u64>>,
}

/// FNV-1a: tells an edited file from the one written.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A new, empty folder or the folder of an earlier run of this converter.
pub(crate) fn open(source: &Path, out: &Path) -> Result<Out, String> {
    let absolute = std::path::absolute(out).map_err(|e| e.to_string())?;
    if absolute.components().any(|c| c == Part::ParentDir) {
        return Err("the output folder must be written without `..`".into());
    }
    let source = source.canonicalize().map_err(|e| e.to_string())?;
    // The nearest folder that exists says where the output really is.
    let mut above = absolute.as_path();
    while above.symlink_metadata().is_err() {
        above = above.parent().ok_or("the output folder has no parent")?;
    }
    let real = above.canonicalize().map_err(|e| e.to_string())?;
    let real = real.join(absolute.strip_prefix(above).map_err(|e| e.to_string())?);
    if real.starts_with(&source) || source.starts_with(&real) {
        return Err("the output folder and the source must not hold each other".into());
    }
    let mut before = BTreeMap::new();
    if let Ok(found) = fs::symlink_metadata(&real) {
        if !found.is_dir() {
            return Err("the output is not a folder".into());
        }
        let empty = fs::read_dir(&real)
            .map_err(|e| e.to_string())?
            .next()
            .is_none();
        let ours = fs::read_to_string(real.join(TOOL).join("report.json"))
            .is_ok_and(|t| t.contains(CONVERTER));
        if !empty && !ours {
            return Err(
                "the output folder is not empty and holds no earlier run. Nothing was written."
                    .into(),
            );
        }
        let listed = fs::read_to_string(real.join(TOOL).join(WRITTEN))
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, u64>>(&t).ok());
        // Without the list a hand edit cannot be told from our own file. A
        // first run that did not finish has no list yet and may be run again.
        let unfinished = fs::read_to_string(real.join(TOOL).join("report.json"))
            .is_ok_and(|t| t.contains("\"unfinished\":true"));
        if !empty && listed.is_none() && !unfinished {
            return Err(format!(
                "the output folder has no readable {TOOL}/{WRITTEN}, so files changed by hand cannot be told apart. Nothing was written. Convert into another folder."
            ));
        }
        before = listed.unwrap_or_default();
    }
    let edited: Vec<&str> = before
        .iter()
        .filter(|(path, was)| {
            *path != REMADE && fs::read(real.join(path)).is_ok_and(|now| hash(&now) != **was)
        })
        .map(|(path, _)| path.as_str())
        .collect();
    if !edited.is_empty() {
        return Err(format!(
            "these files were changed since the last run and would be written over: {}. Nothing was written. Convert into another folder.",
            edited.join(", ")
        ));
    }
    let out = Out {
        root: real,
        before,
        now: RefCell::default(),
    };
    // From here the folder is ours, also if the run does not finish.
    let mark = format!("{{\"converter\":\"{CONVERTER}\",\"unfinished\":true}}\n");
    out.write(&format!("{TOOL}/report.json"), mark.as_bytes())?;
    Ok(out)
}

impl Out {
    fn place(&self, path: &str) -> Result<PathBuf, String> {
        let mut at = self.root.clone();
        for part in Path::new(path).components() {
            let Part::Normal(p) = part else {
                return Err(format!("{path} is not a path inside the output"));
            };
            at.push(p);
            if at
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink())
            {
                return Err(format!("{path} goes through a link"));
            }
        }
        Ok(at)
    }

    pub fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let at = self.place(path)?;
        let tool = path.starts_with(TOOL) || path == REMADE || path == super::REPORT_MD;
        // A file of the user's own at a place we want is not ours to replace.
        if !tool
            && !self.before.is_empty()
            && !self.before.contains_key(path)
            && fs::read(&at).is_ok_and(|found| found != bytes)
        {
            return Err(format!(
                "{path} is in the output folder and was not written by the tool: it was left as it is"
            ));
        }
        let parent = at.parent().ok_or("no parent folder")?;
        fs::create_dir_all(parent)
            .and_then(|()| fs::write(&at, bytes))
            .map_err(|e| format!("{path} could not be written: {e}"))?;
        if !tool {
            self.now.borrow_mut().insert(path.to_owned(), hash(bytes));
        }
        Ok(())
    }

    pub fn remove(&self, path: &str) {
        if let Ok(at) = self.place(path) {
            let _ = fs::remove_file(at);
        }
    }

    /// Kept for the next run; older files that are still there stay listed.
    pub fn finish(&self) -> Result<(), String> {
        let mut all: BTreeMap<String, u64> = self
            .before
            .iter()
            .filter(|(path, _)| self.root.join(path).is_file())
            .map(|(path, h)| (path.clone(), *h))
            .collect();
        all.extend(self.now.borrow().clone());
        let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
        self.write(&format!("{TOOL}/{WRITTEN}"), text.as_bytes())
    }
}
