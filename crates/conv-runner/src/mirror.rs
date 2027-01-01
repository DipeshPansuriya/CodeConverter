//! The only way out of the box in a restore: a small package feed in this
//! process. The box speaks plain HTTP to it on this computer; the feed fetches
//! from [`STORE`] itself, so no TLS and no certificate service is needed inside
//! the box (both only work there with the keychain service allowed).
//!
//! It answers a feed description, the version list of a package and a package
//! file. Nothing else is fetched.

use std::fs::File;
use std::io::{self, Read, Write as _};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// The only store.
pub const STORE: &str = "api.nuget.org";
const HEADER_LIMIT: usize = 8 * 1024;
/// The headers of the store's answer.
const STORE_HEADERS: usize = 64 * 1024;
/// Requests served at the same time; the next one waits its turn.
const AT_ONCE: usize = 8;
/// All packages of one restore together.
const RECEIVE_CAP: u64 = 2 << 30;
const IDLE: Duration = Duration::from_secs(320);
/// What a restore may ask of the store: package addresses are short.
const SEND_CAP: u64 = 4 * 1024 * 1024;

/// The store's answer to an address. The body is passed on as it comes and is
/// never held whole.
pub struct Download {
    pub status: u16,
    /// What the store says the body is long.
    pub length: Option<u64>,
    pub body: Box<dyn Read>,
}

impl Download {
    /// An answer that is here already.
    #[cfg(test)]
    pub fn of(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            length: Some(body.len() as u64),
            body: Box::new(io::Cursor::new(body)),
        }
    }
}

type Fetch = fn(&str) -> io::Result<Download>;

pub struct Mirror {
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
    rules: Arc<Rules>,
}

struct Rules {
    token: String,
    port: u16,
    fetch: Fetch,
    refused: Mutex<Vec<String>>,
    open: AtomicUsize,
    /// Bytes of the addresses asked of the store.
    sent: AtomicU64,
    /// Bytes of packages that may still be passed on.
    room: AtomicU64,
    /// Set when a package was cut for lack of room.
    over: AtomicBool,
}

impl Mirror {
    pub fn start() -> io::Result<Self> {
        Self::with_fetch(curl)
    }

    pub fn with_fetch(fetch: Fetch) -> io::Result<Self> {
        // Other programs of this computer may not use the feed.
        let mut random = [0u8; 16];
        File::open("/dev/urandom")?.read_exact(&mut random)?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let rules = Arc::new(Rules {
            token: token.clone(),
            port,
            fetch,
            refused: Mutex::default(),
            open: AtomicUsize::new(0),
            sent: AtomicU64::new(0),
            room: AtomicU64::new(RECEIVE_CAP),
            over: AtomicBool::new(false),
        });
        let (stopped, shared) = (stop.clone(), rules.clone());
        thread::spawn(move || {
            for client in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(client) = client else { continue };
                while shared.open.load(Ordering::SeqCst) >= AT_ONCE
                    && !stopped.load(Ordering::SeqCst)
                {
                    thread::sleep(Duration::from_millis(10));
                }
                shared.open.fetch_add(1, Ordering::SeqCst);
                let rules = shared.clone();
                thread::spawn(move || {
                    let _ = serve(client, &rules);
                    rules.open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Self {
            port,
            token,
            stop,
            rules,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The package source for the box, with this run's token.
    pub fn url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/{}/v3/index.json",
            self.port, self.token
        )
    }

    /// The requests that were turned down, for the report.
    pub fn refused(&self) -> Vec<String> {
        let refused = self.rules.refused.lock();
        refused.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether the packages were more than one restore may take.
    pub fn over(&self) -> bool {
        self.rules.over.load(Ordering::SeqCst)
    }

    /// Bytes of addresses asked of the store, and whether more was asked than
    /// may be.
    pub fn sent(&self) -> (u64, bool) {
        let sent = self.rules.sent.load(Ordering::SeqCst);
        (sent.min(SEND_CAP), sent > SEND_CAP)
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// Letters of a package id or version. None of them changes the shape of an
/// address.
fn part(text: &str) -> bool {
    !text.starts_with('.')
        && !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// The store's path for `flat/...`: a version list or a package file.
fn upstream(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("flat/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    let good = parts.iter().all(|p| part(p))
        && match parts[..] {
            [_, "index.json"] => true,
            [id, version, file] => file == format!("{id}.{version}.nupkg"),
            _ => false,
        };
    good.then_some(rest)
}

fn request(client: &mut impl Read, limit: usize) -> io::Result<String> {
    let mut header = Vec::new();
    let mut byte = [0u8; 1];
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= limit || client.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        header.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&header).into_owned())
}

fn head(client: &mut TcpStream, status: u16, length: Option<u64>) -> io::Result<()> {
    write!(client, "HTTP/1.1 {status} -\r\nConnection: close\r\n")?;
    if let Some(length) = length {
        write!(client, "Content-Length: {length}\r\n")?;
    }
    client.write_all(b"\r\n")
}

fn answer(client: &mut TcpStream, status: u16, body: &[u8]) -> io::Result<()> {
    head(client, status, Some(body.len() as u64))?;
    client.write_all(body)
}

/// Passes a package on in pieces, as long as there is room for it.
fn pass(client: &mut TcpStream, rules: &Rules, mut from: Download) -> io::Result<()> {
    head(client, from.status, from.length)?;
    let mut piece = [0u8; 64 * 1024];
    loop {
        let read = from.body.read(&mut piece)?;
        if read == 0 {
            return Ok(());
        }
        let taken = rules
            .room
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |room| {
                Some(room.saturating_sub(read as u64))
            })
            .unwrap_or_default();
        let fits = usize::try_from(taken).map_or(read, |room| room.min(read));
        client.write_all(&piece[..fits])?;
        if fits < read {
            rules.over.store(true, Ordering::SeqCst);
            return Ok(());
        }
    }
}

fn serve(mut client: TcpStream, rules: &Rules) -> io::Result<()> {
    client.set_read_timeout(Some(IDLE))?;
    client.set_write_timeout(Some(IDLE))?;
    let header = request(&mut client, HEADER_LIMIT)?;
    let line = header.lines().next().unwrap_or_default();
    let mut words = line.split_ascii_whitespace();
    let (method, target) = (words.next(), words.next().unwrap_or_default());
    let path = target
        .strip_prefix('/')
        .and_then(|t| t.strip_prefix(&rules.token))
        .and_then(|t| t.strip_prefix('/'))
        .filter(|_| method == Some("GET"));
    if path == Some("v3/index.json") {
        let body = format!(
            r#"{{"version":"3.0.0","resources":[{{"@id":"http://127.0.0.1:{}/{}/flat/","@type":"PackageBaseAddress/3.0.0"}}]}}"#,
            rules.port, rules.token
        );
        return answer(&mut client, 200, body.as_bytes());
    }
    let Some(rest) = path.and_then(upstream) else {
        let mut refused = rules.refused.lock().unwrap_or_else(PoisonError::into_inner);
        if refused.len() < 100 {
            let shown = line.replace(&rules.token, "<run>");
            refused.push(
                shown
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(200)
                    .collect(),
            );
        }
        drop(refused);
        return answer(&mut client, 404, b"");
    };
    let url = format!("https://{STORE}/v3-flatcontainer/{rest}");
    let asked = url.len() as u64;
    if rules.sent.fetch_add(asked, Ordering::SeqCst) + asked > SEND_CAP {
        return answer(&mut client, 429, b"");
    }
    match (rules.fetch)(&url) {
        Ok(download) => pass(&mut client, rules, download),
        Err(_) => answer(&mut client, 502, b""),
    }
}

/// The system's `curl`, outside the box, with no settings file, no proxy
/// variable and no redirect.
fn curl(url: &str) -> io::Result<Download> {
    let mut child = Command::new("/usr/bin/curl")
        // `-q` must be first: no `.curlrc` is read.
        .args(["-q", "-s", "--proto", "=https", "--max-redirs", "0"])
        .args(["--max-time", "300", "--max-filesize", "268435456"])
        // The headers come before the body, on the same pipe.
        .args(["-i", "-o", "-", "--", url])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pipe = child.stdout.take();
    download(Curl { child, pipe })
}

/// The status and length that stand before the body.
fn download(mut from: impl Read + 'static) -> io::Result<Download> {
    // An interim answer may come before the answer.
    loop {
        let head = request(&mut from, STORE_HEADERS)?;
        let mut lines = head.lines();
        let status: Option<u16> = lines
            .next()
            .and_then(|l| l.split_ascii_whitespace().nth(1))
            .and_then(|s| s.parse().ok());
        let length = lines
            .filter_map(|l| l.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse().ok());
        match status {
            Some(100..200) => {}
            Some(status) => {
                return Ok(Download {
                    status,
                    length,
                    body: Box::new(from),
                });
            }
            None => return Err(io::Error::other("the package store did not answer")),
        }
    }
}

/// The running `curl`. A failure of it is an error of the read, so that a
/// broken download is not taken for a whole one; it is ended when dropped.
struct Curl {
    child: Child,
    pipe: Option<ChildStdout>,
}

impl Read for Curl {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let read = match &mut self.pipe {
            Some(pipe) => pipe.read(into)?,
            None => 0,
        };
        if read == 0 && !into.is_empty() && !self.child.wait()?.success() {
            return Err(io::Error::other("the download broke off"));
        }
        Ok(read)
    }
}

impl Drop for Curl {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn store(url: &str) -> io::Result<Download> {
        ASKED.lock().unwrap().push(url.to_string());
        Ok(Download::of(200, b"from-the-store".to_vec()))
    }

    fn get(mirror: &Mirror, method: &str, path: &str) -> String {
        let mut to = TcpStream::connect(("127.0.0.1", mirror.port())).unwrap();
        write!(to, "{method} {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut all = String::new();
        to.read_to_string(&mut all).unwrap();
        all
    }

    #[test]
    fn only_package_lists_and_files_are_fetched_from_the_one_store() {
        let mirror = Mirror::with_fetch(store).unwrap();
        let base = mirror
            .url()
            .split_once(&mirror.port().to_string())
            .unwrap()
            .1
            .to_string();
        let base = base.strip_suffix("v3/index.json").unwrap();
        let index = get(&mirror, "GET", &format!("{base}v3/index.json"));
        assert!(index.contains("PackageBaseAddress/3.0.0"), "{index}");
        assert!(
            ASKED.lock().unwrap().is_empty(),
            "the feed description is our own"
        );
        for path in [
            "made.up/index.json",
            "made.up/1.0.0-rc.1/made.up.1.0.0-rc.1.nupkg",
        ] {
            let got = get(&mirror, "GET", &format!("{base}flat/{path}"));
            assert!(
                got.starts_with("HTTP/1.1 200") && got.ends_with("from-the-store"),
                "{got}"
            );
        }
        assert_eq!(
            ASKED.lock().unwrap()[..],
            [
                "https://api.nuget.org/v3-flatcontainer/made.up/index.json",
                "https://api.nuget.org/v3-flatcontainer/made.up/1.0.0-rc.1/made.up.1.0.0-rc.1.nupkg",
            ]
        );
        let (sent, cut) = mirror.sent();
        assert!(sent > 0 && !cut);
        for (method, path) in [
            ("GET", "flat/made.up/index.json?key=x".to_string()),
            ("GET", "flat/../index.json".to_string()),
            ("GET", "flat/a%2f..%2fb/index.json".to_string()),
            ("GET", "flat//index.json".to_string()),
            ("GET", "flat/made.up/1.0.0/other.nupkg".to_string()),
            ("GET", "flat/made.up/secret".to_string()),
            ("GET", "elsewhere".to_string()),
            ("POST", "flat/made.up/index.json".to_string()),
        ] {
            let got = get(&mirror, method, &format!("{base}{path}"));
            assert!(got.starts_with("HTTP/1.1 404"), "{method} {path}: {got}");
        }
        // Without this run's token, and as a proxy would be asked.
        for path in [
            "/v3/index.json",
            "http://other.invalid/",
            "other.invalid:443",
        ] {
            assert!(
                get(&mirror, "GET", path).starts_with("HTTP/1.1 404"),
                "{path}"
            );
        }
        assert_eq!(ASKED.lock().unwrap().len(), 2);
        assert_eq!(mirror.refused().len(), 11);
    }

    /// A package without an end is passed on in pieces and cut at the total.
    #[test]
    fn packages_are_not_held_and_all_of_them_together_are_capped() {
        let mirror = Mirror::with_fetch(|_| {
            Ok(Download {
                status: 200,
                length: None,
                body: Box::new(io::repeat(b'x')),
            })
        })
        .unwrap();
        mirror.rules.room.store(1_000_000, Ordering::SeqCst);
        let path = format!("/{}/flat/made.up/index.json", mirror.token);
        let got = get(&mirror, "GET", &path);
        let body = got.split_once("\r\n\r\n").unwrap().1;
        assert_eq!(body.len(), 1_000_000);
        assert!(mirror.over());
    }

    #[test]
    fn status_and_length_are_taken_from_what_stands_before_the_body() {
        let said =
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200 \r\nContent-Length: 3\r\nx: y\r\n\r\nabc";
        let mut got = download(io::Cursor::new(said.as_bytes().to_vec())).unwrap();
        let mut body = String::new();
        got.body.read_to_string(&mut body).unwrap();
        assert_eq!(
            (got.status, got.length, body.as_str()),
            (200, Some(3), "abc")
        );
        assert!(download(io::Cursor::new(b"nothing".to_vec())).is_err());
    }

    #[test]
    fn asking_more_than_a_restore_needs_is_cut() {
        let mirror = Mirror::with_fetch(|_| Ok(Download::of(404, Vec::new()))).unwrap();
        let long = "a".repeat(100);
        mirror.rules.sent.store(SEND_CAP - 10, Ordering::SeqCst);
        let path = format!("/{}/flat/{long}/index.json", mirror.token);
        assert!(get(&mirror, "GET", &path).starts_with("HTTP/1.1 429"));
        assert!(mirror.sent().1);
    }
}
