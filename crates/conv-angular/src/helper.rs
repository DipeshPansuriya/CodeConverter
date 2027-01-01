//! Starts the Node helper that reads templates, with a time limit, an output
//! limit and, through Node's permission model, no network and no other files.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const TIME_LIMIT: Duration = Duration::from_secs(60);
const OUTPUT_LIMIT: u64 = 32 * 1024 * 1024;
pub const NEEDS: &str = "Node.js 22.22.3+, 24.15+ or 26+";

#[derive(Debug, Serialize)]
pub struct Declaration {
    pub id: String,
    pub name: String,
    pub component: bool,
    pub selector: Option<String>,
    pub pipe: Option<String>,
    #[serde(rename = "exportAs")]
    pub export_as: Option<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// For a conversion: not converted, and the name a view imports it by.
    pub stubbed: bool,
    pub alias: String,
}

#[derive(Debug, Serialize)]
pub struct Component {
    pub id: String,
    /// Inline text, or else `template_path` relative to the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(rename = "templatePath", skip_serializing_if = "Option::is_none")]
    pub template_path: Option<String>,
    /// Ids of the declarations the template may use.
    pub scope: Vec<String>,
    /// Its styles are kept to its own elements.
    pub scoped: bool,
}

#[derive(Debug, Serialize)]
pub struct Request {
    pub root: PathBuf,
    pub compiler: u32,
    pub declarations: Vec<Declaration>,
    pub components: Vec<Component>,
    /// Also write each template as TSX.
    pub emit: bool,
}

#[derive(Debug, Deserialize)]
pub struct Problem {
    pub message: String,
    pub line: u32,
}

#[derive(Debug, Deserialize)]
pub struct Listed {
    pub kind: String,
    pub line: u32,
}

#[derive(Debug, Deserialize)]
pub struct Template {
    pub id: String,
    pub errors: Vec<Problem>,
    pub uses: Vec<String>,
    /// Pipes used that are not in the project's scope (framework or library).
    pub pipes: Vec<String>,
    /// The node tree with positions.
    pub tree: Vec<Value>,
    pub total: usize,
    pub listed: Vec<Listed>,
    #[serde(default)]
    pub react: Option<React>,
}

#[derive(Debug, Deserialize)]
pub struct Note {
    pub level: String,
    pub line: u32,
    pub what: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct Counts {
    pub converted: usize,
    pub check: usize,
    pub left: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct React {
    pub body: String,
    /// Statements of the view before it returns: its named templates.
    pub locals: String,
    pub notes: Vec<Note>,
    /// Ids of the components and pipes the view names.
    pub used: Vec<String>,
    /// Tags with a `-` that are no component.
    pub tags: Vec<String>,
    pub built_in: bool,
    pub counts: Counts,
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    pub components: Vec<Template>,
}

fn new_enough(version: &str) -> bool {
    let mut parts = version.trim().trim_start_matches('v').split('.');
    let mut next = || {
        parts
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap_or(0)
    };
    match (next(), next(), next()) {
        (22, minor, patch) => (minor, patch) >= (22, 3),
        (24, minor, _) => minor >= 15,
        (major, _, _) => major >= 26,
    }
}

/// `node` is the program to start; its folder must not be inside the project.
pub fn check_node(node: &Path) -> Result<(), String> {
    let found = Command::new(node)
        .arg("--version")
        .current_dir(folder())
        .stdin(Stdio::null())
        .output()
        .map_err(|_| format!("Node.js was not found. Templates need {NEEDS}."))?;
    let version = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    if !new_enough(&version) {
        return Err(format!(
            "Node.js {version} is too old. Templates need {NEEDS}."
        ));
    }
    Ok(())
}

/// The helper's own folder. Node is only ever started from here.
fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("helper")
}

pub fn read_templates(node: &Path, request: &Request) -> Result<Reply, String> {
    check_node(node)?;
    let helper = folder();
    if !helper.join("node_modules").is_dir() {
        return Err(
            "the template helper is not installed (run `npm ci --ignore-scripts` in its folder)"
                .into(),
        );
    }
    let failed = |_| "the template helper could not be run".to_owned();
    let input = serde_json::to_vec(request).map_err(|_| "the request could not be written")?;
    let allow = |path: &Path| format!("--allow-fs-read={}", path.display());
    let mut child = Command::new(node)
        .arg("--permission")
        .arg(allow(&helper.canonicalize().map_err(failed)?))
        .arg(allow(&request.root))
        .arg("--max-old-space-size=1024")
        .arg(helper.join("helper.mjs"))
        .current_dir(&helper)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let mut stdin = child.stdin.take().ok_or("no input pipe")?;
    let stdout = child.stdout.take().ok_or("no output pipe")?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout
            .take(OUTPUT_LIMIT + 1)
            .read_to_end(&mut out)
            .map(|_| out)
    });
    let started = Instant::now();
    // The reader stops at the limit; a child still writing then waits and is stopped here.
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break Some(status);
        }
        if started.elapsed() > TIME_LIMIT
            || reader.is_finished() && started.elapsed() > TIME_LIMIT / 2
        {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = writer.join();
    let out = reader
        .join()
        .map_err(|_| "the template helper could not be read")?
        .map_err(failed)?;
    if out.len() as u64 > OUTPUT_LIMIT {
        return Err("the template helper wrote too much and was stopped".into());
    }
    match status {
        None => Err("the template helper took too long and was stopped".into()),
        Some(s) if !s.success() => Err("the template helper failed".into()),
        Some(_) => serde_json::from_slice(&out)
            .map_err(|_| "the answer of the template helper could not be read".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_old_node_is_told_in_plain_words() {
        let missing = check_node(Path::new("/nonexistent/node")).unwrap_err();
        assert!(missing.contains("Node.js was not found"), "{missing}");
        assert!(!new_enough("v22.22.2"));
        assert!(!new_enough("v24.14.0"));
        assert!(!new_enough("v25.9.0") && !new_enough("v20.19.0"));
        assert!(new_enough("v22.22.3") && new_enough("v24.15.0") && new_enough("v26.13.1"));
    }

    #[test]
    fn the_helper_reads_only_inside_the_project() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), "<p>secret</p>").unwrap();
        let link = root.join("out.html");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        let request = Request {
            root,
            compiler: 21,
            declarations: Vec::new(),
            emit: false,
            components: vec![Component {
                id: "a".into(),
                template: None,
                template_path: Some("out.html".into()),
                scope: Vec::new(),
                scoped: false,
            }],
        };
        let reply = read_templates(Path::new("node"), &request).unwrap();
        assert_eq!(reply.components[0].total, 0);
        assert!(!reply.components[0].errors.is_empty());
    }

    fn one_component(root: PathBuf, template: Option<String>, path: Option<String>) -> Request {
        Request {
            root,
            compiler: 21,
            declarations: Vec::new(),
            emit: true,
            components: vec![Component {
                id: "a".into(),
                template,
                template_path: path,
                scope: Vec::new(),
                scoped: false,
            }],
        }
    }

    #[test]
    fn a_template_file_is_read_up_to_one_mebibyte() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let text = "<p>a</p>";
        std::fs::write(root.join("at.html"), text.repeat(1024 * 1024 / text.len())).unwrap();
        std::fs::write(root.join("over.html"), "a".repeat(1024 * 1024 + 1)).unwrap();
        let read = |name: &str| {
            let request = one_component(root.clone(), None, Some(name.into()));
            read_templates(Path::new("node"), &request).unwrap()
        };
        assert!(read("at.html").components[0].errors.is_empty());
        let over = read("over.html");
        assert!(over.components[0].errors[0].message.contains("too large"));
    }

    #[test]
    fn a_quoted_value_in_the_written_code_has_no_angle_bracket() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let template = "<div title=\"&lt;/script&gt;\"></div>".to_owned();
        let request = one_component(root, Some(template), None);
        let reply = read_templates(Path::new("node"), &request).unwrap();
        let written = format!("{:?}", reply.components[0]);
        assert!(written.contains("u003C/script"), "{written}");
    }
}
