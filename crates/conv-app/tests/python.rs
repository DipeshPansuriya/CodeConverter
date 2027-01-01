//! `convert` on the FastAPI projects: the new app compiles, every route is
//! listed, and nothing behind a login is open. No Python is run.

use std::path::{Path, PathBuf};
use std::process::Command;

use conv_core::model::{CheckOutcome, Report};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn convert(source: &Path) -> (tempfile::TempDir, Report) {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("out");
    let run = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
        .arg("convert")
        .arg(source)
        .arg("--out")
        .arg(&out)
        .arg("--no-llm")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    let text = std::fs::read_to_string(out.join(".converter/report.json"))
        .unwrap_or_else(|e| panic!("{e}: {said}{}", String::from_utf8_lossy(&run.stderr)));
    (folder, serde_json::from_str(&text).unwrap())
}

#[test]
fn the_planted_project_compiles_with_nothing_open() {
    let (_folder, report) = convert(&fixture("python/shapes"));
    assert_eq!(report.check, Some(CheckOutcome::Passed));
    assert_eq!(report.routes.len(), 9);
    assert!(report.routes.iter().all(|r| !r.open), "{:?}", report.routes);
}

#[test]
fn the_sample_compiles_with_only_the_tags_open() {
    let sample = fixture("cache/fastapi-realworld-example-app");
    if !sample.is_dir() {
        eprintln!("skipped: the FastAPI sample is not on this computer");
        return;
    }
    let (folder, report) = convert(&sample);
    assert_eq!(report.check, Some(CheckOutcome::Passed));
    assert_eq!(report.routes.len(), 19);
    // The one address without a login.
    let open: Vec<(&str, &str)> = report
        .routes
        .iter()
        .filter(|r| r.open)
        .map(|r| (r.verb.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(open, [("GET", "/api/tags")]);
    let routes = std::fs::read_to_string(folder.path().join("out/src/conv_routes.rs")).unwrap();
    assert_eq!(routes.matches("\nasync fn route").count(), 19);
    let settings = std::fs::read_to_string(folder.path().join("out/src/py_settings.rs")).unwrap();
    assert!(!settings.contains("test_secret"));
}
