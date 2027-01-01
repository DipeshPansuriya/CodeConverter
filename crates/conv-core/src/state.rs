//! Load and save `model::State` (`<out>/.converter/state.json`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsio::{TOOL_DIR, atomic_write, not_special};
use crate::model::State;

/// Put this in `State::tool_version`.
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} is damaged ({reason}); choose an empty output folder", path.display())]
    Damaged { path: PathBuf, reason: String },
    #[error("{} was written by version {found}, this is version {TOOL_VERSION}; choose an empty output folder", path.display())]
    Version { path: PathBuf, found: String },
}

fn state_file(out: &Path) -> PathBuf {
    out.join(TOOL_DIR).join("state.json")
}

/// `None` only when there is no state file.
pub fn load(out: &Path) -> Result<Option<State>, StateError> {
    let path = state_file(out);
    let bytes = match not_special(&path).and_then(|()| fs::read(&path)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(StateError::Io { path, source }),
    };
    let damaged = |reason: String| StateError::Damaged {
        path: path.clone(),
        reason,
    };
    // The version first: an old file may not have today's fields.
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| damaged(e.to_string()))?;
    match value.get("tool_version").and_then(|v| v.as_str()) {
        None => Err(damaged("no tool_version".to_owned())),
        Some(found) if found != TOOL_VERSION => Err(StateError::Version {
            found: found.to_owned(),
            path,
        }),
        Some(_) => serde_json::from_value(value)
            .map(Some)
            .map_err(|e| damaged(e.to_string())),
    }
}

/// Replaces the state file with an atomic rename.
pub fn save(out: &Path, state: &State) -> Result<(), StateError> {
    let path = state_file(out);
    let write = || {
        let dir = out.join(TOOL_DIR);
        if dir.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err(io::Error::other("the tool folder is a symbolic link"));
        }
        fs::create_dir_all(&dir)?;
        atomic_write(&path, &serde_json::to_vec_pretty(state)?)
    };
    write().map_err(|source| StateError::Io {
        path: path.clone(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::model::Options;

    fn sample(version: &str) -> State {
        State {
            tool_version: version.into(),
            converter: "backend-csharp".into(),
            options: Options {
                name: "app-rs".into(),
                llm: false,
            },
            sources: Vec::new(),
            outputs: Vec::new(),
        }
    }

    #[test]
    fn saves_and_loads_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap(), None);

        save(dir.path(), &sample(TOOL_VERSION)).unwrap();
        save(dir.path(), &sample(TOOL_VERSION)).unwrap();

        assert_eq!(load(dir.path()).unwrap(), Some(sample(TOOL_VERSION)));
        assert_eq!(
            fs::read_dir(dir.path().join(".converter")).unwrap().count(),
            1
        );
    }

    #[test]
    fn another_version_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &sample("0.0.1")).unwrap();

        let message = load(dir.path()).unwrap_err().to_string();

        assert!(
            message.contains("0.0.1") && message.contains(TOOL_VERSION),
            "{message}"
        );
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_fresh_start() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".converter")).unwrap();
        for text in ["", "{", "{}", "{\"tool_version\":\"0.1.0\"}"] {
            fs::write(dir.path().join(".converter/state.json"), text).unwrap();
            let message = load(dir.path()).unwrap_err().to_string();
            assert!(message.contains("state.json"), "{message}");
        }
    }
}
