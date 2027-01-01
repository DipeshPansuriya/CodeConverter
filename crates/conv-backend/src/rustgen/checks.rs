//! The cargo commands for an output project and their messages. PLAN.md step 6.

use std::path::{Path, PathBuf};

use conv_core::model::{
    BuildGuard, CheckCommand, CommandOutput, Diagnostic, Location, Plan, Severity, sha256_hex,
};
use conv_core::verify::BUILD_DIR_ENV;
use serde::Deserialize;

/// Two commands: `cargo fetch` downloads and compiles nothing, then
/// `cargo check --offline` compiles without network settings.
///
/// Build output goes to the user's cargo folder (or `CONV_BUILD_DIR`), not `<out>/target`: cargo
/// runs the build scripts and loads the macros it finds there, so a folder
/// from someone else must not bring its own. Each output folder has its own,
/// whatever `CARGO_TARGET_DIR` or a cargo config says: with a shared folder,
/// cargo can take another project's build of the same name for this one and
/// report no errors.
pub fn checks(out: &Path) -> Vec<CheckCommand> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let home_cargo = home.map(|h| h.join(".cargo"));
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && !dir.starts_with(out))
        .or_else(|| home_cargo.clone().filter(|dir| dir.is_absolute()));
    let key = sha256_hex(out.as_os_str().as_encoded_bytes());
    // The core moves it there too; here for who runs the command without it.
    let base = std::env::var_os(BUILD_DIR_ENV)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && !dir.starts_with(out))
        .unwrap_or_else(|| {
            cargo_home
                .clone()
                .unwrap_or_else(std::env::temp_dir)
                .join("codeconverter-target")
        });
    let target = base.join(&key[..16]);
    let guard = guard(
        cargo_home.into_iter().chain(home_cargo).collect(),
        target.clone(),
    );
    // Absolute paths; these options beat environment and config files.
    let dir = target.to_string_lossy();
    let check = [
        "check",
        "--offline",
        "--message-format=json",
        "--color=never",
        &format!("--target-dir={dir}"),
        "--config",
        &format!("build.build-dir={}", serde_json::Value::from(&*dir)),
    ]
    .map(str::to_owned)
    .to_vec();
    let command = |name: &str, args: Vec<String>, network: bool| CheckCommand {
        name: name.into(),
        program: "cargo".into(),
        args,
        cwd: out.to_path_buf(),
        network,
        guard: guard.clone(),
    };
    vec![
        command(
            "cargo fetch",
            vec!["fetch".into(), "--color=never".into()],
            true,
        ),
        command("cargo check", check, false),
    ]
}

/// What cargo and rustup take up on their own in and above an output project.
/// `Cargo.toml` is exact, so the folder is its own workspace and has no build
/// script, path dependency or target that the tool did not write. The user's
/// cargo config (`~/.cargo`) applies as always.
fn guard(users_own: Vec<PathBuf>, build_output: PathBuf) -> BuildGuard {
    let list = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    BuildGuard {
        forbidden: list(&[
            ".cargo",
            "build.rs",
            "rust-toolchain",
            "rust-toolchain.toml",
        ]),
        forbidden_above: list(&[
            ".cargo/config",
            ".cargo/config.toml",
            "rust-toolchain",
            "rust-toolchain.toml",
        ]),
        users_own,
        exact: list(&["Cargo.toml"]),
        vetted: vec![("Cargo.lock".into(), public_crates_only)],
        build_output: Some(build_output),
    }
}

/// Whether a lock file is written the way cargo writes one and takes code from
/// crates.io only. A line in any other form counts as no.
fn public_crates_only(lock: &str) -> bool {
    let text = |quoted: &str| {
        quoted
            .strip_prefix('"')
            .and_then(|q| q.strip_suffix('"'))
            .is_some_and(|t| !t.contains(['"', '\\']))
    };
    lock.lines().all(|line| {
        if let Some(entry) = line.strip_prefix(' ') {
            return entry.strip_suffix(',').is_some_and(text);
        }
        match line.split_once(" = ") {
            Some(("source", v)) => v == "\"registry+https://github.com/rust-lang/crates.io-index\"",
            Some(("name" | "checksum", v)) => text(v),
            Some(("version", v)) => text(v) || v.parse::<u8>().is_ok(),
            Some(("dependencies", v)) => v == "[",
            Some(_) => false,
            None => matches!(line, "" | "]" | "[[package]]") || line.starts_with('#'),
        }
    })
}

/// One line of `cargo --message-format=json`.
#[derive(Deserialize)]
struct Line {
    reason: String,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    level: String,
    message: String,
    code: Option<ErrorCode>,
    #[serde(default)]
    spans: Vec<SpanInfo>,
    #[serde(default)]
    children: Vec<Message>,
}

#[derive(Deserialize)]
struct ErrorCode {
    code: String,
}

#[derive(Deserialize)]
struct SpanInfo {
    file_name: String,
    line_start: u32,
    column_start: u32,
    is_primary: bool,
    label: Option<String>,
    expansion: Option<Box<Expansion>>,
}

#[derive(Deserialize)]
struct Expansion {
    span: SpanInfo,
}

impl SpanInfo {
    /// This place, or for code of a macro the place in the project that
    /// called it. Files of the project have relative paths.
    fn local(&self) -> Option<&SpanInfo> {
        let mut span = self;
        loop {
            if !span.file_name.starts_with(['/', '<']) {
                return Some(span);
            }
            span = &span.expansion.as_ref()?.span;
        }
    }
}

impl Message {
    fn location(&self) -> Option<Location> {
        let primary = self.spans.iter().filter(|s| s.is_primary);
        let other = self.spans.iter().filter(|s| !s.is_primary);
        primary
            .chain(other)
            .find_map(SpanInfo::local)
            .map(|s| Location {
                path: s.file_name.replace('\\', "/"),
                line: s.line_start,
                column: s.column_start,
            })
            .or_else(|| self.children.iter().find_map(Message::location))
    }
}

/// The errors and warnings of `cargo check`, as `error[E0308]: ...` and
/// `warning[unused_must_use]: ...`; the core ties them to functions and picks
/// the lints that matter. A failure that cargo reports on stderr only (a
/// broken manifest, no network) gives none; the core then reports the end of
/// stderr.
pub fn diagnostics(output: &CommandOutput, _plan: &Plan) -> Vec<Diagnostic> {
    output
        .stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Line>(line).ok())
        .filter(|line| line.reason == "compiler-message")
        .filter_map(|line| line.message)
        .filter_map(|m| {
            // The last lines rustc adds only count the others.
            let (level, severity) = if m.level.starts_with("error") {
                if m.message.starts_with("aborting due to") {
                    return None;
                }
                ("error", Severity::Error)
            } else if m.level == "warning" {
                let message = &m.message;
                if message.ends_with("warning emitted") || message.ends_with("warnings emitted") {
                    return None;
                }
                ("warning", Severity::Warning)
            } else {
                return None;
            };
            let code = m
                .code
                .as_ref()
                .map_or(String::new(), |c| format!("[{}]", c.code));
            let label = m
                .spans
                .iter()
                .find(|s| s.is_primary)
                .and_then(|s| s.label.as_ref())
                .map_or(String::new(), |l| format!(": {l}"));
            let mut d = Diagnostic::new(severity, format!("{level}{code}: {}{label}", m.message));
            d.location = m.location();
            Some(d)
        })
        .collect()
}
