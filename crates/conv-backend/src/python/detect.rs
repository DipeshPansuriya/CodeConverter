//! Recognises a Python web project from its imports.

use std::collections::BTreeSet;

use conv_core::model::{Detection, Project, Skipped};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framework {
    FastApi,
    Flask,
    Django,
}

impl Framework {
    pub fn name(self) -> &'static str {
        match self {
            Self::FastApi => "FastAPI",
            Self::Flask => "Flask",
            Self::Django => "Django",
        }
    }
}

/// An installed library inside the project folder, not the project itself.
fn library(path: &str, environments: &BTreeSet<&str>) -> bool {
    path.split('/')
        .any(|p| matches!(p, "site-packages" | ".venv" | "venv" | "__pypackages__"))
        || environments.iter().any(|e| path.starts_with(e))
}

fn test_code(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    folders.split('/').any(|f| f == "tests" || f == "test")
        || name.starts_with("test_")
        || name.ends_with("_test.py")
        || name == "conftest.py"
}

/// The Python files of the application, and those left out with the reason.
pub(super) fn sources(project: &Project) -> (Vec<String>, Vec<Skipped>) {
    let environments: BTreeSet<&str> = project
        .files
        .iter()
        .filter_map(|f| f.path.strip_suffix("pyvenv.cfg"))
        .filter(|folder| !folder.is_empty())
        .collect();
    let (mut own, mut left) = (Vec::new(), Vec::new());
    for file in project.files.iter().filter(|f| f.path.ends_with(".py")) {
        if library(&file.path, &environments) {
            continue;
        }
        if test_code(&file.path) {
            left.push(Skipped {
                path: file.path.clone(),
                reason: "test code, left out".into(),
            });
        } else {
            own.push(file.path.clone());
        }
    }
    (own, left)
}

/// True if a line of the text imports the package.
fn imports(text: &str, package: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        let first = words.next();
        matches!(first, Some("from" | "import"))
            && words
                .next()
                .is_some_and(|w| w.split(['.', ',']).next().is_some_and(|w| w == package))
    })
}

fn found(project: &Project) -> Option<(Framework, String)> {
    let (own, _) = sources(project);
    let own: BTreeSet<&str> = own.iter().map(String::as_str).collect();
    let files = || {
        project
            .files
            .iter()
            .filter(|f| own.contains(f.path.as_str()))
    };
    let using = |package: &str, made: &[&str]| {
        files()
            .find(|f| imports(&f.text, package) && made.iter().any(|m| f.text.contains(m)))
            .map(|f| f.path.clone())
    };
    if let Some(path) = using("fastapi", &["FastAPI(", "APIRouter("]) {
        return Some((Framework::FastApi, path));
    }
    if let Some(path) = using("flask", &["Flask(", "Blueprint("]) {
        return Some((Framework::Flask, path));
    }
    using(
        "django",
        &[
            "urlpatterns",
            "execute_from_command_line",
            "get_wsgi_application",
        ],
    )
    .map(|path| (Framework::Django, path))
}

/// The web framework of the Python project in the folder, if there is one.
pub fn framework(project: &Project) -> Option<Framework> {
    found(project).map(|(framework, _)| framework)
}

/// Only FastAPI is read; see [`framework`] for the others.
pub(super) fn detect(project: &Project) -> Option<Detection> {
    let (framework, path) = found(project)?;
    if framework != Framework::FastApi {
        return None;
    }
    let (sources, skipped) = sources(project);
    Some(Detection {
        converter: "backend-python".into(),
        summary: "Python FastAPI project".into(),
        evidence: vec![format!("{path}: makes a FastAPI app or router")],
        sources,
        skipped,
    })
}
