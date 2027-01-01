//! `convert --run-old-app`: the limits are shown and the yes is asked for, and
//! the old app is compared with the new one. Every project here is made up.
#![cfg(target_os = "macos")]

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
</Project>
"#;

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
app.MapGet("/api/made", () => Results.Ok(new { name = "made-up" }));
app.Run();
"#;

/// Converts a made-up web app, typing `typed` at the question.
fn convert(dir: &Path, extra: &[&str], typed: &str) -> String {
    let source = dir.join("App");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("App.csproj"), PROJECT).unwrap();
    fs::write(source.join("Program.cs"), PROGRAM).unwrap();
    let mut run = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
        .args(["convert", "--no-llm", "--run-old-app"])
        .args(extra)
        .arg(&source)
        .arg("--out")
        .arg(dir.join("app-rs"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    run.stdin
        .take()
        .unwrap()
        .write_all(typed.as_bytes())
        .unwrap();
    let done = run.wait_with_output().unwrap();
    String::from_utf8_lossy(&done.stdout).into_owned()
}

#[test]
fn without_a_yes_at_the_question_the_old_app_is_not_run() {
    for typed in ["", "\n", "n\n", "no thanks\n"] {
        let dir = tempfile::tempdir().unwrap();
        let said = convert(dir.path(), &[], typed);
        let limits = said.find("macOS cannot stop an app");
        let asked = said.find("[y/N]");
        assert!(limits.is_some() && limits < asked, "{said}");
        assert!(
            said.contains("Old app: not run: you did not say yes"),
            "{said}"
        );
        assert!(!said.contains("Fetching"), "{said}");
        assert!(
            !dir.path()
                .join("app-rs/.converter/comparison.json")
                .exists()
        );
    }
}

/// The new app answers 501, so its route is neither the same nor different.
#[test]
fn the_apps_are_compared_and_the_result_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let said = convert(dir.path(), &["--yes-run-old-app"], "");
    assert!(!said.contains("[y/N]"), "{said}");
    assert!(said.contains("GET /api/made: not compared"), "{said}");
    assert!(said.contains("Proven same: 0 of 1 routes"), "{said}");
    let kept = fs::read_to_string(dir.path().join("app-rs/.converter/comparison.json")).unwrap();
    assert!(
        kept.contains(r#""not_compared": 1"#) && kept.contains("501"),
        "{kept}"
    );
    let report = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
        .arg("report")
        .arg(dir.path().join("app-rs"))
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&report.stdout);
    assert!(report.contains("Proven same: 0 of 1 routes"), "{report}");
}
