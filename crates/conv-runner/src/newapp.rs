//! The new project is built and started outside the box, so nothing the output
//! folder brought may run then. Its own build output, cargo settings, build
//! script, toolchain file and packages are never used: what is read is checked
//! against what the converter writes, and build output goes to the folder the
//! check step uses, outside the output folder.
//!
//! The rules are those of the check step (`checks`). `conv-core` keeps its test
//! of them to itself, so it is applied here again.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use conv_backend::rustgen::{checks, scaffold};
use conv_core::model::{CheckCommand, FileIndex, NameMap, Options, Plan};

/// A project that may be built.
#[derive(Debug)]
pub struct NewApp {
    /// `cargo <verb> --locked --offline`, with its build output outside.
    pub command: CheckCommand,
    /// The package, and so the name of its program.
    pub name: String,
}

/// The cargo command for the project in `out`, or why nothing of it may run.
pub fn cargo(out: &Path, verb: &str) -> Result<NewApp, String> {
    let out = out
        .canonicalize()
        .map_err(|e| format!("not built: {}: {e}", out.display()))?;
    let mut command = checks(&out)
        .into_iter()
        .find(|c| !c.network)
        .ok_or("not built: there is no way to check this project")?;
    let guard = &command.guard;
    let there = |path: &Path| path.symlink_metadata().is_ok();
    let plain = |path: &Path| path.symlink_metadata().is_ok_and(|m| m.is_file());
    let refused = |path: PathBuf| {
        Err(format!(
            "not built: {} was not made by this tool, and the build would use it, which can \
             run a program on this computer. Remove it, or pick another output folder.",
            path.display()
        ))
    };
    if let Some(name) = guard.forbidden.iter().find(|n| there(&out.join(n))) {
        return refused(out.join(name));
    }
    let own: Vec<PathBuf> = guard
        .users_own
        .iter()
        .filter_map(|dir| dir.canonicalize().ok())
        .collect();
    for folder in out.ancestors().skip(1) {
        for name in &guard.forbidden_above {
            let path = folder.join(name);
            let users = path
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .is_some_and(|p| own.contains(&p));
            if there(&path) && !users {
                return refused(path);
            }
        }
    }
    // `Cargo.toml` is fixed but for the name.
    let manifest = out.join("Cargo.toml");
    let text = plain(&manifest)
        .then(|| fs::read_to_string(&manifest).ok())
        .flatten()
        .unwrap_or_default();
    let name = text
        .lines()
        .find_map(|l| l.strip_prefix("name = \"")?.strip_suffix('"'))
        .unwrap_or_default()
        .to_string();
    if guard.exact != ["Cargo.toml"] || !ours(&name, &text) {
        return refused(manifest);
    }
    for (file, ok) in &guard.vetted {
        let path = out.join(file);
        if !there(&path) {
            return Err(format!(
                "not built: {} is not there, so the project was not checked. Convert it again.",
                path.display()
            ));
        }
        if !(plain(&path) && fs::read_to_string(&path).is_ok_and(|t| ok(&t))) {
            return refused(path);
        }
    }
    let inside = guard
        .build_output
        .as_ref()
        .is_none_or(|dir| !dir.is_absolute() || dir.starts_with(&out));
    if inside {
        return Err("not built: no folder for the build outside the output folder".into());
    }
    // `check --offline --message-format=.. --color=.. --target-dir=.. --config ..`
    command.args.retain(|a| {
        a != "check" && !a.starts_with("--message-format") && !a.starts_with("--color")
    });
    command.args.insert(0, verb.into());
    command.args.insert(1, "--locked".into());
    command.name = format!("cargo {verb}");
    Ok(NewApp { command, name })
}

/// Whether the converter writes exactly this text for this name, with or
/// without the crates of one of its databases and those of a converted login.
fn ours(name: &str, text: &str) -> bool {
    [None, Some("sqlite"), Some("postgres"), Some("sqlserver")]
        .into_iter()
        .any(|database| {
            [false, true]
                .into_iter()
                .any(|login| manifest(name, database, login).is_some_and(|ours| ours == text))
        })
}

/// The `Cargo.toml` the converter writes for a project of this name.
pub fn written(name: &str) -> Option<String> {
    manifest(name, None, false)
}

fn manifest(name: &str, database: Option<&str>, login: bool) -> Option<String> {
    // What the converter reads of a project with a database and with a login.
    let database = database.map(|database| ("database", database));
    let login = login.then_some(("around", r#"{"setup":{"jwt":"x"}}"#));
    let file = FileIndex {
        path: String::new(),
        language: String::new(),
        source_hash: String::new(),
        imports: Vec::new(),
        symbols: Vec::new(),
        settings: database
            .into_iter()
            .chain(login)
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
    };
    let plan = Plan {
        options: Options {
            name: name.into(),
            llm: false,
        },
        files: vec![file],
        names: NameMap::default(),
        batches: Vec::new(),
    };
    scaffold(&plan)
        .value
        .into_iter()
        .find(|f| f.path == "Cargo.toml")
        .map(|f| f.render().text)
}

/// The environment of a command started here: what cargo needs, none of the keys
/// of the shell, and no folder inside `out` that tools could be taken from.
pub fn environment(out: &Path) -> Vec<(&'static str, OsString)> {
    let real = out.canonicalize().unwrap_or_else(|_| out.to_path_buf());
    let outside = |dir: &Path| {
        dir.is_absolute()
            && !dir.starts_with(out)
            && !dir.canonicalize().is_ok_and(|d| d.starts_with(&real))
    };
    [
        "PATH",
        "HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
        "TMPDIR",
        "LANG",
        "CARGO_BUILD_JOBS",
        "DEVELOPER_DIR",
        "SDKROOT",
    ]
    .into_iter()
    .filter_map(|name| {
        let value = std::env::var_os(name)?;
        match name {
            "PATH" => {
                let kept = std::env::split_paths(&value).filter(|d| outside(d));
                Some((name, std::env::join_paths(kept).ok()?))
            }
            "RUSTUP_TOOLCHAIN" | "LANG" | "CARGO_BUILD_JOBS" => Some((name, value)),
            _ => outside(Path::new(&value)).then_some((name, value)),
        }
    })
    .collect()
}

#[cfg(test)]
mod login_tests {
    use super::*;

    /// A project with a converted login takes more crates, and is still ours.
    #[test]
    fn the_manifest_of_a_converted_login_is_ours() {
        let text = manifest("made-up", Some("sqlite"), true).unwrap();
        assert!(text.contains("hmac =") && text.contains("sqlx ="), "{text}");
        assert!(ours("made-up", &text));
        assert!(!ours("made-up", &format!("{text}made-up = \"1\"\n")));
    }
}
