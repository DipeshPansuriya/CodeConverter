//! O3: the old app of a made-up project is restored, built, run and called in
//! the locked box. The project names no package, so nothing is fetched.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use conv_runner::boxed::Consent;
use conv_runner::oldapp::{Ask, Trial, try_old_app};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
</Project>
"#;

/// Answers 200 only with a test key and a throwaway database of the box.
const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
var key = builder.Configuration["Made:SigningKey"] ?? "";
var db = builder.Configuration.GetConnectionString("Made") ?? "";
var app = builder.Build();
app.MapGet("/api/made", () => key.Length == 64 && db.StartsWith("Data Source=/private/tmp/conv-box-")
    ? Results.Ok(new { items = new[] { 1, 2 }, name = "made-up" })
    : Results.StatusCode(500));
app.MapGet("/moved", () => Results.Redirect("http://192.0.2.1/"));
app.Run();
"#;

fn source(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn made_up(program: &str) -> tempfile::TempDir {
    source(&[
        ("App/App.csproj", PROJECT),
        ("App/Program.cs", program),
        (
            "App/appsettings.json",
            r#"{"ConnectionStrings":{"Made":"Server=made-up-server"}}"#,
        ),
    ])
}

fn tried(source: &Path, probes: &[&str]) -> (Trial, String) {
    let consent = Consent::from_option(true).unwrap();
    let probes: Vec<String> = probes.iter().map(ToString::to_string).collect();
    let ask = Ask {
        app: None,
        probes: &probes,
    };
    let mut said = String::new();
    let trial = try_old_app(
        consent,
        source,
        &ask,
        &AtomicBool::new(false),
        &mut |line| {
            said.push_str(line);
            said.push('\n');
        },
    );
    assert_eq!(trial.left_behind, None, "{said}");
    if let Some(folder) = &trial.folder {
        assert!(!folder.exists(), "the work folder stayed");
    }
    (trial, said)
}

#[test]
fn a_made_up_app_is_built_started_and_answers() {
    let source = made_up(PROGRAM);
    let (trial, said) = tried(source.path(), &["/api/made", "/moved", "no-slash"]);
    assert_eq!(trial.failed, None, "{said}");
    let got: Vec<(&str, u16)> = trial
        .answers
        .iter()
        .map(|a| (a.path.as_str(), a.status))
        .collect();
    // The redirect is reported and not followed; the odd path is not sent.
    assert_eq!(
        got,
        [("/", 404), ("/api/made", 200), ("/moved", 302)],
        "{said}"
    );
    assert_eq!(
        trial.answers[1].shape,
        "{items: [2 of number], name: string}"
    );
    let fetched = trial.restored.unwrap();
    assert_eq!((fetched.sent, fetched.refused.len()), (0, 0), "{said}");
    assert!(
        !source.path().join("App/obj").exists(),
        "the source was written to"
    );
}

#[test]
fn a_broken_copy_gives_a_plain_reason() {
    let source = made_up("this is not C#(\n");
    let (trial, said) = tried(source.path(), &[]);
    let failed = trial.failed.unwrap();
    assert_eq!(failed.reason, "it does not build", "{said}");
    assert!(
        failed.detail.iter().any(|l| l.contains("error CS")),
        "{said}"
    );
    assert!(trial.answers.is_empty());
    assert!(
        failed
            .detail
            .iter()
            .any(|l| l.starts_with("App/Program.cs")),
        "{said}"
    );
}

#[test]
fn an_app_that_stops_while_starting_gives_a_plain_reason() {
    let source = made_up("throw new InvalidOperationException(\"made-up cause\");\n");
    let (trial, said) = tried(source.path(), &[]);
    let failed = trial.failed.unwrap();
    assert_eq!(
        failed.reason, "it built but stopped while starting",
        "{said}"
    );
    assert!(
        failed.detail.iter().any(|l| l.contains("made-up cause")),
        "{said}"
    );
}

#[test]
fn of_two_web_apps_the_user_names_one() {
    let source = source(&[("A/A.csproj", PROJECT), ("B/B.csproj", PROJECT)]);
    let (trial, _) = tried(source.path(), &[]);
    let reason = trial.failed.unwrap().reason;
    assert!(
        reason.contains("A/A.csproj") && reason.contains("B/B.csproj"),
        "{reason}"
    );
    assert_eq!(trial.folder, None, "no box was needed");
}
