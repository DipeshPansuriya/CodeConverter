//! One total is the same wherever it is shown: the live line, `status`,
//! `report.json`, `analyze` and the graph.

use std::fs;
use std::process::Command;

use conv_core::model::Report;

const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n</Project>\n";
const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
app.MapGet("/inline", () => 1);
app.MapGet("/named", Work.Named);
app.MapGet(Paths.Hidden, Work.Named);
app.Run();
"#;
const WORK: &str = r#"public interface IWork { int Load(int id); void Save(); }
public static class Work { public static int Named() => 1; }
"#;

#[test]
fn every_total_agrees_and_what_is_not_read_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("App");
    fs::create_dir_all(&source).unwrap();
    for (name, text) in [
        ("App.csproj", PROJECT),
        ("Program.cs", PROGRAM),
        ("Work.cs", WORK),
    ] {
        fs::write(source.join(name), text).unwrap();
    }
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
            .args(args)
            .current_dir(tmp.path())
            .env("CONV_LLM_URL", "http://127.0.0.1:9")
            .env(
                "CARGO_TARGET_DIR",
                std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("output"),
            )
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    let drawn = run(&["analyze", "App", "--out", "drawn"]);
    let converted = run(&["convert", "App", "--out", "out", "--no-llm"]);
    let status = run(&["status", "out"]);
    let report: Report =
        serde_json::from_slice(&fs::read(tmp.path().join("out/.converter/report.json")).unwrap())
            .unwrap();
    let functions = report.files.iter().flat_map(|f| &f.functions).count();
    // The lambda, `Named` and two declarations; the other mappings are none.
    assert_eq!(functions, 4, "{converted}");
    assert!(drawn.contains("Routes: 3. Functions: 4."), "{drawn}");
    assert!(drawn.contains("1 route could not be read"), "{drawn}");
    assert!(
        converted.contains("this route could not be read"),
        "{converted}"
    );
    assert!(
        converted.contains("Declarations without a body: 2"),
        "{converted}"
    );
    let has_code = status
        .lines()
        .find_map(|l| l.strip_prefix("Has code: "))
        .unwrap_or_else(|| panic!("{status}"));
    assert!(has_code.ends_with("of 2 functions"), "{status}");
    let n = has_code.split(' ').next().unwrap();
    let live = converted
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix('['))
        .and_then(|l| l.split_once(" with code]"))
        .unwrap_or_else(|| panic!("{converted}"));
    assert_eq!(live.0, format!("{n}/2"), "{converted}\n{status}");
    assert!(
        status.contains("of 3 routes") || status.contains("Stubbed"),
        "{status}"
    );
    let markdown = fs::read_to_string(tmp.path().join("out/REPORT.md")).unwrap();
    assert!(markdown.contains("1 route could not be read"), "{markdown}");
}
