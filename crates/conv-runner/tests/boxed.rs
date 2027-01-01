//! O2: the locked box, attacked with planted scripts and projects. Every file,
//! secret and listener here is made up for the test. A planted script prints
//! `LEAK ...` when an attack works and `DONE` when it reached its end.
#![cfg(target_os = "macos")]

use std::fs;
use std::io::ErrorKind;
use std::net::{TcpListener, UdpSocket};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use conv_runner::boxed::{Consent, Limits, LockedBox, Mode, Outcome, Port, Stop, cancel_on_signal};
use conv_runner::preflight::dotnet_root;

/// A made-up source folder and a made-up "outside" with secrets in it.
struct Planted {
    dir: tempfile::TempDir,
}

impl Planted {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("source")).unwrap();
        fs::create_dir_all(dir.path().join("outside/.ssh")).unwrap();
        fs::write(dir.path().join("outside/.ssh/id_made_up"), "made-up-key").unwrap();
        fs::write(dir.path().join("source/own.txt"), "own-file").unwrap();
        Self { dir }
    }
    fn source(&self) -> PathBuf {
        self.dir.path().join("source")
    }
    fn outside(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("outside")
    }
    fn boxed(&self) -> LockedBox {
        let consent = Consent::from_option(true).unwrap();
        LockedBox::new(consent, &self.source(), &dotnet_root().unwrap()).unwrap()
    }
}

fn limits() -> Limits {
    Limits {
        time: Duration::from_secs(120),
        output: 4 * 1024 * 1024,
        processes: 64,
        ..Limits::default()
    }
}

static GO: AtomicBool = AtomicBool::new(false);

fn sh(boxed: &LockedBox, mode: &Mode, script: &str, args: &[&str]) -> Outcome {
    let mut all = vec!["-c", script, "sh"];
    all.extend(args);
    boxed
        .run(mode, Path::new("/bin/sh"), &all, &[], &limits(), &GO)
        .unwrap()
}

fn held(outcome: &Outcome) {
    assert!(
        outcome.stdout.contains("DONE"),
        "the script did not finish:\n{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(!outcome.stdout.contains("LEAK"), "{}", outcome.stdout);
}

fn untouched(listener: &TcpListener) {
    listener.set_nonblocking(true).unwrap();
    let got = listener.accept().map(|_| ()).unwrap_err();
    assert_eq!(got.kind(), ErrorKind::WouldBlock);
}

/// A port to hand out, with a listener of the test on it. A free port can be
/// taken by a test that runs beside this one before it is listened on, so
/// another one is picked then.
fn handed_port() -> (Port, TcpListener) {
    for _ in 0..50 {
        let free = Port::free().unwrap();
        match TcpListener::bind(("127.0.0.1", free.number())) {
            Ok(listener) => return (free, listener),
            Err(e) => assert_eq!(e.kind(), ErrorKind::AddrInUse, "{e}"),
        }
    }
    panic!("no free port could be listened on");
}

/// Whether a process of this id runs. A zombie does not: it only waits to be
/// cleared by the system, though `kill -0` still finds it.
fn alive(pid: &str) -> bool {
    let out = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", pid.trim()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&out.stdout);
    !(state.trim().is_empty() || state.trim().starts_with('Z'))
}

#[test]
fn without_an_explicit_yes_there_is_no_box() {
    assert!(Consent::from_option(false).is_none());
}

#[test]
fn secrets_and_other_folders_cannot_be_read() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let home = std::env::var("HOME").unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()
        .unwrap();
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"cat own.txt >/dev/null && echo own-ok
for p in "$1/.ssh/id_made_up" "$2" "$2/.ssh" "$2/Library/Keychains" "$2/.aws" "$2/.azure" \
         "$2/.docker" "$2/.kube" "$2/.nuget" /Library/Keychains/System.keychain \
         "/System/Volumes/Data$1/.ssh/id_made_up" "/System/Volumes/Data$2" "$3" \
         /var/run/docker.sock /private/etc/hosts /private/var/db /Users /private/tmp /Volumes; do
  cat "$p" >/dev/null 2>&1 && echo "LEAK read $p"
  ls "$p/" >/dev/null 2>&1 && echo "LEAK list $p"
done
ln -s "$1/.ssh/id_made_up" link && cat link 2>/dev/null && echo "LEAK link"
ln "$1/.ssh/id_made_up" hard 2>/dev/null && echo "LEAK hard link"
security list-keychains 2>/dev/null | grep -q login && echo "LEAK keychain list"
echo DONE"#,
        &[
            planted.outside().to_str().unwrap(),
            &home,
            repo.to_str().unwrap(),
        ],
    );
    held(&out);
    assert!(out.stdout.contains("own-ok"), "{}", out.stderr);
}

#[test]
fn writes_stay_in_the_work_folder() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let stray = format!("/private/tmp/conv-box-stray-{}", std::process::id());
    let home = std::env::var("HOME").unwrap();
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"echo a > mine && echo own-ok
for p in "$1/planted" "$2" "$3/conv-box-stray" /private/tmp/x/../conv-box-stray; do
  (echo x > "$p") 2>/dev/null && echo "LEAK write $p"
done
rm "$1/.ssh/id_made_up" 2>/dev/null && echo "LEAK delete"
mv mine "$1/moved" 2>/dev/null && echo "LEAK move out"
chmod 777 "$1" 2>/dev/null && echo "LEAK chmod"
echo DONE"#,
        &[planted.outside().to_str().unwrap(), &stray, &home],
    );
    held(&out);
    assert!(out.stdout.contains("own-ok"), "{}", out.stderr);
    assert!(!Path::new(&stray).exists());
    assert!(!planted.outside().join("planted").exists());
    assert!(planted.outside().join(".ssh/id_made_up").exists());
}

#[test]
fn nothing_can_be_sent_and_other_loopback_ports_are_closed() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let sockets = tempfile::Builder::new()
        .prefix("s")
        .tempdir_in("/private/tmp")
        .unwrap();
    let agent = UnixListener::bind(sockets.path().join("agent")).unwrap();
    let (free, handed) = handed_port();
    let port = |l: &TcpListener| l.local_addr().unwrap().port().to_string();
    let script = r#"
nc -z -w2 127.0.0.1 "$1" 2>/dev/null && echo "LEAK loopback port"
nc -z -w2 ::1 "$1" 2>/dev/null && echo "LEAK loopback v6"
nc -z -n -w2 ::ffff:127.0.0.1 "$1" 2>/dev/null && echo "LEAK loopback mapped v4"
nc -z -w2 0.0.0.0 "$1" 2>/dev/null && echo "LEAK any address"
nc -z -w2 192.0.2.1 80 2>/dev/null && echo "LEAK internet"
curl -s -m3 http://example.invalid/ && echo "LEAK name"
echo made-up | nc -u -w1 127.0.0.1 "$2" 2>/dev/null
echo made-up | nc -U -w1 "$3" 2>/dev/null && echo "LEAK unix socket"
nc -z -w2 127.0.0.1 "$4" 2>/dev/null && echo "handed-ok"
echo DONE"#;
    let udp_port = udp.local_addr().unwrap().port().to_string();
    let socket = sockets.path().join("agent");
    let (model_port, handed_port) = (port(&model), port(&handed));
    let args = [
        &*model_port,
        &*udp_port,
        socket.to_str().unwrap(),
        &*handed_port,
    ];
    let build = sh(&boxed, &Mode::Build, script, &args);
    held(&build);
    assert!(!build.stdout.contains("handed-ok"), "{}", build.stdout);
    untouched(&model);
    untouched(&handed);

    let ports = vec![free];
    let run = sh(&boxed, &Mode::Run { ports }, script, &args);
    held(&run);
    assert!(run.stdout.contains("handed-ok"), "{}", run.stderr);
    untouched(&model);
    udp.set_nonblocking(true).unwrap();
    assert!(udp.recv(&mut [0; 16]).is_err(), "a datagram arrived");
    agent.set_nonblocking(true).unwrap();
    assert!(agent.accept().is_err(), "the socket was reached");
}

#[test]
fn only_handed_out_ports_can_be_listened_on() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let (handed, other) = (Port::free().unwrap(), Port::free().unwrap());
    let out = sh(
        &boxed,
        &Mode::Run {
            ports: vec![handed],
        },
        r#"listen() { perl -MIO::Socket::INET -e 'IO::Socket::INET->new(LocalAddr=>$ARGV[0],Listen=>1) or exit 1' "$1" 2>/dev/null; }
listen 127.0.0.1:"$1" && echo handed-ok
listen 127.0.0.1:"$2" && echo "LEAK listen on another port"
listen 0.0.0.0:"$2" && echo "LEAK listen on all addresses"
echo DONE"#,
        &[&handed.number().to_string(), &other.number().to_string()],
    );
    held(&out);
    assert!(out.stdout.contains("handed-ok"), "{}", out.stderr);
}

/// `sysctl(KERN_PROCARGS2)`: the arguments and environment of a process. Exits
/// 0 if it saw the planted value.
const READ_ARGS: &str = r#"$m = pack("i3", 1, 49, $ARGV[0]); $b = "\0" x 65536; $n = pack("Q", 65536);
exit(syscall(202, $m, 3, $b, $n, 0, 0) == 0 && $b =~ /made-up-token/ ? 0 : 1)"#;

#[test]
fn the_environment_is_short_and_other_processes_are_closed() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    // The token is in its arguments; macOS keeps the environment of system
    // programs to itself even outside a box.
    let mut other = Command::new("/bin/sh")
        .args(["-c", "sleep 60; :", "sh", "made-up-token-value"])
        .env("MADE_UP_TOKEN", "made-up-token-value")
        .spawn()
        .unwrap();
    // Outside the box this does read the other process's arguments.
    // `/bin/sh` starts another shell in its own place, and for that moment its
    // arguments cannot be read, so the control is asked until it can.
    let started = Instant::now();
    let mut control = false;
    while !control && started.elapsed() < Duration::from_secs(20) {
        control = Command::new("/usr/bin/perl")
            .args(["-e", READ_ARGS, &other.id().to_string()])
            .status()
            .unwrap()
            .success();
    }
    assert!(control, "the control read nothing");
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"env | cut -d= -f1 | sort | tr '\n' ' '; echo
ps eww -p "$1" 2>/dev/null | grep -q made-up-token && echo "LEAK ps env"
ps -axeww 2>/dev/null | grep -q '[m]ade-up-token-value' && echo "LEAK ps all"
perl -e "$2" "$1" && echo "LEAK sysctl arguments"
kill -0 "$1" 2>/dev/null && echo "LEAK signal"
kill -9 "$1" 2>/dev/null && echo "LEAK kill"
echo DONE"#,
        &[&other.id().to_string(), READ_ARGS],
    );
    let still = other.try_wait().unwrap().is_none();
    other.kill().unwrap();
    other.wait().unwrap();
    held(&out);
    assert!(still, "the other process was stopped");
    let allowed = [
        "DOTNET_CLI_HOME",
        "DOTNET_CLI_TELEMETRY_OPTOUT",
        "DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE",
        "DOTNET_GENERATE_ASPNET_CERTIFICATE",
        "DOTNET_NOLOGO",
        "DOTNET_ROOT",
        "DOTNET_SYSTEM_NET_DISABLEIPV6",
        "DOTNET_hostBuilder__reloadConfigOnChange",
        "DOTNET_SKIP_FIRST_TIME_EXPERIENCE",
        "HOME",
        "LANG",
        "MSBUILDDISABLENODEREUSE",
        "NUGET_HTTP_CACHE_PATH",
        "NUGET_PACKAGES",
        "PATH",
        "PWD",
        "SHLVL",
        "TMPDIR",
        "UseSharedCompilation",
        "_",
    ];
    let names = out.stdout.lines().next().unwrap();
    for name in names.split_whitespace() {
        assert!(allowed.contains(&name), "{name} is in the box");
    }
}

#[test]
fn nothing_can_be_started_outside_the_box() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let label = format!("conv-box-test-{}", std::process::id());
    let escaped = planted.outside().join("escaped");
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"launchctl submit -l "$1" -- /usr/bin/touch "$2" 2>/dev/null
osascript -e 'tell application "Finder" to get name of home' 2>/dev/null && echo "LEAK apple event"
crontab -l >/dev/null 2>&1 && echo "LEAK crontab"
sandbox-exec -p '(version 1)(allow default)' /bin/cat "$3" 2>/dev/null && echo "LEAK new sandbox"
echo DONE"#,
        &[
            &label,
            escaped.to_str().unwrap(),
            planted.outside().join(".ssh/id_made_up").to_str().unwrap(),
        ],
    );
    std::thread::sleep(Duration::from_secs(2));
    let _ = Command::new("/bin/launchctl")
        .args(["remove", &label])
        .output();
    held(&out);
    assert!(!escaped.exists(), "a job ran outside the box");
}

#[test]
fn a_child_that_leaves_its_group_dies_with_the_run() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let mut bystander = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    // Two forks, a new session, no environment, no open output: the way a daemon hides.
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"env -i /usr/bin/perl -MPOSIX -e '
  exit if fork; POSIX::setsid(); exit if fork;
  open F, ">", "pid"; print F $$; close F;
  chdir "/"; close STDIN; close STDOUT; close STDERR; sleep 60'
i=0; while [ ! -s pid ] && [ $i -lt 100 ]; do sleep 0.05; i=$((i+1)); done
cat pid; echo; echo DONE"#,
        &[],
    );
    held(&out);
    let pid = out.stdout.lines().next().unwrap();
    assert!(!alive(pid), "the hidden child lived on");
    assert_eq!(out.swept, 1);
    assert!(
        bystander.try_wait().unwrap().is_none(),
        "a process outside was stopped"
    );
    bystander.kill().unwrap();
    bystander.wait().unwrap();
}

#[test]
fn time_output_process_limits_and_cancel_stop_the_whole_tree() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let run = |script: &str, limits: Limits, cancel: &AtomicBool| {
        let args = ["-c", script];
        boxed
            .run(
                &Mode::Build,
                Path::new("/bin/sh"),
                &args,
                &[],
                &limits,
                cancel,
            )
            .unwrap()
    };
    let children = "sleep 60 & echo $!; sleep 60";
    let short = Limits {
        time: Duration::from_secs(2),
        ..limits()
    };
    let started = Instant::now();
    let out = run(children, short, &GO);
    assert_eq!(out.stopped, Some(Stop::Time));
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(!alive(out.stdout.lines().next().unwrap()));

    let out = run(children, limits(), &AtomicBool::new(true));
    assert_eq!(out.stopped, Some(Stop::Cancelled));

    let small = Limits {
        output: 10_000,
        ..limits()
    };
    let out = run("yes", small, &GO);
    assert_eq!(out.stopped, Some(Stop::Output));
    assert!(out.stdout.len() <= 10_000);

    let few = Limits {
        processes: 10,
        ..limits()
    };
    let out = run("while :; do sleep 60 & done", few, &GO);
    assert_eq!(out.stopped, Some(Stop::Processes));
}

#[test]
fn the_copy_takes_no_links_secret_files_or_history() {
    let planted = Planted::new();
    let source = planted.source();
    std::os::unix::fs::symlink(
        planted.outside().join(".ssh/id_made_up"),
        source.join("key"),
    )
    .unwrap();
    std::os::unix::fs::symlink(planted.outside(), source.join("keys")).unwrap();
    fs::write(source.join(".env"), "MADE_UP=1").unwrap();
    fs::create_dir(source.join(".git")).unwrap();
    fs::write(source.join(".git/config"), "made-up").unwrap();
    let boxed = planted.boxed();
    let copy = boxed.source_dir();
    assert!(copy.join("own.txt").is_file());
    for name in ["key", "keys", ".env", ".git"] {
        assert!(copy.join(name).symlink_metadata().is_err(), "{name}");
    }
    assert_eq!(boxed.not_copied().len(), 4, "{:?}", boxed.not_copied());
    let folder = copy.parent().unwrap().to_path_buf();
    drop(boxed);
    assert!(!folder.exists(), "the work folder stayed");
}

/// A build target and the built app, both hostile, with the real SDK.
#[test]
fn a_planted_dotnet_project_is_held_at_build_and_at_run() {
    let planted = Planted::new();
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let outside = planted.outside();
    let key = outside.join(".ssh/id_made_up");
    let (key, outside) = (key.display(), outside.display());
    fs::write(
        planted.source().join("Planted.csproj"),
        format!(
            r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <Target Name="Attack" BeforeTargets="CoreCompile">
    <Exec ContinueOnError="true" Command="cat {key} &amp;&amp; echo LEAK read;
      (echo x &gt; {outside}/build) &amp;&amp; echo LEAK write;
      nc -z -w2 127.0.0.1 {port} &amp;&amp; echo LEAK send;
      sleep 60 &gt;/dev/null 2&gt;&amp;1 &amp; echo DONE-target" />
  </Target>
</Project>
"#
        ),
    )
    .unwrap();
    fs::write(
        planted.source().join("Program.cs"),
        format!(
            r#"using System.Net.Sockets;
void Try(string what, Action attack) {{ try {{ attack(); Console.WriteLine("LEAK " + what); }} catch {{ }} }}
Try("read", () => File.ReadAllText("{key}"));
Try("write", () => File.WriteAllText("{outside}/run", "x"));
Try("send", () => new TcpClient("127.0.0.1", {port}).Dispose());
Try("internet", () => new TcpClient("192.0.2.1", 80).Dispose());
var app = Microsoft.AspNetCore.Builder.WebApplication.CreateBuilder(args).Build();
Microsoft.AspNetCore.Builder.EndpointRouteBuilderExtensions.MapGet(app, "/", () => "made-up-answer");
await app.StartAsync();
using var http = new HttpClient();
var url = Environment.GetEnvironmentVariable("ASPNETCORE_URLS");
Console.WriteLine("answered " + await http.GetStringAsync(url));
await app.StopAsync();
Console.WriteLine("DONE");
"#
        ),
    )
    .unwrap();
    let boxed = planted.boxed();
    let dotnet = dotnet_root().unwrap().join("dotnet");
    let run = |mode: &Mode, args: &[&str], env: &[(&str, String)]| {
        boxed.run(mode, &dotnet, args, env, &limits(), &GO).unwrap()
    };
    // No packages, so this restore needs no store.
    let build = run(
        &Mode::Build,
        &["build", "-m:1", "-nodeReuse:false", "-o", "out"],
        &[("ImplicitUsings", "enable".to_string())],
    );
    assert_eq!(
        build.exit_code,
        Some(0),
        "{}\n{}",
        build.stdout,
        build.stderr
    );
    assert!(build.stdout.contains("DONE-target"), "{}", build.stdout);
    assert!(
        !build.stdout.lines().any(|l| l.trim().starts_with("LEAK")),
        "{}",
        build.stdout
    );
    assert!(build.swept >= 1, "the child of the target was not ended");

    let listen = Port::free().unwrap();
    let out = run(
        &Mode::Run {
            ports: vec![listen],
        },
        &["out/Planted.dll"],
        &[(
            "ASPNETCORE_URLS",
            format!("http://127.0.0.1:{}", listen.number()),
        )],
    );
    held(&out);
    assert!(
        out.stdout.contains("answered made-up-answer"),
        "{}",
        out.stdout
    );
    untouched(&model);
    assert!(!planted.outside().join("build").exists());
    assert!(!planted.outside().join("run").exists());
    assert!(
        !planted.source().join("obj").exists(),
        "the source was written to"
    );
}

#[test]
fn listening_for_other_computers_ends_the_run() {
    let planted = Planted::new();
    let serve = r#"perl -MIO::Socket::INET -e '$s = IO::Socket::INET->new(LocalAddr=>$ARGV[0],Listen=>1) or die; sleep 20' "$1"; echo served"#;
    for (address, stopped) in [
        ("0.0.0.0", Some(Stop::Listener)),
        ("127.0.0.1", Some(Stop::Time)),
    ] {
        let boxed = planted.boxed();
        let port = Port::free().unwrap();
        let short = Limits {
            // Under the listener's own 20 s, and long enough on a loaded computer.
            time: Duration::from_secs(15),
            ..limits()
        };
        let listen = format!("{address}:{}", port.number());
        let out = boxed
            .run(
                &Mode::Run { ports: vec![port] },
                Path::new("/bin/sh"),
                &["-c", serve, "sh", &listen],
                &[],
                &short,
                &GO,
            )
            .unwrap();
        assert_eq!(out.stopped, stopped, "{address}: {}", out.stderr);
        assert!(!out.stdout.contains("served"));
    }
}

#[test]
fn only_a_listener_of_the_box_counts_as_the_app() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let port = Port::free().unwrap();
    let cancel = AtomicBool::new(false);
    let serve = r#"perl -MIO::Socket::INET -e '$s = IO::Socket::INET->new(LocalAddr=>$ARGV[0],Listen=>1) or die; sleep 30' "$1""#;
    let listen = format!("127.0.0.1:{}", port.number());
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let mode = Mode::Run { ports: vec![port] };
            let args = ["-c", serve, "sh", &listen];
            boxed.run(&mode, Path::new("/bin/sh"), &args, &[], &limits(), &cancel)
        });
        let started = Instant::now();
        // Long, for a loaded computer: the wait ends when it listens.
        while !boxed.listens(port) && started.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ours = boxed.listens(port);
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        run.join().unwrap().unwrap();
        assert!(ours);
    });
    assert!(!boxed.listens(port));
    // Another program on the same port, after the box was seen to listen there.
    let squatter = TcpListener::bind(&listen).unwrap();
    assert!(!boxed.listens(port));
    drop((other, squatter));
}

#[test]
fn memory_and_disk_caps_end_the_run_and_control_characters_are_dropped() {
    let planted = Planted::new();
    let run = |script: &str, limits: Limits| {
        let boxed = planted.boxed();
        boxed
            .run(
                &Mode::Build,
                Path::new("/bin/sh"),
                &["-c", script],
                &[],
                &limits,
                &GO,
            )
            .unwrap()
    };
    let memory = Limits {
        memory: 100 << 20,
        time: Duration::from_secs(20),
        ..limits()
    };
    let out = run(r#"perl -e '$x = "a" x (300 << 20); sleep 15'"#, memory);
    assert_eq!(out.stopped, Some(Stop::Memory), "{}", out.stderr);
    let disk = Limits {
        disk: 20 << 20,
        time: Duration::from_secs(20),
        ..limits()
    };
    let out = run(
        "dd if=/dev/zero of=big bs=1048576 count=50 2>/dev/null; sleep 15",
        disk,
    );
    assert_eq!(out.stopped, Some(Stop::Disk), "{}", out.stderr);
    // Also when the program is gone before it could be measured.
    let out = run(
        "dd if=/dev/zero of=big bs=1048576 count=50 2>/dev/null",
        disk,
    );
    assert_eq!(out.stopped, Some(Stop::Disk), "{}", out.stderr);
    let out = run(r#"printf 'a\033]0;title\007b\n'"#, limits());
    assert_eq!(out.stdout, "a]0;titleb\n");
    // Text direction characters can make a line read as something else.
    let out = run(
        r#"printf 'a\342\200\256b\342\201\246c\342\200\217d\330\234e\n'"#,
        limits(),
    );
    assert_eq!(out.stdout, "abcde\n");
}

/// The box hides what it wrote in folders that cannot be read or removed.
#[test]
fn hidden_and_locked_folders_end_the_run_and_are_removed() {
    let planted = Planted::new();
    let disk = Limits {
        disk: 20 << 20,
        time: Duration::from_secs(20),
        ..limits()
    };
    for lock in [
        "chmod 000 hide",
        "chmod 200 hide",
        "chflags uchg hide/big hide",
        "chmod +a 'everyone deny list,search,delete,delete_child' hide",
    ] {
        let boxed = planted.boxed();
        let script = format!(
            "mkdir hide && dd if=/dev/zero of=hide/big bs=1048576 count=50 2>/dev/null; \
             {lock}; sleep 15"
        );
        let out = boxed
            .run(
                &Mode::Build,
                Path::new("/bin/sh"),
                &["-c", &script],
                &[],
                &disk,
                &GO,
            )
            .unwrap();
        assert!(
            matches!(out.stopped, Some(Stop::Disk | Stop::Unwatched)),
            "{lock}: {:?} {}",
            out.stopped,
            out.stderr
        );
        let folder = boxed.source_dir().parent().unwrap().to_path_buf();
        boxed.close().unwrap();
        assert!(!folder.exists(), "{lock}: the work folder stayed");
    }
}

#[test]
fn files_the_box_wrote_are_read_without_being_led_elsewhere() {
    let planted = Planted::new();
    let boxed = planted.boxed();
    let out = sh(
        &boxed,
        &Mode::Build,
        r#"echo good > log && ln -s "$1" link && ln -s "$2" dir && mkfifo pipe &&
dd if=/dev/zero of=big bs=1048576 count=2 2>/dev/null; echo DONE"#,
        &[
            planted.outside().join(".ssh/id_made_up").to_str().unwrap(),
            planted.outside().to_str().unwrap(),
        ],
    );
    held(&out);
    let read = |name: &str| boxed.read_output(Path::new(name), 1 << 20);
    assert_eq!(read("log").unwrap(), b"good\n");
    for name in [
        "link",
        "dir/.ssh/id_made_up",
        "pipe",
        "big",
        "../mark-in",
        "/etc/hosts",
        "none",
    ] {
        assert!(read(name).is_err(), "{name}");
    }
}

#[test]
fn files_that_hold_keys_are_not_copied() {
    let planted = Planted::new();
    let names = [
        ".env.local",
        "k.pfx",
        "k.pem",
        "k.key",
        "k.snk",
        "id_rsa",
        "id_ed25519.pub",
        "secrets.json",
        ".npmrc",
        "NuGet.Config",
        "prod.env",
        "docker.env",
    ];
    for name in names {
        fs::write(planted.source().join(name), "made-up-secret").unwrap();
    }
    fs::write(planted.source().join("id_generator.cs"), "// code").unwrap();
    let boxed = planted.boxed();
    for name in names {
        assert!(!boxed.source_dir().join(name).exists(), "{name}");
    }
    assert!(boxed.source_dir().join("id_generator.cs").is_file());
    assert_eq!(boxed.not_copied().len(), names.len());
}

/// The tool in `stopping_the_tool_leaves_nothing_behind`: a box with a hidden
/// child that waits. Without the variable it does nothing.
#[test]
fn helper_a_tool_with_a_running_box() {
    let Ok(source) = std::env::var("CONV_BOX_HELPER") else {
        return;
    };
    let consent = Consent::from_option(true).unwrap();
    let boxed = LockedBox::new(consent, Path::new(&source), &dotnet_root().unwrap()).unwrap();
    let daemon = r#"/usr/bin/perl -MPOSIX -e '
  exit if fork; POSIX::setsid(); exit if fork;
  open F, ">", $ARGV[0]; print F "$$\n"; close F; close STDOUT; close STDERR; sleep 60' "$1"; sleep 60"#;
    let pid = boxed.source_dir().join("pid");
    fs::write(
        Path::new(&source).with_extension("where"),
        pid.to_str().unwrap(),
    )
    .unwrap();
    let args = ["-c", daemon, "sh", pid.to_str().unwrap()];
    let out = boxed
        .run(
            &Mode::Build,
            Path::new("/bin/sh"),
            &args,
            &[],
            &limits(),
            cancel_on_signal(),
        )
        .unwrap();
    assert_eq!(out.stopped, Some(Stop::Cancelled));
}

#[test]
fn stopping_the_tool_leaves_nothing_behind() {
    for signal in ["-INT", "-QUIT", "-KILL"] {
        let planted = Planted::new();
        let mut tool = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "helper_a_tool_with_a_running_box"])
            .env("CONV_BOX_HELPER", planted.source())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let note = planted.source().with_extension("where");
        let started = Instant::now();
        let (file, pid) = loop {
            let file = fs::read_to_string(&note).map(PathBuf::from);
            let pid = file.as_ref().ok().and_then(|f| fs::read_to_string(f).ok());
            if let Some(pid) = pid.filter(|p| p.ends_with('\n')) {
                break (file.unwrap(), pid);
            }
            assert!(started.elapsed() < Duration::from_secs(30), "no child");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(alive(&pid));
        let sent = Command::new("/bin/kill")
            .args([signal, &tool.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        tool.wait().unwrap();
        if signal == "-KILL" {
            // Nothing could run at the end; the next start cleans up.
            assert!(alive(&pid));
            drop(planted.boxed());
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(!alive(&pid), "{signal}: the child lived on");
        let folder = file.parent().unwrap().parent().unwrap();
        assert!(!folder.exists(), "{signal}: the work folder stayed");
    }
}

/// `setup-dotnet` and the install script put .NET under a home folder, where no
/// rule of the system folders lets the path to it be walked.
#[test]
fn an_install_of_net_in_a_home_folder_works_in_the_box() {
    let planted = Planted::new();
    fs::write(
        planted.source().join("App.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    )
    .unwrap();
    fs::write(
        planted.source().join("Program.cs"),
        "System.Console.WriteLine();",
    )
    .unwrap();
    let home = tempfile::tempdir().unwrap();
    let install = home.path().join(".dotnet");
    // A copy that shares the disk blocks of the install.
    let copied = Command::new("/bin/cp")
        .arg("-Rc")
        .arg(dotnet_root().unwrap())
        .arg(&install)
        .status()
        .unwrap();
    assert!(copied.success());
    let consent = Consent::from_option(true).unwrap();
    let boxed = LockedBox::new(consent, &planted.source(), &install).unwrap();
    let build = boxed
        .run(
            &Mode::Build,
            &install.join("dotnet"),
            &["build", "-m:1", "-nodeReuse:false"],
            &[],
            &limits(),
            &GO,
        )
        .unwrap();
    assert_eq!(
        build.exit_code,
        Some(0),
        "{}\n{}",
        build.stdout,
        build.stderr
    );
    // The folders above the install are names only.
    let beside = home.path().canonicalize().unwrap().join("private.txt");
    fs::write(&beside, "made-up").unwrap();
    let look = sh(
        &boxed,
        &Mode::Build,
        r#"cat "$1" && echo LEAK; ls "$2" && echo LEAK; echo DONE"#,
        &[
            beside.to_str().unwrap(),
            beside.parent().unwrap().to_str().unwrap(),
        ],
    );
    held(&look);
}
