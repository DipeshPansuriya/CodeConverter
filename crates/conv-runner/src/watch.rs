//! What the tool watches from outside, because the sandbox cannot enforce it:
//! which processes belong to a box, how much memory and disk they take, and
//! where they listen.

use std::collections::{BTreeMap, HashSet};
use std::ffi::{CString, OsStr, c_char, c_int, c_ulong, c_void};
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::proof::{self, Living, Mac, Marks};

const SIGKILL: c_int = 9;
const SIGSTOP: c_int = 17;
const PROC_PIDTBSDINFO: c_int = 3;
const SZOMB: u32 = 5;
/// A box process may be described as started this long before the marks were
/// written (microseconds), for a clock that was set in between.
const CLOCK: u64 = 5_000_000;
/// Empty lists in a row before the box is taken for empty.
const QUIET: u8 = 3;

/// macOS `struct statvfs`.
#[repr(C)]
#[derive(Default)]
struct StatVfs {
    f_bsize: c_ulong,
    f_frsize: c_ulong,
    f_blocks: u32,
    f_bfree: u32,
    f_bavail: u32,
    f_files: u32,
    f_ffree: u32,
    f_favail: u32,
    f_fsid: c_ulong,
    f_flag: c_ulong,
    f_namemax: c_ulong,
}

unsafe extern "C" {
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buffer: *mut c_void, size: c_int)
    -> c_int;
    fn proc_listallpids(buffer: *mut c_void, bytes: c_int) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
    fn statvfs(path: *const c_char, into: *mut StatVfs) -> c_int;
    fn getuid() -> u32;
    fn lchflags(path: *const c_char, flags: u32) -> c_int;
}

/// Whether there is no process with this id. A process that may not be
/// signalled, and any other answer, count as there.
pub fn gone(pid: u32) -> bool {
    const NO_SUCH_PROCESS: i32 = 3;
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 only asks; nothing is sent.
    let answer = unsafe { kill(pid, 0) };
    answer != 0 && io::Error::last_os_error().raw_os_error() == Some(NO_SUCH_PROCESS)
}

/// Removes the file flags (such as "locked") of a path; a link keeps its target.
pub fn clear_flags(path: &Path) {
    if let Ok(path) = path_c(path) {
        // SAFETY: the text ends in a zero byte and lives through the call.
        unsafe { lchflags(path.as_ptr(), 0) };
    }
}

pub fn own_user() -> u32 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { getuid() }
}

/// Every process id, without starting a program to ask.
fn all() -> io::Result<Vec<i32>> {
    let mut ids = vec![0i32; 8192];
    loop {
        let bytes = c_int::try_from(ids.len() * 4).unwrap_or(c_int::MAX);
        // SAFETY: the buffer is `bytes` long.
        let count = unsafe { proc_listallpids(ids.as_mut_ptr().cast(), bytes) };
        let count = usize::try_from(count).unwrap_or(0);
        if count == 0 {
            return Err(io::Error::last_os_error());
        }
        if count < ids.len() {
            ids.truncate(count);
            return Ok(ids);
        }
        ids.resize(ids.len() * 2, 0);
    }
}

fn path_c(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes()).map_err(io::Error::other)
}

/// The wall clock beside a steady one since a box was made. The time proof of
/// its processes is by the wall clock, so one set back hides them (N19).
pub struct Clock {
    wall: SystemTime,
    steady: Instant,
    set_back: AtomicBool,
}

impl Clock {
    pub fn start() -> Self {
        Self {
            wall: SystemTime::now(),
            steady: Instant::now(),
            set_back: AtomicBool::new(false),
        }
    }

    /// Whether the wall clock was set back by more than the time proof allows.
    /// Once seen, it stays so: what was started meanwhile keeps its early time.
    pub fn set_back(&self) -> bool {
        self.look(SystemTime::now(), self.steady.elapsed())
    }

    /// The steady clock stands still while the computer sleeps, so the wall
    /// clock may run ahead of it; only behind it is a step.
    fn look(&self, now: SystemTime, steady: Duration) -> bool {
        if now + Duration::from_micros(CLOCK) < self.wall + steady {
            self.set_back.store(true, Ordering::Relaxed);
        }
        self.set_back.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn pretend_set_back(&mut self, by: Duration) {
        self.wall += by;
    }
}

/// A mark is a plain file of this box: a link would name another one's (N20).
fn plain(mark: &Path) -> io::Result<fs::Metadata> {
    let found = fs::symlink_metadata(mark)?;
    if !found.is_file() || found.nlink() > 1 {
        return Err(io::Error::other("a mark of the box is not a plain file"));
    }
    Ok(found)
}

/// The marks of a box, and since when its processes can be there.
fn marks(mark_in: &Path, mark_out: &Path) -> io::Result<Marks> {
    plain(mark_out)?;
    let made = plain(mark_in)?.created()?;
    let made = made.duration_since(UNIX_EPOCH).map_err(io::Error::other)?;
    let made = u64::try_from(made.as_micros()).map_err(io::Error::other)?;
    Ok(Marks {
        mark_in: path_c(mark_in)?,
        mark_out: path_c(mark_out)?,
        born_after: made.saturating_sub(CLOCK),
    })
}

/// The processes of a box: those [`proof::proof`] takes. A new session, a new
/// group, a lost parent or a cleared environment do not change that, and no
/// other process answers so, because the folder is new.
pub fn inside(mark_in: &Path, mark_out: &Path) -> io::Result<Vec<i32>> {
    let marks = marks(mark_in, mark_out)?;
    let own = std::process::id() as i32;
    Ok(all()?
        .into_iter()
        .filter(|&pid| pid != own && proof::proof(&mut Mac, pid, &marks).is_some())
        .collect())
}

/// Those of `ids` that are proven to be of the box now.
pub fn still_inside(mark_in: &Path, mark_out: &Path, ids: &[i32]) -> io::Result<Vec<i32>> {
    let marks = marks(mark_in, mark_out)?;
    let own = std::process::id() as i32;
    Ok(ids
        .iter()
        .copied()
        .filter(|&pid| pid != own && proof::proof(&mut Mac, pid, &marks).is_some())
        .collect())
}

/// Stops each process of the box as soon as a list names it, before the sweep.
/// Only those not yet judged are asked about, and only ids the system listed:
/// never a guessed one (N15). It ends when nothing new of the box has appeared
/// for a moment. The sweep's own lists, which skip nobody, follow. Gives back
/// what it stopped, so that the sweep knows of each even if a later list leaves
/// it out.
pub fn chase(mark_in: &Path, mark_out: &Path) -> Vec<i32> {
    let mut stopped = Vec::new();
    let Ok(marks) = marks(mark_in, mark_out) else {
        return stopped;
    };
    let mut judged = HashSet::from([std::process::id() as i32]);
    let started = Instant::now();
    let mut last = Instant::now();
    while last.elapsed() < Duration::from_millis(20) && started.elapsed() < Duration::from_secs(2) {
        let Ok(now) = all() else {
            break;
        };
        for pid in now {
            if judged.insert(pid) && signal(&marks, pid, SIGSTOP, "stopped as it appeared") {
                stopped.push(pid);
                // The first pass finds all that were there; only what appears
                // after it shows that something is still starting.
                last = Instant::now();
            }
        }
    }
    stopped
}

/// Sends `number` to `pid` only right after it is proven to be of the box, and
/// records it. Says whether it was sent.
fn signal(marks: &Marks, pid: i32, number: c_int, why: &str) -> bool {
    // N15: nothing is sent while the box is off.
    if crate::BOX_IS_OFF || pid == std::process::id() as i32 {
        return false;
    }
    proof::strike(&mut Mac, pid, marks, |pid, found| {
        // SAFETY: a plain system call; `pid` is above 1, so it names one
        // process, and it was just proven to be of the box.
        unsafe { kill(pid, number) };
        record(&record_line(
            SystemTime::now(),
            number,
            pid,
            found,
            why,
            marks,
        ));
    })
}

/// One line about one signal, so that a mistake can be seen later.
fn record_line(
    now: SystemTime,
    number: c_int,
    pid: i32,
    found: &Living,
    why: &str,
    marks: &Marks,
) -> String {
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let signal = match number {
        SIGKILL => "KILL",
        _ => "STOP",
    };
    // The folder of the box, not a path of the user.
    let folder = Path::new(OsStr::from_bytes(marks.mark_in.to_bytes()))
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!(
        "time={now} signal={signal} pid={pid} started={} program={} why={why}; may read the inside mark and not the outside one of {folder}",
        found.start, found.name
    )
}

/// The run's log (standard error) and a file that stays after the run.
fn record(line: &str) {
    eprintln!("locked box: {line}");
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let folder = Path::new(&home).join("Library/Logs/CodeConverter");
    let _ = fs::create_dir_all(&folder).and_then(|()| append(&folder.join("signals.log"), line));
}

fn append(log: &Path, line: &str) -> io::Result<()> {
    let mut file = fs::OpenOptions::new().create(true).append(true).open(log)?;
    // One write: two runs, or two threads, must not mix their lines.
    file.write_all(format!("{line}\n").as_bytes())
}

/// When the living process of this id was started (0: the system does not say).
/// `None` if there is none. A zombie is none: it runs nothing and only waits to
/// be cleared, though `kill -0` still finds it.
fn alive_since(pid: i32) -> Option<u64> {
    // SAFETY: signal 0 sends nothing; `pid` is above 1.
    if unsafe { kill(pid, 0) } != 0 {
        return None;
    }
    // `struct proc_bsdinfo`: 136 bytes, the state second, the start last.
    let mut info = [0u64; 17];
    // SAFETY: the buffer is 136 bytes; 1 asks for zombies too.
    let size = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 1, info.as_mut_ptr().cast(), 136) };
    if size < 136 {
        // Still found but not described, as while it exits.
        return Some(0);
    }
    let state = (info[0] >> 32) as u32;
    (state != SZOMB).then(|| info[15] * 1_000_000 + info[16])
}

/// Ends every process of the box that `list` names, and says how many there
/// were. It returns only when none of them lives any more; an error means that
/// some may still be running. An id that is not proven to be of the box at the
/// moment of the signal gets none.
pub fn sweep(
    mark_in: &Path,
    mark_out: &Path,
    list: impl FnMut() -> io::Result<Vec<i32>>,
) -> io::Result<usize> {
    let marks = marks(mark_in, mark_out)?;
    let send = |pid, number| {
        signal(&marks, pid, number, "ending the box");
    };
    let ended = end(list, send, alive_since, Duration::from_secs(20))?;
    all_proven(ended, unproven(&marks))
}

/// Whether a process answers to the marks and fails the time proof.
fn unproven(marks: &Marks) -> io::Result<bool> {
    let own = std::process::id() as i32;
    Ok(all()?
        .into_iter()
        .any(|pid| pid != own && proof::unproven(&mut Mac, pid, marks)))
}

/// The count of an ended box, unless something of it was left without proof
/// (N19): then nobody may say that it is empty.
fn all_proven(ended: usize, unproven: io::Result<bool>) -> io::Result<usize> {
    if unproven? {
        return Err(io::Error::other(
            "could not end everything: a program of the box is described as older than the \
             box, as after the clock was set back",
        ));
    }
    Ok(ended)
}

/// They are stopped first, so that none can start another while the list is
/// read. A process that was listed and is not listed now is not dead by that:
/// `look` says whether it still lives, and it is killed if it does.
fn end(
    mut list: impl FnMut() -> io::Result<Vec<i32>>,
    mut send: impl FnMut(i32, c_int),
    mut look: impl FnMut(i32) -> Option<u64>,
    patience: Duration,
) -> io::Result<usize> {
    // Each with the time it was started, so that a later process with the same
    // id is not taken for it.
    let mut seen = BTreeMap::new();
    let started = Instant::now();
    let mut rounds = 0;
    // One list can miss a process that was just started by one that then ended.
    let mut quiet = 0;
    loop {
        let found = match list() {
            Ok(found) => found,
            Err(e) => {
                seen.keys().for_each(|&pid| send(pid, SIGKILL));
                return Err(e);
            }
        };
        let mut fresh = 0;
        for &pid in &found {
            seen.entry(pid).or_insert_with(|| {
                fresh += 1;
                look(pid)
            });
        }
        let missed: Vec<i32> = seen
            .iter()
            .filter(|(pid, _)| !found.contains(pid))
            .filter(|&(&pid, &then)| {
                then.is_some_and(|then| {
                    look(pid).is_some_and(|now| then == 0 || now == 0 || then == now)
                })
            })
            .map(|(&pid, _)| pid)
            .collect();
        if found.is_empty() && missed.is_empty() {
            quiet += 1;
            if quiet >= QUIET {
                return Ok(seen.len());
            }
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        quiet = 0;
        found.iter().for_each(|&pid| send(pid, SIGSTOP));
        missed.iter().for_each(|&pid| send(pid, SIGKILL));
        rounds += 1;
        // Kill once nothing new appears, and in any case after a while.
        if fresh == 0 || rounds > 50 {
            found.iter().for_each(|&pid| send(pid, SIGKILL));
            thread::sleep(Duration::from_millis(10));
        }
        if started.elapsed() > patience {
            found.iter().for_each(|&pid| send(pid, SIGKILL));
            return Err(io::Error::other("processes of the box would not end"));
        }
    }
}

/// Memory these processes hold, in bytes.
pub fn memory(ids: &[i32]) -> u64 {
    ids.iter()
        .map(|&pid| {
            // `rusage_info_v0`: a 16 byte id, then numbers; the eighth is the
            // physical footprint.
            let mut info = [0u64; 12];
            // SAFETY: flavor 0 writes 96 bytes, the size of `info`.
            let ok = unsafe { proc_pid_rusage(pid, 0, info.as_mut_ptr().cast()) } == 0;
            if ok { info[9] } else { 0 }
        })
        .sum()
}

/// Disk used below `folder`; links are not followed. `None` if a part of it
/// cannot be read.
pub fn disk(folder: &Path) -> Option<u64> {
    // What is removed while we look is not there to count.
    let went = |e: &io::Error| {
        matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    };
    let mut total = 0u64;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if went(&e) => continue,
            Err(_) => return None,
        };
        for entry in entries {
            // `metadata` does not follow a link.
            match entry.and_then(|entry| Ok((entry.path(), entry.metadata()?))) {
                Ok((path, found)) => {
                    total += found.blocks() * 512;
                    if found.is_dir() {
                        folders.push(path);
                    }
                }
                Err(e) if went(&e) => {}
                Err(_) => return None,
            }
        }
    }
    Some(total)
}

/// Free space of the volume of `folder`, if the system says.
pub fn free_disk(folder: &Path) -> Option<u64> {
    let path = path_c(folder).ok()?;
    let mut info = StatVfs::default();
    // SAFETY: `info` has the layout of macOS `struct statvfs`.
    let ok = unsafe { statvfs(path.as_ptr(), &mut info) } == 0;
    ok.then(|| u64::from(info.f_bavail) * info.f_frsize)
}

/// A socket that waits for others: who holds it and on what address.
pub struct Listening {
    /// `127.0.0.1:80`, `*:80`, `[::1]:80`.
    pub address: String,
}

impl Listening {
    pub fn port(&self) -> Option<u16> {
        self.address.rsplit_once(':')?.1.parse().ok()
    }

    pub fn loopback_only(&self) -> bool {
        self.address.starts_with("127.") || self.address.starts_with("[::1]")
    }
}

fn lsof(args: &[&str]) -> io::Result<Vec<Listening>> {
    let out = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-Fpn"])
        .args(args)
        .env_clear()
        .output()?;
    // lsof ends with 1 both when it finds nothing and when it fails.
    if !out.status.success() && !out.stderr.is_empty() {
        return Err(io::Error::other("lsof failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix('n'))
        // A connected socket has `->`; it waits for nobody else.
        .filter(|address| !address.contains("->"))
        .map(|address| Listening {
            address: address.to_string(),
        })
        .collect())
}

/// Listening TCP sockets and bound UDP sockets of these processes.
pub fn listeners(ids: &[i32]) -> io::Result<Vec<Listening>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = ids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    let mut found = lsof(&["-a", "-p", &ids, "-iTCP", "-sTCP:LISTEN"])?;
    // A UDP socket that only sends has no port of its own to show.
    let udp = lsof(&["-a", "-p", &ids, "-iUDP"])?;
    found.extend(udp.into_iter().filter(|l| l.port().is_some()));
    Ok(found)
}

/// Whether one of these processes waits for TCP on this port.
pub fn listens_tcp(ids: &[i32], port: u16) -> bool {
    // With no id `lsof` would list every process.
    if ids.is_empty() {
        return false;
    }
    let ids = ids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    lsof(&["-a", "-p", &ids, "-iTCP", "-sTCP:LISTEN"])
        .is_ok_and(|found| found.iter().any(|l| l.port() == Some(port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_cannot_be_read_is_a_failure_and_what_was_seen_is_killed() {
        let mut calls = 0;
        let mut sent = Vec::new();
        let list = || {
            calls += 1;
            if calls == 1 {
                Ok(vec![7])
            } else {
                Err(io::Error::other("no list"))
            }
        };
        let got = end(
            list,
            |p, s| sent.push((p, s)),
            |_| None,
            Duration::from_secs(1),
        );
        assert!(got.is_err());
        assert_eq!(sent, [(7, SIGSTOP), (7, SIGKILL)]);
    }

    /// N19.
    #[test]
    fn a_wall_clock_set_back_is_seen_and_stays_seen() {
        let clock = Clock::start();
        let wall = clock.wall;
        let at = |secs| Duration::from_secs(secs);
        // Steady time, a sleep of the computer, a small correction.
        assert!(!clock.look(wall + at(10), at(10)));
        assert!(!clock.look(wall + at(3600), at(10)));
        assert!(!clock.look(wall + at(6), at(10)));
        assert!(clock.look(wall + at(4), at(10)));
        // Set right again: what was started meanwhile is still unproven.
        assert!(clock.look(wall + at(10), at(10)));
    }

    #[test]
    fn a_box_with_an_unproven_process_is_not_ended() {
        assert_eq!(all_proven(2, Ok(false)).unwrap(), 2);
        let said = all_proven(2, Ok(true)).unwrap_err().to_string();
        assert!(said.contains("could not end everything"), "{said}");
        assert!(all_proven(2, Err(io::Error::other("no list"))).is_err());
    }

    /// N20: a mark that leads elsewhere would name another box.
    #[test]
    fn linked_marks_name_no_box() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("in"), "").unwrap();
        fs::write(path("out"), "").unwrap();
        assert!(marks(&path("in"), &path("out")).is_ok());
        std::os::unix::fs::symlink(path("in"), path("soft")).unwrap();
        fs::hard_link(path("out"), path("hard")).unwrap();
        fs::create_dir(path("dir")).unwrap();
        for bad in ["soft", "hard", "dir"] {
            assert!(
                marks(&path(bad), &path("in")).is_err(),
                "{bad} as the inside mark"
            );
            assert!(
                marks(&path("in"), &path(bad)).is_err(),
                "{bad} as the outside mark"
            );
        }
    }

    /// Two lines on top of each other cannot be checked against the run.
    #[test]
    fn lines_written_at_once_stay_whole() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("signals.log");
        let line = "a signal to a process of the box ".repeat(8);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| (0..500).for_each(|_| append(&log, &line).unwrap()));
            }
        });
        let written = fs::read_to_string(&log).unwrap();
        assert_eq!(written.lines().count(), 4000);
        assert!(written.lines().all(|found| found == line));
    }

    #[test]
    fn new_processes_in_every_round_are_still_killed() {
        let mut next = 100;
        let mut killed = 0;
        // A new one every time, for longer than the rounds of stopping.
        let list = || {
            next += 1;
            Ok(if next < 200 { vec![next] } else { Vec::new() })
        };
        let got = end(
            list,
            |_, s| killed += usize::from(s == SIGKILL),
            |_| None,
            Duration::from_secs(5),
        );
        assert_eq!(got.unwrap(), 99);
        assert!(killed >= 49, "{killed}");
    }

    /// Listed once, then left out, and it does not die: that is not success.
    #[test]
    fn a_process_that_outlives_the_sweep_is_a_failure() {
        let mut calls = 0;
        let list = || {
            calls += 1;
            Ok(if calls == 1 { vec![7] } else { Vec::new() })
        };
        let got = end(list, |_, _| {}, |_| Some(1), Duration::from_millis(50));
        assert!(got.is_err());
    }

    #[test]
    fn a_signal_is_recorded_with_who_and_why() {
        let marks = Marks {
            mark_in: c"/private/tmp/conv-box-1/mark-in".into(),
            mark_out: c"/private/tmp/conv-box-1/mark-out".into(),
            born_after: 0,
        };
        let found = Living {
            start: 1_700_000_000_000_001,
            name: "dotnet".into(),
        };
        let now = UNIX_EPOCH + Duration::from_secs(5);
        let said = record_line(now, SIGKILL, 42, &found, "ending the box", &marks);
        assert_eq!(
            said,
            "time=5 signal=KILL pid=42 started=1700000000000001 program=dotnet why=ending the box; may read the inside mark and not the outside one of conv-box-1"
        );
    }

    /// A process the list named once and then left out is not dead by that.
    #[test]
    fn a_process_the_list_leaves_out_is_still_killed() {
        let mut calls = 0;
        let mut sent = Vec::new();
        let list = || {
            calls += 1;
            Ok(if calls == 1 { vec![7] } else { Vec::new() })
        };
        let got = end(
            list,
            |p, s| sent.push((p, s)),
            |_| Some(1),
            Duration::from_millis(50),
        );
        assert!(got.is_err());
        assert!(sent.contains(&(7, SIGKILL)), "{sent:?}");
    }

    /// `kill -0` finds a zombie; it runs nothing, and it is nobody's (N15).
    #[test]
    fn a_zombie_is_dead() {
        let mut child = Command::new("/usr/bin/true").spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let started = Instant::now();
        while alive_since(pid).is_some() && started.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(1));
        }
        let dead = alive_since(pid).is_none();
        let described = proof::System::living(&mut Mac, pid);
        child.wait().unwrap();
        assert!(dead);
        assert_eq!(described, None);
    }

    #[test]
    fn a_list_that_never_empties_is_a_failure() {
        let got = end(
            || Ok(vec![7]),
            |_, _| {},
            |_| Some(1),
            Duration::from_millis(50),
        );
        assert!(got.is_err());
    }
}
