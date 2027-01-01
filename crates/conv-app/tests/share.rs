//! "Before you share this app": what the tool says about the secrets and the
//! access checks it wrote, and that no secret is printed outside `src/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// Made up for this test.
const PASSWORD: &str = "Vp4-made-up-pass-77";
const KEY: &str = "mk_live_made_up_0f93ab55c1d2";

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";
const CSPROJ: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>\n";

fn all(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn secrets_and_access_checks_are_listed_by_place_and_no_secret_is_printed() {
    let controller = format!(
        r#"using Microsoft.AspNetCore.Mvc;
namespace Demo;

[ApiController]
[Route("door")]
public class DoorController : ControllerBase
{{
    [HttpGet]
    public string Open(string password)
    {{
        if (password != "{PASSWORD}")
        {{
            return "no";
        }}
        return "{KEY}";
    }}
}}
"#
    );
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let out = tmp.path().join("out");
    fs::create_dir(&source).unwrap();
    for (name, text) in [
        ("App.csproj", CSPROJ),
        ("Program.cs", PROGRAM),
        ("DoorController.cs", controller.as_str()),
    ] {
        fs::write(source.join(name), text).unwrap();
    }
    let run = |args: &[&std::ffi::OsStr]| {
        let done = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
            .args(args)
            .env("CONV_LLM_URL", "http://127.0.0.1:9")
            .env(
                "CARGO_TARGET_DIR",
                Path::new(env!("CARGO_TARGET_TMPDIR")).join("output"),
            )
            .output()
            .unwrap();
        let mut said = String::from_utf8_lossy(&done.stdout).into_owned();
        said.push_str(&String::from_utf8_lossy(&done.stderr));
        said
    };
    let mut said = run(&[
        "convert".as_ref(),
        source.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--no-llm".as_ref(),
    ]);
    assert!(
        said.contains("Before you share this app: 2 secret(s) written into src"),
        "{said}"
    );
    said.push_str(&run(&["report".as_ref(), out.as_os_str()]));
    said.push_str(&run(&["status".as_ref(), out.as_os_str()]));

    let report = fs::read_to_string(out.join("REPORT.md")).unwrap();
    let section = report
        .split_once("## Before you share this app")
        .unwrap_or_else(|| panic!("{report}"))
        .1;
    let section = section.split("\n## ").next().unwrap();
    for wanted in [
        "`password`",
        "src/",
        "`DoorController.Open`",
        "`DoorController.cs` line",
        "compares",
        "#open-routes-check-these-against-the-original",
        "Not checked:",
    ] {
        assert!(section.contains(wanted), "{wanted}: {section}");
    }
    for secret in [PASSWORD, KEY] {
        assert!(!said.contains(secret), "{said}");
        let mut files = Vec::new();
        all(&out, &mut files);
        let mut in_src = false;
        for path in files {
            let inside = path.strip_prefix(&out).unwrap();
            let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            if inside.starts_with("src") {
                in_src |= text.contains(secret);
            } else if !inside.starts_with(".git") {
                assert!(!text.contains(secret), "{}", inside.display());
            }
        }
        assert!(in_src, "the program holds its values");
    }
}
