//! Tests of the front (`templates/conv_front.rs`), each rule against a small
//! old app of its own: a socket that records what arrives and writes a scripted
//! answer.

#![allow(dead_code)]

mod conv_front;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use axum::routing::{get, post};
use conv_front::{Front, Times, target};

fn main() {}

const REPORT: &str = r#"{"front":{"refused":[],"addresses":[
    {"verb":"GET","path":"/api/tags","side":"rust"},
    {"verb":"POST","path":"/api/tags","side":"old"},
    {"verb":"GET","path":"/api/articles/{p2}","side":"rust"},
    {"verb":"GET","path":"/api/articles/feed","side":"old"},
    {"verb":"GET","path":"/api/secret","side":"rust"},
    {"verb":"GET","path":"/files/{*p1}","side":"rust"}]}}"#;

/// Everything of the report proven, the closed ones too: it opens nothing.
const PROVEN: &str = r#"{"addresses":[
    {"verb":"GET","path":"/api/tags","state":"proven"},
    {"verb":"POST","path":"/api/tags","state":"proven"},
    {"verb":"GET","path":"/api/articles/{p2}","state":"proven"},
    {"verb":"GET","path":"/api/articles/feed","state":"proven"},
    {"verb":"GET","path":"/api/secret","state":"proven"},
    {"verb":"GET","path":"/files/{*p1}","state":"proven"}]}"#;

/// What the old app got, and whether the connection then ended.
struct Old {
    port: u16,
    seen: Receiver<Vec<u8>>,
    ended: Receiver<()>,
}

enum Say {
    /// Once the request is whole.
    Answer(&'static [u8]),
    /// As soon as the head is there, then waits for the end.
    Early(&'static [u8]),
    /// Nothing; waits for the end.
    Nothing,
}

fn whole(got: &[u8]) -> bool {
    let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&got[..at]).to_ascii_lowercase();
    let body = &got[at + 4..];
    if head.contains("transfer-encoding: chunked") {
        return body.ends_with(b"0\r\n\r\n");
    }
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .map_or(0, |v| v.trim().parse().unwrap_or(0));
    body.len() >= length
}

fn serve(mut stream: TcpStream, say: &Say, seen: &Sender<Vec<u8>>, ended: &Sender<()>) {
    let mut got = Vec::new();
    let mut buffer = [0u8; 65536];
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let head = |got: &[u8]| got.windows(4).any(|w| w == b"\r\n\r\n");
    loop {
        let done = match say {
            Say::Early(_) => head(&got),
            _ => whole(&got),
        };
        if done {
            break;
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => got.extend_from_slice(&buffer[..n]),
        }
    }
    let answer = match say {
        Say::Answer(a) | Say::Early(a) => Some(*a),
        Say::Nothing => None,
    };
    if let Some(answer) = answer {
        let _ = stream.write_all(answer);
    }
    if matches!(say, Say::Answer(_)) {
        // What else arrives on this connection counts too.
        stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        while let Ok(n @ 1..) = stream.read(&mut buffer) {
            got.extend_from_slice(&buffer[..n]);
        }
        let _ = seen.send(got);
        return;
    }
    let _ = seen.send(got);
    while let Ok(1..) = stream.read(&mut buffer) {}
    let _ = ended.send(());
}

fn old(say: Say) -> Old {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen_send, seen) = channel();
    let (ended_send, ended) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &say, &seen_send, &ended_send);
        }
    });
    Old { port, seen, ended }
}

fn app(port: u16, back: &str, says: bool, times: Times) -> u16 {
    let front = Front::new(&format!("http://127.0.0.1:{port}"), REPORT, PROVEN, back, says, times).unwrap();
    let router = axum::Router::new()
        .route("/api/tags", get(|| async { "rust tags" }).post(|| async { "rust post" }))
        .route("/api/articles/{p2}", get(|| async { "rust article" }))
        .route("/api/secret", get(|| async { (axum::http::StatusCode::FORBIDDEN, "no") }))
        .route("/files/{*p1}", post(|| async { "rust file" }).get(|| async { "rust file" }));
    let router = conv_front::before(router, front);
    let (send, port) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            send.send(listener.local_addr().unwrap().port()).unwrap();
            axum::serve(listener, router).await.unwrap();
        });
    });
    port.recv().unwrap()
}

fn start(say: Say) -> (Old, u16) {
    let old = old(say);
    let port = app(old.port, "", true, Times::default());
    (old, port)
}

/// Writes the request and reads until the connection ends or falls quiet.
fn ask(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request).unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(600))).unwrap();
    let mut got = Vec::new();
    let mut buffer = [0u8; 65536];
    while let Ok(n @ 1..) = stream.read(&mut buffer) {
        got.extend_from_slice(&buffer[..n]);
    }
    String::from_utf8_lossy(&got).into_owned()
}

fn simple(port: u16, method: &str, path: &str) -> String {
    ask(port, format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n").as_bytes())
}

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nold";

fn text(seen: &Receiver<Vec<u8>>) -> String {
    String::from_utf8_lossy(&seen.recv_timeout(Duration::from_secs(5)).unwrap()).into_owned()
}

fn nothing(seen: &Receiver<Vec<u8>>) {
    assert!(seen.recv_timeout(Duration::from_millis(300)).is_err(), "the old app was asked");
}

#[test]
fn an_open_address_is_answered_here_and_every_other_request_is_passed_on() {
    let (old, port) = start(Say::Answer(OK));
    for path in ["/api/tags", "/API/Tags/", "/api/articles/a%20b", "/api/tags?x=1"] {
        let said = simple(port, "GET", path);
        assert!(said.contains("x-conv-side: rust"), "{path}: {said}");
    }
    nothing(&old.seen);
    for (method, path) in [
        ("POST", "/api/tags"),
        ("GET", "/api/articles/feed"),
        ("GET", "/api/articles/FEED/"),
        ("GET", "/api/articles/f%65ed"),
        ("GET", "/api/%74ags"),
        ("HEAD", "/api/tags"),
        ("BREW", "/api/tags"),
        ("GET", "/unknown"),
        ("GET", "/api/tags/x"),
        ("GET", "/api//tags"),
        ("GET", "/api/articles/.."),
        ("GET", "/api/x/%2e%2e/tags"),
    ] {
        let said = simple(port, method, path);
        assert!(said.contains("x-conv-side: old"), "{method} {path}: {said}");
        let got = text(&old.seen);
        assert!(got.starts_with(&format!("{method} {path} HTTP/1.1\r\n")), "{got}");
    }
    assert!(simple(port, "GET", "/files/a/b").contains("rust file"));
    assert!(simple(port, "GET", "/api/articles/feed/x").contains("x-conv-side: old"));
}

#[test]
fn what_this_app_refuses_is_not_asked_of_the_old_app() {
    let (old, port) = start(Say::Answer(OK));
    let said = simple(port, "GET", "/api/secret");
    assert!(said.starts_with("HTTP/1.1 403"), "{said}");
    nothing(&old.seen);
}

#[test]
fn an_address_is_sent_back_and_none_is_opened() {
    let old = old(Say::Answer(OK));
    let port = app(old.port, "GET /api/tags, /api/articles/{p2}", false, Times::default());
    for path in ["/api/tags", "/api/articles/x"] {
        let said = simple(port, "GET", path);
        assert!(said.ends_with("old") && !said.contains("x-conv-side"), "{said}");
    }
    let all = app(old.port, "all", true, Times::default());
    assert!(simple(all, "GET", "/api/secret").contains("x-conv-side: old"));
    // `POST /api/tags` is closed in the report: no setting brings it here.
    assert!(simple(port, "POST", "/api/tags").ends_with("old"));
}

#[test]
fn headers_go_through_without_what_a_client_may_not_claim() {
    let (seen_by, at) = start(Say::Answer(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"));
    let claimed = "X-HTTP-Method-Override: DELETE\r\nX-HTTP-Method: PUT\r\nX-Method-Override: PUT\r\n\
                   X-Remote-User: root\r\nX-MS-CLIENT-PRINCIPAL: e30=\r\nX-MS-CLIENT-PRINCIPAL-ID: 1\r\n\
                   X-SSL-Client-Cert: x\r\n";
    let head = format!("POST /api/tags HTTP/1.1\r\nHost: h\r\n{claimed}X-Kept: 1\r\n\
                        Content-Length: 0\r\nConnection: close\r\n\r\n");
    ask(at, head.as_bytes());
    let got = text(&seen_by.seen).to_ascii_lowercase();
    assert!(got.contains("x-kept: 1"), "{got}");
    for gone in ["override", "x-http-method", "remote-user", "principal", "x-ssl"] {
        assert!(!got.contains(gone), "{gone}: {got}");
    }
    let (old, port) = start(Say::Answer(
        b"HTTP/1.1 201 Created\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nLocation: /x\r\n\
          Connection: X-Gone\r\nX-Gone: 1\r\nKeep-Alive: timeout=1\r\nContent-Length: 3\r\n\r\nold",
    ));
    let said = ask(
        port,
        b"POST /o?q=%2F&q=2 HTTP/1.1\r\nHost: shop.example:81\r\nAuthorization: Token t\r\nCookie: c=1\r\n\
          Forwarded: for=1\r\nX-Forwarded-For: 1\r\nX-Forwarded-Host: h\r\nX-Real-IP: 1\r\n\
          X-Original-URL: /admin\r\nX-Rewrite-URL: /admin\r\nX-ARR-ClientCert: c\r\n\
          Connection: keep-alive, X-Hop\r\nX-Hop: 1\r\nTE: trailers\r\nProxy-Authorization: p\r\n\
          Upgrade: h2c\r\nContent-Length: 4\r\n\r\nbody",
    );
    let got = text(&old.seen).to_ascii_lowercase();
    assert!(got.starts_with("post /o?q=%2f&q=2 http/1.1\r\n"), "{got}");
    for kept in ["host: shop.example:81", "authorization: token t", "cookie: c=1", "content-length: 4"] {
        assert!(got.contains(kept), "{kept}: {got}");
    }
    for gone in ["forwarded", "x-real-ip", "x-original", "x-rewrite", "x-arr", "x-hop", "te:", "proxy-", "upgrade"] {
        assert!(!got.contains(gone), "{gone}: {got}");
    }
    assert!(got.ends_with("\r\n\r\nbody"), "{got}");
    assert!(said.starts_with("HTTP/1.1 201"), "{said}");
    assert!(said.contains("set-cookie: a=1") && said.contains("set-cookie: b=2"), "{said}");
    assert!(said.contains("location: /x"), "{said}");
    assert!(!said.contains("x-gone") && !said.contains("keep-alive"), "{said}");
}

#[test]
fn head_no_content_not_modified_and_a_redirect_stay_as_they_are() {
    for (method, answer, starts, holds) in [
        ("HEAD", &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n"[..], "200", "content-length: 5"),
        ("HEAD", &b"HTTP/1.1 200 OK\r\nX-A: 1\r\n\r\n"[..], "200", "x-a: 1"),
        ("GET", &b"HTTP/1.1 204 No Content\r\n\r\n"[..], "204", "x-conv-side"),
        ("GET", &b"HTTP/1.1 304 Not Modified\r\nETag: \"1\"\r\n\r\n"[..], "304", "etag: \"1\""),
        ("GET", &b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"[..], "200", "x-conv-side"),
        ("GET", &b"HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\n\r\n"[..], "302", "location: http://example.com/"),
    ] {
        let old = old(Say::Answer(answer));
        let port = app(old.port, "", true, Times::default());
        let said = simple(port, method, "/x");
        assert!(said.starts_with(&format!("HTTP/1.1 {starts}")), "{said}");
        let lower = said.to_ascii_lowercase();
        assert!(lower.contains(holds), "{said}");
        assert!(said.ends_with("\r\n\r\n"), "a body was added: {said}");
        assert!(!lower.contains("transfer-encoding"), "{said}");
        if !holds.starts_with("content-length") && starts != "302" {
            assert!(!lower.contains("content-length: 5"), "{said}");
        }
        if method == "HEAD" && holds == "x-a: 1" {
            assert!(!lower.contains("content-length"), "a length was added: {said}");
        }
        assert!(text(&old.seen).starts_with(method));
        nothing(&old.seen);
    }
}

#[test]
fn a_request_with_two_lengths_reaches_the_old_app_as_one_at_most() {
    // Both `Content-Length` and `Transfer-Encoding`: the server reads it chunked
    // and ends the connection; what follows is no second request.
    for head in [
        "Content-Length: 4\r\nTransfer-Encoding: chunked",
        "Transfer-Encoding: chunked\r\nContent-Length: 4",
    ] {
        let (old, port) = start(Say::Answer(OK));
        let request = format!("POST /a HTTP/1.1\r\nHost: h\r\n{head}\r\n\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: h\r\n\r\n");
        let said = ask(port, request.as_bytes());
        assert_eq!(said.matches("HTTP/1.1 ").count(), 1, "{said}");
        // On the wire: one framing, the chunked one, and nothing after its end.
        let got = text(&old.seen).to_ascii_lowercase();
        assert!(!got.contains("content-length") && !got.contains("smuggled"), "{got}");
        assert_eq!(got.matches("transfer-encoding: chunked\r\n").count(), 1, "{got}");
        assert_eq!(got.matches("transfer-encoding").count(), 1, "{got}");
        assert!(got.ends_with("\r\n\r\n0\r\n\r\n"), "{got}");
        nothing(&old.seen);
    }
    for head in [
        "Content-Length: 4\r\nContent-Length: 5",
        "Content-Length: 4, 5",
        "Transfer-Encoding: chunked, identity",
        "Transfer-Encoding: gzip, chunked",
    ] {
        let (old, port) = start(Say::Answer(OK));
        let said = ask(port, format!("POST /a HTTP/1.1\r\nHost: h\r\n{head}\r\n\r\n0\r\n\r\n").as_bytes());
        assert!(said.starts_with("HTTP/1.1 4"), "{head}: {said}");
        nothing(&old.seen);
    }
}

#[test]
fn one_host_and_no_upgrade() {
    let (old, port) = start(Say::Answer(OK));
    for (request, status) in [
        ("GET /a HTTP/1.1\r\n\r\n", "400"),
        ("GET /a HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", "400"),
        ("GET http://other/a HTTP/1.1\r\nHost: a\r\n\r\n", "400"),
        ("GET /a HTTP/1.1\r\nHost: a\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n", "501"),
        ("CONNECT x:443 HTTP/1.1\r\nHost: x:443\r\n\r\n", "501"),
    ] {
        let said = ask(port, request.as_bytes());
        assert!(said.starts_with(&format!("HTTP/1.1 {status}")), "{request}: {said}");
    }
    nothing(&old.seen);
    let long = "x".repeat(40_000);
    let said = ask(port, format!("GET /a HTTP/1.1\r\nHost: a\r\nX-Long: {long}\r\n\r\n").as_bytes());
    assert!(said.starts_with("HTTP/1.1 431"), "{said}");
    let said = ask(port, format!("GET /{} HTTP/1.1\r\nHost: a\r\n\r\n", &long[..9000]).as_bytes());
    assert!(said.starts_with("HTTP/1.1 414"), "{said}");
}

#[test]
fn an_old_app_that_is_away_or_late_gives_502_or_504_and_no_detail() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let port = app(free, "", false, Times::default());
    let said = simple(port, "GET", "/a");
    assert!(said.starts_with("HTTP/1.1 502"), "{said}");
    assert!(said.ends_with("the old app did not answer."), "{said}");
    let old = old(Say::Nothing);
    let short = Times { answer: Duration::from_millis(200), ..Times::default() };
    let port = app(old.port, "", false, short);
    let said = simple(port, "GET", "/a");
    assert!(said.starts_with("HTTP/1.1 504") && !said.contains("127.0.0.1"), "{said}");
}

#[test]
fn a_big_body_goes_through_piece_by_piece_and_an_answer_is_streamed() {
    let (old, port) = start(Say::Answer(OK));
    let big = vec![b'a'; 20 << 20];
    let mut request = format!("POST /up HTTP/1.1\r\nHost: h\r\nContent-Length: {}\r\n\r\n", big.len()).into_bytes();
    request.extend_from_slice(&big);
    assert!(ask(port, &request).ends_with("old"));
    assert!(text(&old.seen).len() > big.len());
    // The first piece arrives while the old app still holds the rest.
    let slow = self::old(Say::Early(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n"));
    let times = Times { idle: Duration::from_millis(1500), ..Times::default() };
    let port = app(slow.port, "", false, times);
    let begun = Instant::now();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(b"GET /s HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
    let mut got = String::new();
    let mut buffer = [0u8; 4096];
    while !got.contains("first") {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0, "{got}");
        got.push_str(&String::from_utf8_lossy(&buffer[..n]));
    }
    assert!(begun.elapsed() < Duration::from_secs(1));
    // And an old app that stops half way ends the answer, never as a whole one.
    while let Ok(n @ 1..) = stream.read(&mut buffer) {
        got.push_str(&String::from_utf8_lossy(&buffer[..n]));
    }
    assert!(!got.ends_with("0\r\n\r\n"), "{got}");
    assert!(slow.ended.recv_timeout(Duration::from_secs(5)).is_ok());
}

#[test]
fn a_client_that_leaves_ends_the_request_to_the_old_app() {
    for (request, answer) in [
        ("GET /a HTTP/1.1\r\nHost: h\r\n\r\n", Say::Early(b"")),
        ("POST /a HTTP/1.1\r\nHost: h\r\nContent-Length: 1000\r\n\r\nhalf", Say::Early(b"")),
    ] {
        let (old, port) = start(answer);
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let got = text(&old.seen);
        assert!(got.starts_with(&request[..7]), "{got}");
        stream.shutdown(Shutdown::Both).unwrap();
        drop(stream);
        assert!(old.ended.recv_timeout(Duration::from_secs(5)).is_ok(), "{request}");
    }
}

#[test]
fn the_old_app_is_on_this_computer_only() {
    for good in ["http://127.0.0.1:5000", "http://localhost:5000/", "http://[::1]:5000", "http://127.9.9.9:1"] {
        assert!(target(good).unwrap().ip().is_loopback(), "{good}");
    }
    for bad in [
        "https://127.0.0.1:5000",
        "127.0.0.1:5000",
        "http://8.8.8.8:80",
        "http://0.0.0.0:5000",
        "http://192.168.1.2:5000",
        "http://[::]:5000",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://user@127.0.0.1:5000",
        "http://127.0.0.1:5000/api",
        "http://127.0.0.1:5000?x",
        "file:///etc/passwd",
    ] {
        assert!(target(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_report_that_refuses_forwarding_stops_the_front() {
    let refused = r#"{"front":{"refused":["the source reads the client address (a.cs)"],"addresses":[]}}"#;
    let why = Front::new("http://127.0.0.1:1", refused, "", "", false, Times::default()).err().unwrap();
    assert!(why.contains("client address"), "{why}");
    for bad in ["{}", "not json"] {
        assert!(Front::new("http://127.0.0.1:1", bad, "", "", false, Times::default()).is_err());
    }
}

#[test]
fn only_an_open_and_proven_address_is_answered_here() {
    let here = |proven: &str| {
        let front = Front::new("http://127.0.0.1:1", REPORT, proven, "", false, Times::default());
        front.unwrap().counts().0
    };
    assert_eq!(here(PROVEN), 4);
    // No list, a list of nothing, and one that is not one.
    for none in ["", "{}", "made-up", r#"{"addresses":[{"verb":"GET","path":"/api/tags","state":"different"}]}"#] {
        assert_eq!(here(none), 0, "{none}");
    }
}

#[test]
fn a_list_of_other_code_proves_nothing() {
    let out = std::env::temp_dir().join(format!("front-stamp-{}", std::process::id()));
    let source = out.join("source");
    std::fs::create_dir_all(out.join("src")).unwrap();
    std::fs::create_dir_all(out.join(".converter")).unwrap();
    std::fs::create_dir_all(&source).unwrap();
    copy_of_this_program(&out);
    std::fs::write(out.join("source/A.cs"), "a").unwrap();
    let check = || conv_front::of_this_code(&out, Some(&source));
    assert!(check().unwrap_err().contains("nothing was compared"));
    // As the tool stamps them.
    let list = format!(
        r#"{{"rust":"{}","source":"{}","source_folder":"/nowhere"}}"#,
        conv_front::stamps(&out, &source).0,
        conv_front::stamps(&out, &source).1
    );
    std::fs::write(out.join(".converter/proven.json"), &list).unwrap();
    assert_eq!(check(), Ok(list));
    assert!(conv_front::of_this_code(&out, None).unwrap_err().contains("source"));
    std::fs::write(out.join("source/A.cs"), "b").unwrap();
    assert!(check().unwrap_err().contains("source"));
    std::fs::write(out.join("source/A.cs"), "a").unwrap();
    let main = std::fs::read(out.join("src/main.rs")).unwrap();
    std::fs::write(out.join("src/main.rs"), "b").unwrap();
    assert!(check().unwrap_err().contains("generated code"));
    std::fs::write(out.join("src/main.rs"), main).unwrap();
    std::fs::remove_dir_all(&out).unwrap();
}

/// What the client of `hyper` reads of the old app, within the front's limits.
#[test]
fn an_answer_that_is_not_one_is_502() {
    let long: &'static [u8] = Box::leak(
        format!("HTTP/1.1 200 OK\r\nX-A: {}\r\nContent-Length: 0\r\n\r\n", "a".repeat(70_000))
            .into_bytes()
            .into_boxed_slice(),
    );
    let many: &'static [u8] = Box::leak(
        format!("HTTP/1.1 200 OK\r\n{}Content-Length: 0\r\n\r\n", "X-A: 1\r\n".repeat(150))
            .into_bytes()
            .into_boxed_slice(),
    );
    for answer in [
        &b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: upgrade\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nold",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nX-A: 1\r\n folded\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nX-A : 1\r\nContent-Length: 0\r\n\r\n",
        b"made-up\r\n\r\n",
        long,
        many,
    ] {
        let (old, port) = start(Say::Answer(answer));
        let said = simple(port, "GET", "/x");
        assert!(said.starts_with("HTTP/1.1 502"), "{said}");
        assert!(text(&old.seen).starts_with("GET /x"));
    }
}

/// A `GET` with a body of no told length still arrives with its body, and a
/// request of HTTP/1.0 goes on as HTTP/1.1 with the path alone.
#[test]
fn what_hyper_would_leave_out_is_still_sent() {
    let (old, port) = start(Say::Answer(OK));
    ask(port, b"GET /a HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nbody\r\n0\r\n\r\n");
    let got = text(&old.seen);
    assert!(got.contains("body") && got.ends_with("0\r\n\r\n"), "{got}");
    ask(port, b"GET http://h/b?q=1 HTTP/1.0\r\nHost: h\r\n\r\n");
    let got = text(&old.seen);
    assert!(got.starts_with("GET /b?q=1 HTTP/1.1\r\n"), "{got}");
}

/// An old app that turns a big body down before it has read it is heard.
#[test]
fn an_early_refusal_of_the_old_app_reaches_the_client() {
    let (_old, port) = start(Say::Early(
        b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\n\r\n",
    ));
    let mut request = b"POST /up HTTP/1.1\r\nHost: h\r\nContent-Length: 1000000\r\n\r\n".to_vec();
    request.extend_from_slice(&[b'a'; 1000]);
    let said = ask(port, &request);
    assert!(said.starts_with("HTTP/1.1 413"), "{said}");
}

#[test]
fn an_app_that_others_can_reach_is_not_started_before_an_old_one() {
    for at in ["0.0.0.0:5000", "192.168.1.4:5000", "[::]:5000"] {
        let why = conv_front::loopback_only(at.parse().unwrap()).unwrap_err();
        assert!(why.contains("this computer only"), "{why}");
        assert!(why.contains("proxy or tunnel"), "{why}");
    }
    for at in ["127.0.0.1:5000", "[::1]:5000", "[::ffff:127.0.0.1]:5000"] {
        assert_eq!(conv_front::loopback_only(at.parse().unwrap()), Ok(()), "{at}");
    }
}

#[test]
fn an_entry_to_send_back_that_matches_nothing_stops_the_start() {
    let front = |back: &str| {
        Front::new("http://127.0.0.1:1", REPORT, PROVEN, back, false, Times::default())
    };
    let all = front("").unwrap().counts().0;
    for back in [
        "GET:/api/tags",
        "GET /api/tags;GET /api/secret",
        "GET /api/tags GET /api/secret",
        "/api/tag",
        "PUT /api/tags",
        "/api/articles",
        "GET /api/tags, /nothing",
    ] {
        let why = front(back).err().unwrap_or_else(|| panic!("{back} started"));
        assert!(why.contains("CONV_FRONT_OLD"), "{why}");
    }
    let why = front("GET /api/tags, /nothing").err().unwrap();
    assert!(why.contains("`/nothing`"), "{why}");
    for back in [
        "GET /api/tags/",
        "get /API/Tags",
        "GET /api/articles/{slug}",
        "/api/articles/{p9}/",
        "GET /files/{*path}",
    ] {
        assert_eq!(front(back).unwrap().counts().0, all - 1, "{back}");
    }
    assert_eq!(front("all").unwrap().counts().0, 0);
    assert_eq!(front(" , GET /api/tags, ").unwrap().counts().0, all - 1);
}

#[test]
fn a_list_of_code_that_this_program_was_not_built_from_proves_nothing() {
    let out = std::env::temp_dir().join(format!("front-built-{}", std::process::id()));
    let source = out.join("source");
    std::fs::create_dir_all(out.join("src")).unwrap();
    std::fs::create_dir_all(out.join(".converter")).unwrap();
    std::fs::create_dir_all(&source).unwrap();
    copy_of_this_program(&out);
    std::fs::write(source.join("A.cs"), "class A {}").unwrap();
    let list = || {
        let (rust, of) = conv_front::stamps(&out, &source);
        let text = format!(r#"{{"rust":"{rust}","source":"{of}","source_folder":"/nowhere"}}"#);
        std::fs::write(out.join(".converter/proven.json"), text).unwrap();
        conv_front::of_this_code(&out, Some(&source)).map(|_| ())
    };
    assert_eq!(list(), Ok(()));
    // Newer code and a list of it, beside this older program.
    for changed in ["src/main.rs", "Cargo.lock"] {
        let kept = std::fs::read(out.join(changed)).unwrap();
        let mut more = kept.clone();
        more.extend(b"\n// newer\n");
        std::fs::write(out.join(changed), more).unwrap();
        let why = list().unwrap_err();
        assert!(why.contains("not built from"), "{changed}: {why}");
        std::fs::write(out.join(changed), kept).unwrap();
    }
    std::fs::remove_dir_all(&out).unwrap();
}

/// The files this probe was built from, into `out`.
fn copy_of_this_program(out: &std::path::Path) {
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["Cargo.toml", "Cargo.lock", "src/main.rs", "src/conv_front.rs"] {
        std::fs::copy(built.join(name), out.join(name)).unwrap();
    }
}

/// Another converted project in the current folder is not taken.
#[test]
fn the_report_is_of_the_project_of_the_program() {
    let own = format!("{}/.converter/report.json", env!("CARGO_MANIFEST_DIR"));
    assert_eq!(conv_front::report_file(None), own);
    assert_eq!(conv_front::report_file(Some("/x/r.json".into())), "/x/r.json");
}
