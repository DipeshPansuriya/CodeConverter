//! Recognises an Angular app and its version from `package.json` and the lock file.

use conv_core::model::{Project, SourceFile};
use serde_json::Value;

/// The Angular app of a project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Folder of its `package.json`, empty or ending in `/`.
    pub folder: String,
    /// The version of `@angular/core` installed or else asked for.
    pub version: String,
    /// False if only the range of `package.json` is known.
    pub locked: bool,
}

impl App {
    pub fn major(&self) -> u32 {
        let digits = self
            .version
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .split('.')
            .next();
        digits.and_then(|d| d.parse().ok()).unwrap_or(0)
    }
}

const LOCKS: [&str; 4] = [
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
];

pub(crate) fn file<'a>(project: &'a Project, path: &str) -> Option<&'a SourceFile> {
    project.files.iter().find(|f| f.path == path)
}

/// The version of `@angular/core` a lock file names.
fn in_lock(name: &str, text: &str) -> Option<String> {
    let version = |s: &str| {
        let v: String = s
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
            .collect();
        v.starts_with(|c: char| c.is_ascii_digit()).then_some(v)
    };
    if name == "package-lock.json" {
        let lock: Value = serde_json::from_str(text).ok()?;
        let found = &lock["packages"]["node_modules/@angular/core"]["version"];
        let found = found
            .as_str()
            .or_else(|| lock["dependencies"]["@angular/core"]["version"].as_str());
        return found.map(str::to_owned);
    }
    if name == "yarn.lock" {
        let mut lines = text.lines();
        lines.find(|l| l.trim_start_matches('"').starts_with("@angular/core@"))?;
        let line = lines.find(|l| l.trim_start().starts_with("version"))?;
        let rest = line.trim_start().trim_start_matches("version");
        return version(rest.trim_start_matches([' ', ':', '"']));
    }
    text.split("@angular/core@").skip(1).find_map(version)
}

/// The first Angular app of the folder, the one nearest to the top.
pub fn detect(project: &Project) -> Option<App> {
    let mut manifests: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| f.path == "package.json" || f.path.ends_with("/package.json"))
        .collect();
    manifests.sort_by_key(|f| (f.path.matches('/').count(), f.path.clone()));
    manifests.into_iter().find_map(|manifest| {
        let json: Value = serde_json::from_str(&manifest.text).ok()?;
        let asked = json["dependencies"]["@angular/core"].as_str()?;
        let folder = manifest.path.strip_suffix("package.json")?.to_owned();
        // A workspace keeps the lock file at the top.
        let locked = [folder.as_str(), ""].iter().find_map(|at| {
            LOCKS
                .iter()
                .find_map(|name| in_lock(name, &file(project, &format!("{at}{name}"))?.text))
        });
        Some(App {
            folder,
            locked: locked.is_some(),
            version: locked.unwrap_or_else(|| asked.to_owned()),
        })
    })
}
