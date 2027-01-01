//! The commands of the real binary (PLAN.md step 9) on the mini fixture.
//!
//! No test talks to Splash or Ollama: `CONV_LLM_URL` points at a dead port or
//! at a fake server. The checks build a real output project, so the first run
//! downloads its pinned crates.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use conv_core::model::{CheckOutcome, Report, Status, sha256_hex};

/// Nothing listens here.
const NO_MODEL: &str = "http://127.0.0.1:9";

fn mini() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/csharp/mini")
}

/// A copy of the mini fixture, so a mistake cannot touch the real one.
struct Folders {
    tmp: tempfile::TempDir,
    source: PathBuf,
    out: PathBuf,
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn folders() -> Folders {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("MiniShop");
    let out = tmp.path().join("minishop-rs");
    copy(&mini(), &source);
    Folders { tmp, source, out }
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            found.insert(path.clone(), sha256_hex(&fs::read(&path).unwrap()));
        }
    }
    found
}

fn app() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_codeconverter"));
    command
        .env("CONV_LLM_URL", NO_MODEL)
        .env_remove("CONV_LLM_MODEL")
        // One build folder for all output projects of the tests.
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("output"),
        );
    command
}

fn convert(folders: &Folders) -> Command {
    let mut command = app();
    command
        .arg("convert")
        .arg(&folders.source)
        .arg("--out")
        .arg(&folders.out);
    command
}

fn report(folders: &Folders) -> Report {
    let text = fs::read_to_string(folders.out.join(".converter/report.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn finished(output: &Output) -> i32 {
    let code = output.status.code().unwrap();
    assert!(
        code == 0 || code == 2,
        "exit {code}\n{}\n{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    code
}

#[test]
fn version_and_wrong_arguments() {
    let version = app().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(text(&version.stdout).contains(env!("CARGO_PKG_VERSION")));

    for arguments in [&[][..], &["--nope"], &["convert", "somewhere"]] {
        let output = app().args(arguments).output().unwrap();
        // Not 2: that means "done, with items to look at".
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
    }
}

#[test]
fn scan_counts_and_writes_nothing() {
    let folders = folders();
    let before = tree(folders.tmp.path());

    let output = app().arg("scan").arg(&folders.source).output().unwrap();

    assert!(output.status.success(), "{}", text(&output.stderr));
    let out = text(&output.stdout);
    assert!(out.contains("Source files to convert: 13"), "{out}");
    assert_eq!(tree(folders.tmp.path()), before);
}

#[test]
fn a_folder_that_cannot_be_converted_is_exit_1() {
    let folders = folders();
    let empty = folders.tmp.path().join("empty");
    fs::create_dir(&empty).unwrap();

    let output = app().arg("scan").arg(&empty).output().unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("not a project"));
}

#[test]
fn the_mini_project_converts_with_no_model_and_the_source_is_unchanged() {
    let folders = folders();
    let before = tree(&folders.source);

    let output = convert(&folders).output().unwrap();

    let code = finished(&output);
    assert_eq!(tree(&folders.source), before);
    let report = report(&folders);
    assert_eq!(report.check, Some(CheckOutcome::Passed), "{report:#?}");
    assert_eq!(i32::from(report.exit_code()), code);
    assert_eq!(report.files.len(), 13);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    for file in [
        "REPORT.md",
        "Cargo.toml",
        "src/main.rs",
        ".converter/name-map.json",
    ] {
        assert!(folders.out.join(file).is_file(), "{file}");
    }
    // Every written file is compiled.
    let all: Vec<String> = report
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    assert!(!all.iter().any(|m| m.contains("never compiled")), "{all:?}");
    let progress = text(&output.stderr);
    assert!(progress.contains("downloads public crates"), "{progress}");
    let summary = text(&output.stdout);
    assert!(summary.contains("REPORT.md"), "{summary}");
    assert!(
        summary.starts_with("Routes: 1 answers with real code, 0 waiting (501), 7 closed (501), 0 not there (404), 8 in total.")
            && summary
                .lines()
                .nth(1)
                .is_some_and(|l| l.starts_with("Open routes: check these against the original")),
        "{summary}"
    );
    // Every action is walked: only `ping` opens, the other seven stay closed.
    let opened: Vec<_> = report.routes.iter().filter(|r| r.open).collect();
    let opened: Vec<_> = opened.iter().map(|r| (&*r.verb, &*r.path)).collect();
    assert_eq!(
        opened,
        [("GET", "/api/Products/ping")],
        "{:?}",
        report.routes
    );

    let shown = app().arg("report").arg(&folders.out).output().unwrap();
    assert!(shown.status.success());
    assert_eq!(
        text(&shown.stdout),
        fs::read_to_string(folders.out.join("REPORT.md")).unwrap()
    );

    // `--no-llm` over the same folder is allowed.
    let again = convert(&folders).arg("--no-llm").output().unwrap();
    finished(&again);
    assert_eq!(self::report(&folders).llm_calls, Some(0));
}

/// Answers every request for a body with `todo!()`.
fn fake_model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    url
}

fn answer(stream: TcpStream) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    reader.read_exact(&mut vec![0; length]).unwrap();
    let (status, body) = if first.contains("/v1/models") {
        (200, r#"{"data":[{"id":"fake-model"}]}"#)
    } else if first.contains("/v1/chat/completions") {
        (
            200,
            r#"{"choices":[{"message":{"content":"{\"code\":\"todo!()\"}"},"finish_reason":"stop"}]}"#,
        )
    } else {
        (404, "no such route")
    };
    let _ = write!(
        reader.into_inner(),
        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

#[test]
fn a_second_run_reuses_the_cached_replies() {
    let folders = folders();
    let url = fake_model();

    finished(
        &convert(&folders)
            .env("CONV_LLM_URL", &url)
            .output()
            .unwrap(),
    );
    let first = report(&folders);
    finished(
        &convert(&folders)
            .env("CONV_LLM_URL", &url)
            .output()
            .unwrap(),
    );
    let second = report(&folders);

    let calls = first.llm_calls.unwrap();
    assert!(calls > 0, "the mini project has holes: {first:#?}");
    assert_eq!(first.llm_cached, Some(0));
    assert_eq!(second.llm_calls, Some(calls));
    // The first reply for each function comes from the cache. A retry after a
    // refused reply asks the model again, on purpose.
    assert!(second.llm_cached > Some(0), "{second:#?}");
}

/// A folder with a `cargo` that runs `script`.
fn fake_cargo(dir: &Path, script: &str) -> String {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    fs::write(&cargo, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

#[test]
fn a_missing_cargo_is_said_plainly() {
    let folders = folders();

    let output = convert(&folders)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();

    assert_eq!(finished(&output), 2);
    assert_eq!(report(&folders).check, Some(CheckOutcome::NotRun));
    let out = text(&output.stdout);
    assert!(out.contains("cargo") && out.contains("PATH"), "{out}");
}

/// A converter that does not outlive its test, also when an assert fails.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn ctrl_c_and_sigterm_stop_the_run_and_its_build() {
    for signal in ["-INT", "-TERM"] {
        let folders = folders();
        let pids = folders.tmp.path().join("pids");
        // Cargo and a child of it, like a compiler.
        let script = format!(
            "sleep 60 & echo \"$$ $!\" > '{0}.new'; mv '{0}.new' '{0}'; wait",
            pids.display()
        );
        let path = fake_cargo(folders.tmp.path(), &script);
        let mut child = Running(
            convert(&folders)
                .env("PATH", path)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let start = Instant::now();
        while !pids.is_file() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "no check started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        let sent = Command::new("/bin/kill")
            .args([signal, &child.0.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        let stopping = Instant::now();
        let status = loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                break status;
            }
            assert!(stopping.elapsed() < Duration::from_secs(10), "{signal}");
            std::thread::sleep(Duration::from_millis(20));
        };

        // The run ends by itself, not by the signal.
        assert_eq!(status.code(), Some(1), "{signal}");
        for pid in fs::read_to_string(&pids).unwrap().split_whitespace() {
            assert!(!alive(pid), "{signal}: {pid} is still running");
        }
        assert_eq!(report(&folders).check, Some(CheckOutcome::Cancelled));
        let markdown = fs::read_to_string(folders.out.join("REPORT.md")).unwrap();
        assert!(markdown.contains("cancelled"), "{markdown}");
    }
}

#[test]
fn schema_code_is_reported_as_not_needed_and_never_as_converted() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("Shop");
    let out = tmp.path().join("shop-rs");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("Shop.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />",
    )
    .unwrap();
    // A `protected override` method: the indexer and the plan have notes on it.
    fs::create_dir_all(source.join("Migrations")).unwrap();
    fs::write(
        source.join("Migrations/Init.cs"),
        "using Microsoft.EntityFrameworkCore.Migrations;\nnamespace Shop;\npublic partial class Init : Migration\n{\n    protected override void Up(MigrationBuilder migrationBuilder) { }\n}\n",
    )
    .unwrap();
    fs::write(
        source.join("Item.cs"),
        "#nullable enable\nnamespace Shop;\npublic class Item { public int Twice(int a) { return a * 2; } }\n",
    )
    .unwrap();
    let folders = Folders { tmp, source, out };

    let output = convert(&folders).arg("--no-llm").output().unwrap();

    finished(&output);
    let summary = text(&output.stdout);
    assert!(
        summary.contains("Converted 1, Please check 0, Left for you 0"),
        "{summary}"
    );
    assert!(
        summary.contains("Not needed: 1 (schema code, reclassified, not converted)"),
        "{summary}"
    );
    let report = report(&folders);
    let file = report
        .files
        .iter()
        .find(|f| f.path == "Migrations/Init.cs")
        .unwrap();
    assert_eq!(file.status, Status::NotNeeded, "{file:#?}");
}

fn status(out: &Path) -> Output {
    app().arg("status").arg(out).output().unwrap()
}

#[test]
fn status_of_a_finished_run_shows_the_rungs_and_says_which_were_not_measured() {
    let folders = folders();
    let none = status(&folders.out);
    assert_eq!(none.status.code(), Some(1));
    assert!(text(&none.stderr).contains("no run is recorded"));

    let run = convert(&folders).arg("--no-llm").output().unwrap();
    finished(&run);
    // Plain lines when the output is not a terminal.
    let live = text(&run.stderr);
    assert!(!live.contains('\u{1b}') && !live.contains('\r'), "{live}");
    assert!(live.contains("Reading the source files"), "{live}");
    assert!(live.contains("Converting files by rules"), "{live}");

    let shown = status(&folders.out);
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    let shown = text(&shown.stdout);
    let report = report(&folders);
    let counts = conv_core::report::counts(&report);
    let needed = counts.converted + counts.needs_review + counts.manual;
    assert!(shown.starts_with("Finished."), "{shown}");
    for line in [
        format!(" of {needed} functions"),
        "Starts: not measured".into(),
        "Route served by Rust: not measured".into(),
        "Proven same: not measured".into(),
        format!(
            "Converted {}, Please check {}, Left for you {}",
            counts.converted, counts.needs_review, counts.manual
        ),
    ] {
        assert!(shown.contains(&line), "{line} in {shown}");
    }
}

#[test]
fn status_tells_a_running_run_from_a_killed_one() {
    let folders = folders();
    let pids = folders.tmp.path().join("pids");
    let script = format!(
        "sleep 60 & echo \"$$ $!\" > '{0}.new'; mv '{0}.new' '{0}'; wait",
        pids.display()
    );
    let path = fake_cargo(folders.tmp.path(), &script);
    let mut child = Running(
        convert(&folders)
            .env("PATH", path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    while !pids.is_file() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "no check started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let running = text(&status(&folders.out).stdout);

    child.0.kill().unwrap();
    child.0.wait().unwrap();
    // The check the test started outlives the killed run.
    let left = fs::read_to_string(&pids).unwrap();
    let dead = text(&status(&folders.out).stdout);
    for pid in left.split_whitespace() {
        let _ = Command::new("/bin/kill").args(["-9", pid]).status();
    }

    assert!(running.starts_with("Running"), "{running}");
    assert!(
        running.contains("Building the new project to check it"),
        "{running}"
    );
    assert!(dead.starts_with("Stopped before it finished"), "{dead}");
    assert!(!dead.contains("Running"), "{dead}");
}

#[test]
fn status_lets_no_escape_code_from_the_folder_reach_the_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join(".converter")).unwrap();
    let line = serde_json::json!({
        "schema": 1, "stage": "new\u{1b}[31m", "state": "odd\u{1b}]0;x\u{7}",
        "item": "a\u{9b}2Jb\u{202e}", "counts": {"new\u{1b}": 1}
    });
    fs::write(
        tmp.path().join(".converter/progress.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();

    let shown = status(tmp.path());

    let shown = text(&shown.stdout);
    assert!(shown.contains("new"), "{shown:?}");
    assert!(
        !shown
            .chars()
            .any(|c| (c.is_control() && c != '\n') || c == '\u{202e}'),
        "{shown:?}"
    );
}

const SECRET: &str = "hunter2-not-for-any-file";

fn data(folders: &Folders) -> serde_json::Value {
    let page = fs::read_to_string(folders.out.join("analysis/graph.html")).unwrap();
    let (_, rest) = page.split_once("id=\"data\">").unwrap();
    serde_json::from_str(rest.split_once("</script>").unwrap().0).unwrap()
}

/// Every file below `dir`, as text.
fn contents(dir: &Path) -> String {
    tree(dir)
        .keys()
        .map(|path| String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned())
        .collect()
}

#[test]
fn analyze_reads_only_and_writes_the_same_three_files_every_time() {
    let folders = folders();
    fs::write(
        folders.source.join("appsettings.json"),
        format!("{{\"Jwt\":{{\"Key\":\"{SECRET}\"}}}}"),
    )
    .unwrap();
    let before = tree(&folders.source);
    let analyze = || {
        app()
            .arg("analyze")
            .arg(&folders.source)
            .arg("--out")
            .arg(&folders.out)
            // No build tool and no other program can start.
            .env("PATH", "")
            .output()
            .unwrap()
    };

    let output = analyze();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("analysis/graph.html"));
    assert_eq!(tree(&folders.source), before);
    let written = tree(&folders.out);
    let names: Vec<String> = written
        .keys()
        .map(|p| {
            p.strip_prefix(folders.out.canonicalize().unwrap())
                .unwrap_or(p)
        })
        .map(|p| p.display().to_string())
        .collect();
    for name in [
        "analysis/graph.html",
        "analysis/ANALYSIS.md",
        ".converter/graph.json",
    ] {
        assert!(names.iter().any(|n| n.ends_with(name)), "{name}: {names:?}");
    }
    assert_eq!(names.len(), 4, "with written.log: {names:?}");
    let all = contents(&folders.out);
    assert!(all.contains("Jwt:Key") && !all.contains(SECRET));
    assert!(!data(&folders)["routes"].as_array().unwrap().is_empty());

    assert_eq!(analyze().status.code(), Some(0));
    let mut again = tree(&folders.out);
    let mut written = written;
    for found in [&mut again, &mut written] {
        found.retain(|p, _| !p.ends_with("written.log"));
    }
    assert_eq!(again, written);

    // The folder then takes a conversion.
    finished(&convert(&folders).arg("--no-llm").output().unwrap());
    let page = fs::read_to_string(folders.out.join("analysis/graph.html")).unwrap();
    assert!(page.contains("\":\"manual\""), "coloured");
    // Analysing again keeps the colours of that run.
    assert_eq!(analyze().status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(folders.out.join("analysis/graph.html")).unwrap(),
        page
    );
}

#[test]
fn analyze_refuses_a_folder_it_did_not_make() {
    let folders = folders();
    fs::create_dir(&folders.out).unwrap();
    fs::write(folders.out.join("mine.txt"), "x").unwrap();

    let output = app()
        .arg("analyze")
        .arg(&folders.source)
        .arg("--out")
        .arg(&folders.out)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(tree(&folders.out).len(), 1);
}

#[test]
fn a_generated_project_of_500_files_is_30_boxes_or_fewer_and_quick() {
    let folders = folders();
    fs::remove_dir_all(&folders.source).unwrap();
    for i in 0..500 {
        let area = format!("Area{}", i % 40);
        let dir = folders.source.join("src/Big").join(&area);
        fs::create_dir_all(&dir).unwrap();
        let next = (i + 41) % 500;
        fs::write(
            dir.join(format!("Service{i}.cs")),
            format!(
                "namespace Big.{area};\n\npublic class Service{i}\n{{\n    \
                 public int Run(int n) {{ return n + 1; }}\n    \
                 public int Twice(int n) {{ return Run(Run(n)); }}\n    \
                 public int Other(Big.Area{}.Service{next} s) {{ return s.Run(1); }}\n}}\n",
                next % 40
            ),
        )
        .unwrap();
    }
    fs::write(
        folders.source.join("src/Big/Big.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>\n",
    )
    .unwrap();
    let start = Instant::now();

    let output = app()
        .arg("analyze")
        .arg(&folders.source)
        .arg("--out")
        .arg(&folders.out)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let took = start.elapsed();
    let data = data(&folders);
    let boxes = data["boxes"].as_array().unwrap();
    let size = fs::metadata(folders.out.join("analysis/graph.html"))
        .unwrap()
        .len();
    println!(
        "500 files: {} boxes, {took:?}, page {size} bytes",
        boxes.len()
    );
    assert!(boxes.len() <= 30, "{}", boxes.len());
    assert_eq!(data["fns"].as_array().unwrap().len(), 1500);
    // A debug build; a release build takes far less.
    assert!(took < Duration::from_secs(60), "{took:?}");
}

#[test]
fn all_19_routes_of_the_sample_are_listed_with_handler_and_tables() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cache/aspnetcore-realworld-example-app");
    if !sample.is_dir() {
        eprintln!("skipped: the sample is not in fixtures/cache");
        return;
    }
    let folders = folders();

    let output = app()
        .arg("analyze")
        .arg(&sample)
        .arg("--out")
        .arg(&folders.out)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let data = data(&folders);
    let routes = data["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 19);
    let entries = |key: &str| data[key].as_array().unwrap().len();
    // One raw SQL text and the two Swagger route sets.
    assert_eq!((entries("unread"), entries("left_out")), (3, 25));
    let said = text(&output.stdout);
    assert!(said.contains("Could not be read: 3."), "{said}");
    assert!(said.contains("Left out on purpose: 25."), "{said}");
    let count = |v: &serde_json::Value| v.as_array().unwrap().len();
    for route in routes {
        assert!(count(&route["handlers"]) > 0, "{route}");
        assert!(
            count(&route["reads"]) + count(&route["writes"]) > 0,
            "{route}"
        );
    }
    assert!(data["boxes"].as_array().unwrap().len() <= 30);
    let report = fs::read_to_string(folders.out.join("analysis/ANALYSIS.md")).unwrap();
    let rows = report
        .split_once("## Routes")
        .unwrap()
        .1
        .split_once("## Data stores")
        .unwrap()
        .0
        .lines()
        .filter(|l| l.starts_with("| `"))
        .count();
    assert_eq!(rows, 19);
    assert!(report.contains("may miss a part at the start"));
}

#[test]
fn a_file_that_cannot_be_read_is_an_unknown_and_a_test_project_is_not() {
    let folders = folders();
    std::os::unix::fs::symlink("nowhere", folders.source.join("Linked.cs")).unwrap();
    let tests = folders.source.join("Shop.Tests");
    fs::create_dir(&tests).unwrap();
    fs::write(
        tests.join("Shop.Tests.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup>\
         <PackageReference Include=\"Microsoft.NET.Test.Sdk\" Version=\"17.0.0\" />\
         </ItemGroup></Project>\n",
    )
    .unwrap();
    fs::write(tests.join("CartTests.cs"), "public class CartTests {}\n").unwrap();
    let listed = |key: &str| data(&folders)[key].to_string();

    for command in ["analyze", "convert"] {
        let mut run = app();
        run.arg(command)
            .arg(&folders.source)
            .arg("--out")
            .arg(&folders.out);
        if command == "convert" {
            run.arg("--no-llm");
        }
        let output = run.output().unwrap();

        assert_ne!(output.status.code(), Some(1), "{}", text(&output.stderr));
        assert!(listed("unread").contains("Linked.cs"), "{command}");
        assert!(!listed("unread").contains("CartTests.cs"), "{command}");
        assert!(listed("left_out").contains("CartTests.cs"), "{command}");
    }
}
