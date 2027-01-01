//! Stop works in the middle of a large file, not only between steps.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Ends the converter when the test ends, also when an assert fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One file of classes whose methods call each other: converting it takes
/// minutes, and stays under the limits of a file and of a type.
fn slow_project(source: &Path, classes: usize) {
    fs::create_dir_all(source).unwrap();
    fs::write(
        source.join("App.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />",
    )
    .unwrap();
    let methods: String = (0..2000)
        .map(|m| {
            format!(
                "public int M{m}(int a) {{ return M{}(a) + 1; }}\n",
                (m + 1) % 2000
            )
        })
        .collect();
    let body: String = (0..classes)
        .map(|c| format!("public class C{c}\n{{\n{methods}}}\n"))
        .collect();
    fs::write(source.join("Big.cs"), format!("namespace S;\n{body}")).unwrap();
}

/// Starts a conversion and returns once it is converting files.
fn converting(source: &Path, out: &Path) -> Running {
    let mut child = Running(
        Command::new(env!("CARGO_BIN_EXE_codeconverter"))
            .args(["convert", "--no-llm"])
            .arg(source)
            .arg("--out")
            .arg(out)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut said = BufReader::new(child.0.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("Converting files by rules") {
        line.clear();
        assert!(said.read_line(&mut line).unwrap() > 0, "it ended early");
    }
    // Keeps the pipe read, so that the run never waits on it.
    std::thread::spawn(move || said.read_to_end(&mut Vec::new()));
    // Well inside the long step.
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "the step is not long"
    );
    child
}

fn kill(signal: &str, child: &Running) {
    let sent = Command::new("/bin/kill")
        .args([signal, &child.0.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

fn ended_within(child: &mut Running, limit: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            return status.code();
        }
        assert!(start.elapsed() < limit, "still running after {limit:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stop_ends_a_run_in_the_middle_of_a_large_file() {
    for signal in ["-INT", "-TERM"] {
        let tmp = tempfile::tempdir().unwrap();
        let (source, out) = (tmp.path().join("App"), tmp.path().join("app-rs"));
        slow_project(&source, 3);
        let mut child = converting(&source, &out);

        kill(signal, &child);

        assert_eq!(ended_within(&mut child, Duration::from_secs(4)), Some(1));
        // Nothing that could pass for a finished output.
        for left in ["REPORT.md", "Cargo.toml", "src", ".converter/report.json"] {
            assert!(!out.join(left).exists(), "{signal}: {left} was written");
        }
        let status = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
            .arg("status")
            .arg(&out)
            .output()
            .unwrap();
        let status = String::from_utf8_lossy(&status.stdout);
        assert!(status.starts_with("Stopped"), "{status}");
    }
}

#[test]
fn a_second_signal_ends_the_program_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (source, out) = (tmp.path().join("App"), tmp.path().join("app-rs"));
    slow_project(&source, 3);
    let mut child = converting(&source, &out);

    // Held, so that both are there before the run can act on the first.
    for signal in ["-STOP", "-INT", "-TERM", "-CONT"] {
        kill(signal, &child);
    }

    assert_eq!(ended_within(&mut child, Duration::from_secs(2)), Some(130));
}

/// A run killed during its check must not stand beside the report of the run
/// before it.
#[test]
fn the_report_of_an_earlier_run_does_not_outlive_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (source, out) = (tmp.path().join("App"), tmp.path().join("app-rs"));
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("App.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />",
    )
    .unwrap();
    fs::write(
        source.join("Item.cs"),
        "namespace S;\npublic class Item { public int Twice(int a) { return a * 2; } }\n",
    )
    .unwrap();
    // A cargo that keeps what the report says while the check runs.
    let bin = tmp.path().join("bin");
    let seen = tmp.path().join("seen");
    fs::create_dir(&bin).unwrap();
    fs::write(
        bin.join("cargo"),
        format!(
            "#!/bin/sh\ncat '{}' > '{}' 2>/dev/null\nexit 1\n",
            out.join("REPORT.md").display(),
            seen.display()
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let convert = || {
        Command::new(env!("CARGO_BIN_EXE_codeconverter"))
            .args(["convert", "--no-llm"])
            .arg(&source)
            .arg("--out")
            .arg(&out)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap()
    };

    convert();
    let first = fs::read_to_string(out.join("REPORT.md")).unwrap();
    convert();

    let during = fs::read_to_string(&seen).unwrap();
    assert!(during.contains("has not finished"), "{during}\n{first}");
    let after = fs::read_to_string(out.join("REPORT.md")).unwrap();
    assert!(!after.contains("has not finished"), "{after}");
}
