//! The front: this app stands before the old one. A route that is open here
//! and was proven to do the same is answered here; every other request goes to
//! the old app, unchanged, and the old app applies its own login checks. Off
//! unless `CONV_OLD_APP` is set.
//!
//! Which routes are open is read from `.converter/report.json`, as the
//! conversion wrote it; which are proven, from `.converter/proven.json`, as the
//! comparison wrote it. Both can send a route to the old app, never open one
//! here: what the gate closed is closed in the code. The list is of one `src`
//! and one source folder (`CONV_FRONT_SOURCE`, else the one it names): where
//! either changed, nothing is proven.
//!
//! Settings: `CONV_OLD_APP` (`http://127.0.0.1:5000`), `CONV_FRONT_OLD`
//! (addresses to send back to the old app, `GET /api/tags, /api/users`, or
//! `all`), `CONV_FRONT_REPORT` (the report file), `CONV_FRONT_SAYS=1` (a check
//! mode: an answer says who gave it in `x-conv-side`).
//!
//! The `Host` rule: an HTTP/1.1 request has exactly one `Host`, which is passed
//! on as it is, so that addresses the old app writes point at the front.

use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Version, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt as _;
use hyper::body::{Body as _, Frame};
use tokio::sync::mpsc::Receiver;

/// The manifest and the lock file this program was built with. The files of
/// `src` are listed at the end of this file.
const MANIFEST: &[u8] = include_bytes!("../Cargo.toml");
const LOCK: &[u8] = include_bytes!("../Cargo.lock");

/// The stamp of the code this program was built from, as the comparison takes
/// it of the folder. A file the list does not name makes the two differ.
fn built() -> String {
    let mut all: Vec<stamp::File> = BUILT_SRC
        .iter()
        .map(|(name, content)| ((*name).to_owned(), content.to_vec()))
        .collect();
    // Folder by folder, as the files are read.
    all.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    all.push(("Cargo.toml".into(), MANIFEST.to_vec()));
    all.push(("Cargo.lock".into(), LOCK.to_vec()));
    stamp::of(&all)
}

/// The report of the project this program was built in, never of the current
/// folder; `named` is `CONV_FRONT_REPORT`.
pub(crate) fn report_file(named: Option<String>) -> String {
    named.unwrap_or_else(|| {
        format!("{}/.converter/report.json", env!("CARGO_MANIFEST_DIR"))
    })
}

/// The security review of the front. Until it has said yes, this is `false`
/// and `CONV_OLD_APP` is ignored.
const KARAN_REVIEWED_FRONT: bool = false;

const SIDE: &str = "x-conv-side";
const URI_LIMIT: usize = 8 * 1024;
const HEADER_LIMIT: usize = 32 * 1024;
/// Of the old app's answer: the most its head may take, and its header lines.
const HEAD_LIMIT: usize = 64 * 1024;
const HEADER_COUNT: usize = 100;

/// Headers of one connection (RFC 9110 7.6.1), never passed on.
const HOP: [&str; 10] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-authentication-info",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// What a client may not say for a front that stands before the old app.
const CLAIMS: [&str; 14] = [
    // Another method than the one the front decides by, and who calls: a
    // platform may set these, a client may not.
    "x-http-method-override",
    "x-http-method",
    "x-method-override",
    "x-remote-user",
    "remote-user",
    "forwarded",
    "x-real-ip",
    "x-client-ip",
    "x-client-cert",
    "true-client-ip",
    "cf-connecting-ip",
    "x-cluster-client-ip",
    "ms-aspnetcore-token",
    "ms-aspnetcore-clientcert",
];

fn claims(name: &str) -> bool {
    CLAIMS.contains(&name)
        || [
            "x-forwarded-",
            "x-original-",
            "x-rewrite-",
            "x-arr-",
            "x-ms-client-principal",
            "x-ms-token-",
            "x-ssl-client",
        ]
            .iter()
            .any(|p| name.starts_with(p))
}

/// How long the old app may take.
#[derive(Clone, Copy)]
pub(crate) struct Times {
    pub connect: Duration,
    /// To the start of its answer, the request body with it.
    pub answer: Duration,
    /// Between two pieces of its answer.
    pub idle: Duration,
}

impl Default for Times {
    fn default() -> Self {
        let long = Duration::from_secs(100);
        Self {
            connect: Duration::from_secs(5),
            answer: long,
            idle: long,
        }
    }
}

#[derive(PartialEq)]
enum Part {
    /// In lower case.
    Text(String),
    Value,
    Rest,
}

struct Address {
    verb: String,
    parts: Vec<Part>,
    here: bool,
    /// Who answers it and why, for the reader.
    said: String,
}

pub(crate) struct Front {
    old: SocketAddr,
    addresses: Vec<Address>,
    says: bool,
    times: Times,
}

fn parts(path: &str) -> Vec<Part> {
    path.split('/')
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p.starts_with("{*") {
                Part::Rest
            } else if p.contains('{') {
                Part::Value
            } else {
                Part::Text(p.to_ascii_lowercase())
            }
        })
        .collect()
}

/// One entry of `CONV_FRONT_OLD`: a verb or any, an address or all.
struct Back<'a> {
    verb: Option<&'a str>,
    path: Option<Vec<Part>>,
}

impl Back<'_> {
    /// By the shape of the address: the names of values and an end `/` do not
    /// count, nor does the case of letters.
    fn is(&self, verb: &str, path: &str) -> bool {
        self.verb.is_none_or(|v| v.eq_ignore_ascii_case(verb))
            && self.path.as_ref().is_none_or(|p| *p == parts(path))
    }
}

/// The entries of `CONV_FRONT_OLD`. It is the switch for when something is
/// wrong, so an entry that sends nothing back stops the start.
fn sent_back<'a>(written: &'a str, list: &[serde_json::Value]) -> Result<Vec<Back<'a>>, String> {
    let mut entries = Vec::new();
    for one in written.split(',').map(str::trim).filter(|one| !one.is_empty()) {
        let words: Vec<&str> = one.split_whitespace().collect();
        let (verb, path) = match words[..] {
            [path] => (None, Some(path)),
            [verb, path] => (Some(verb), Some(path)),
            _ => (None, None),
        };
        let entry = path
            .filter(|p| p.eq_ignore_ascii_case("all") || p.starts_with('/'))
            .map(|p| Back {
                verb,
                path: (!p.eq_ignore_ascii_case("all")).then(|| parts(p)),
            })
            .filter(|entry| {
                list.iter().any(|a| {
                    let text = |key: &str| a[key].as_str().unwrap_or_default();
                    entry.is(text("verb"), text("path"))
                })
            });
        match entry {
            Some(entry) => entries.push(entry),
            None => {
                return Err(format!(
                    "the front cannot be used: CONV_FRONT_OLD has `{}`, which is no address of \
                     the report. Write `GET /api/tags, /api/users/{{id}}`, or `all`.",
                    one.replace(char::is_control, " ")
                ));
            }
        }
    }
    Ok(entries)
}

/// The old app's address: `http`, this computer only, and nothing else in it.
/// It is looked up once, here.
pub(crate) fn target(written: &str) -> Result<SocketAddr, String> {
    let refused = |why: &str| {
        Err(format!(
            "CONV_OLD_APP is refused: {why}. Give http://127.0.0.1:<port>."
        ))
    };
    let Some(rest) = written.strip_prefix("http://") else {
        return refused("only http on this computer is used");
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains(['/', '?', '#', '@', '\\']) {
        return refused("it has more than a host and a port");
    }
    if rest
        .rsplit_once(':')
        .is_none_or(|(_, port)| port.parse::<u16>().is_err())
    {
        return refused("it names no port");
    }
    let found: Vec<SocketAddr> = match rest.to_socket_addrs() {
        Ok(found) => found.collect(),
        Err(_) => return refused("its host is not known"),
    };
    if found
        .iter()
        .any(|a| !a.ip().to_canonical().is_loopback() || a.port() == 0)
    {
        return refused("its host is not this computer");
    }
    // The old app listens on 127.0.0.1; `localhost` can also give `::1`.
    match found.iter().find(|a| a.is_ipv4()).or_else(|| found.first()) {
        Some(first) => Ok(*first),
        None => refused("its host is not known"),
    }
}

impl Front {
    /// `report` is `.converter/report.json`; `proven` is `proven.json` as
    /// [`of_this_code`] let it through, or empty; `back` is `CONV_FRONT_OLD`.
    pub(crate) fn new(
        old: &str,
        report: &str,
        proven: &str,
        back: &str,
        says: bool,
        times: Times,
    ) -> Result<Self, String> {
        let old = target(old)?;
        let report: serde_json::Value = serde_json::from_str(report)
            .map_err(|_| "the front cannot be used: the report cannot be read".to_owned())?;
        let decided = &report["front"];
        let Some(list) = decided["addresses"].as_array() else {
            return Err(
                "the front cannot be used: the report names no addresses. Convert again.".into(),
            );
        };
        let refused: Vec<&str> = decided["refused"]
            .as_array()
            .map(|all| all.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default();
        if !refused.is_empty() {
            return Err(format!(
                "forwarding is refused for this app: {}",
                refused.join("; ")
            ));
        }
        let proven: serde_json::Value = serde_json::from_str(proven).unwrap_or_default();
        let proven = proven["addresses"].as_array().cloned().unwrap_or_default();
        let back = sent_back(back, list)?;
        let addresses = list
            .iter()
            .map(|a| {
                let verb = a["verb"].as_str().unwrap_or_default().to_ascii_uppercase();
                let path = a["path"].as_str().unwrap_or_default();
                let sent_back = back.iter().any(|entry| entry.is(&verb, path));
                let open = a["side"].as_str() == Some("rust");
                let proof = proven.iter().find(|p| {
                    p["verb"].as_str() == a["verb"].as_str() && p["path"].as_str() == Some(path)
                });
                let state = proof.and_then(|p| p["state"].as_str()).unwrap_or_default();
                let (mut label, why) = match (open, state) {
                    (false, _) => ("old app: not converted", a["why"].as_str()),
                    (true, "proven") => ("Rust (proven)", proof.and_then(|p| p["why"].as_str())),
                    (true, "different") => (
                        "old app: gave a different answer",
                        proof.and_then(|p| p["why"].as_str()),
                    ),
                    (true, _) => (
                        "old app: not proven yet",
                        proof.and_then(|p| p["why"].as_str()),
                    ),
                };
                let here = open && state == "proven" && !sent_back;
                if sent_back && open && state == "proven" {
                    label = "old app: sent back by CONV_FRONT_OLD";
                }
                let said = format!("{verb} {path}: {label}: {}", why.unwrap_or("not compared"))
                    .replace(char::is_control, " ");
                Address {
                    verb,
                    parts: parts(path),
                    here,
                    said,
                }
            })
            .collect();
        Ok(Self {
            old,
            addresses,
            says,
            times,
        })
    }

    /// How many addresses answer here, and how many in the old app.
    pub(crate) fn counts(&self) -> (usize, usize) {
        let here = self.addresses.iter().filter(|a| a.here).count();
        (here, self.addresses.len() - here)
    }

    /// Who answers each address, one line each.
    pub(crate) fn lines(&self) -> impl Iterator<Item = &str> {
        self.addresses.iter().map(|a| a.said.as_str())
    }

    /// Whether this app answers. In doubt it does not: the old app then does.
    pub(crate) fn here(&self, method: &Method, path: &str) -> bool {
        let Some(inner) = path.strip_prefix('/') else {
            return false;
        };
        let inner = inner.strip_suffix('/').unwrap_or(inner);
        let asked: Vec<(Vec<u8>, bool)> = match inner {
            "" => Vec::new(),
            _ => inner
                .split('/')
                .map(|s| {
                    let plain = decoded(s);
                    let written = plain != s.as_bytes();
                    (plain, written)
                })
                .collect(),
        };
        if asked
            .iter()
            .any(|(s, _)| matches!(s.as_slice(), b"" | b"." | b".."))
        {
            return false;
        }
        // The address that fits best, a text before a value, segment by segment.
        let fit = |address: &Address| -> Option<Vec<u8>> {
            let mut score = Vec::new();
            for (at, part) in address.parts.iter().enumerate() {
                match part {
                    Part::Rest => {
                        score.push(0);
                        return Some(score);
                    }
                    Part::Value => {
                        asked.get(at)?;
                        score.push(1);
                    }
                    Part::Text(text) => {
                        let (s, _) = asked.get(at)?;
                        s.eq_ignore_ascii_case(text.as_bytes()).then_some(())?;
                        score.push(2);
                    }
                }
            }
            (score.len() == asked.len()).then_some(score)
        };
        let Some(best) = self.addresses.iter().filter_map(&fit).max() else {
            return false;
        };
        let mut found = self
            .addresses
            .iter()
            .filter(|a| fit(a).as_ref() == Some(&best))
            .filter(|a| a.verb == method.as_str() || a.verb == "ANY")
            .peekable();
        // A literal written with `%` is read differently by the two sides.
        let encoded = asked
            .iter()
            .zip(&best)
            .any(|((_, written), score)| *written && *score == 2);
        !encoded && found.peek().is_some() && found.all(|a| a.here)
    }
}

fn decoded(segment: &str) -> Vec<u8> {
    let bytes = segment.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = (bytes[at] == b'%')
            .then(|| Some(hex(*bytes.get(at + 1)?)? * 16 + hex(*bytes.get(at + 2)?)?));
        match pair.flatten() {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    out
}

/// The text of the list, where it is of the code that is there now: the
/// generated project at `out` and the source folder, `source` or the one the
/// list names. Else the reason why nothing is proven.
pub(crate) fn of_this_code(out: &Path, source: Option<&Path>) -> Result<String, String> {
    let text = std::fs::read_to_string(out.join(".converter/proven.json"))
        .map_err(|_| "nothing was compared yet (convert with --run-old-app)".to_owned())?;
    let list: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "the list cannot be read".to_owned())?;
    let same = |kept: &str, now: Option<String>| now.is_some_and(|n| list[kept] == n.as_str());
    if !same("rust", stamp::generated(out)) {
        return Err("the generated code is not the code that was compared".into());
    }
    if list["rust"] != built().as_str() {
        return Err(
            "this program was not built from the code that was compared: build it again".into(),
        );
    }
    let named = list["source_folder"].as_str().unwrap_or_default();
    let source = source.unwrap_or(Path::new(named));
    if !same("source", stamp::source(source)) {
        return Err("the source folder is not there or is not the source that was compared".into());
    }
    Ok(text)
}

#[cfg(test)]
pub(crate) fn stamps(out: &Path, source: &Path) -> (String, String) {
    (
        stamp::generated(out).unwrap_or_default(),
        stamp::source(source).unwrap_or_default(),
    )
}

/// Every forwarded request reaches the old app from this computer, so the
/// front serves this computer only.
pub(crate) fn loopback_only(listen: SocketAddr) -> Result<(), String> {
    if listen.ip().to_canonical().is_loopback() {
        return Ok(());
    }
    Err(format!(
        "the front cannot be used: this app listens on {listen}, which others can reach. With an \
         old app behind it, it serves this computer only: set ADDR=127.0.0.1:<port>, or unset \
         CONV_OLD_APP. A proxy or tunnel in front of it is not allowed yet."
    ))
}

/// The router of this app, with the front before it where one is asked for.
pub fn front(router: axum::Router, listen: SocketAddr) -> Result<axum::Router, String> {
    let Some(old) = std::env::var_os("CONV_OLD_APP").filter(|v| !v.is_empty()) else {
        return Ok(router);
    };
    if !KARAN_REVIEWED_FRONT {
        println!(
            "CONV_OLD_APP is ignored: the front to the old app is switched off until its security \
             review. Routes that are not converted answer 501."
        );
        return Ok(router);
    }
    loopback_only(listen)?;
    let file = report_file(std::env::var("CONV_FRONT_REPORT").ok());
    let report = std::fs::read_to_string(&file)
        .map_err(|e| format!("the front cannot be used: {file}: {e}"))?;
    // The report lies in `.converter` of the project it is of.
    let out = Path::new(&file)
        .parent()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let source = std::env::var_os("CONV_FRONT_SOURCE").map(PathBuf::from);
    let proven = of_this_code(out, source.as_deref()).unwrap_or_else(|why| {
        println!("Front: nothing counts as proven: {why}. Every address goes to the old app.");
        String::new()
    });
    let old = old.to_string_lossy();
    let back = std::env::var("CONV_FRONT_OLD").unwrap_or_default();
    let says = std::env::var("CONV_FRONT_SAYS").is_ok_and(|v| v == "1");
    let front = Front::new(&old, &report, &proven, &back, says, Times::default())?;
    if front.old.port() == listen.port() {
        return Err("the front cannot be used: CONV_OLD_APP is the address of this app".into());
    }
    let (here, there) = front.counts();
    println!(
        "Front: {here} addresses answer in Rust (proven), {there} in the old app at http://{}. \
         Every other request goes to the old app. This computer only: a proxy or tunnel in front \
         of this app is not allowed yet.",
        front.old
    );
    front.lines().for_each(|line| println!("  {line}"));
    Ok(before(router, front))
}

pub(crate) fn before(router: axum::Router, front: Front) -> axum::Router {
    let front = Arc::new(front);
    axum::Router::new()
        .fallback_service(router)
        .layer(axum::middleware::from_fn(
            move |request: Request, next: Next| answer(front.clone(), request, next),
        ))
}

async fn answer(front: Arc<Front>, request: Request, next: Next) -> Response {
    let here = front.here(request.method(), request.uri().path());
    let (mut response, side) = match here {
        // What is refused here stays refused: nothing is asked twice.
        true => (next.run(request).await, "rust"),
        false => (pass(&front, request).await, "old"),
    };
    if front.says {
        response
            .headers_mut()
            .insert(SIDE, HeaderValue::from_static(side));
    }
    response
}

fn plain(status: StatusCode, text: &'static str) -> Response {
    let head = [(header::CONTENT_TYPE, "text/plain; charset=utf-8")];
    (status, head, text).into_response()
}

/// What is not passed on as a request, and the answer to it.
fn refusal(request: &Request) -> Option<Response> {
    let headers = request.headers();
    let tokens = |name: HeaderName| {
        headers
            .get_all(name)
            .iter()
            .flat_map(|v| v.to_str().unwrap_or("?").split(','))
            .map(|t| t.trim().to_ascii_lowercase())
            .collect::<Vec<_>>()
    };
    let upgrade = tokens(header::UPGRADE);
    let asks = tokens(header::CONNECTION).iter().any(|t| t == "upgrade");
    if request.method() == Method::CONNECT || (asks && upgrade.iter().any(|u| u != "h2c")) {
        return Some(plain(
            StatusCode::NOT_IMPLEMENTED,
            "Connection upgrades (WebSocket) are not passed on to the old app yet.",
        ));
    }
    let coded = tokens(header::TRANSFER_ENCODING);
    if !coded.is_empty() && (coded != ["chunked"] || headers.contains_key(header::CONTENT_LENGTH)) {
        return Some(plain(StatusCode::BAD_REQUEST, "Bad Request"));
    }
    if headers.get_all(header::CONTENT_LENGTH).iter().count() > 1 {
        return Some(plain(StatusCode::BAD_REQUEST, "Bad Request"));
    }
    let hosts = headers.get_all(header::HOST).iter().count();
    let other = request.uri().authority().is_some_and(|a| {
        headers
            .get(header::HOST)
            .is_none_or(|h| !h.as_bytes().eq_ignore_ascii_case(a.as_str().as_bytes()))
    });
    if hosts > 1 || other || (hosts == 0 && request.version() != Version::HTTP_10) {
        return Some(plain(StatusCode::BAD_REQUEST, "Bad Request"));
    }
    if request.uri().to_string().len() > URI_LIMIT {
        return Some(plain(StatusCode::URI_TOO_LONG, "URI Too Long"));
    }
    let size: usize = headers
        .iter()
        .map(|(n, v)| n.as_str().len() + v.len() + 4)
        .sum();
    (size > HEADER_LIMIT).then(|| {
        plain(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "Header Fields Too Large",
        )
    })
}

/// The headers of one connection are taken out, also those `Connection` names.
fn strip(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|t| t.trim().parse().ok())
        .filter(|n| *n != header::HOST && *n != header::CONTENT_LENGTH)
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in HOP {
        headers.remove(name);
    }
}

async fn pass(front: &Front, request: Request) -> Response {
    if let Some(refused) = refusal(&request) {
        return refused;
    }
    let (mut parts, body) = request.into_parts();
    strip(&mut parts.headers);
    let claimed: Vec<HeaderName> = parts
        .headers
        .keys()
        .filter(|n| claims(n.as_str()))
        .cloned()
        .collect();
    for name in claimed {
        parts.headers.remove(name);
    }
    if !parts.headers.contains_key(header::HOST)
        && let Ok(host) = HeaderValue::from_str(&front.old.to_string())
    {
        parts.headers.insert(header::HOST, host);
    }
    let request = Request::from_parts(parts, body);

    let away = || {
        plain(
            StatusCode::BAD_GATEWAY,
            "Bad Gateway: the old app did not answer.",
        )
    };
    // A connection of its own for each request: nothing is ever sent again.
    let connect = tokio::net::TcpStream::connect(front.old);
    let Ok(Ok(stream)) = tokio::time::timeout(front.times.connect, connect).await else {
        return away();
    };
    match tokio::time::timeout(front.times.answer, ask(stream, request)).await {
        Err(_) => plain(
            StatusCode::GATEWAY_TIMEOUT,
            "Gateway Timeout: the old app took too long.",
        ),
        Ok(None) => away(),
        Ok(Some((answer, link))) => answered(answer, link, front.times.idle).unwrap_or_else(away),
    }
}

/// The connection to the old app: dropped, it is closed.
struct Link(tokio::task::AbortHandle);

impl Drop for Link {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The request as the client of `hyper` sends it: the path alone, HTTP/1.1,
/// and chunked where no length was given (else `hyper` sends no body with a
/// `GET`).
fn outgoing(request: Request) -> Option<Request> {
    let (mut parts, body) = request.into_parts();
    let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    parts.uri = path.parse().ok()?;
    parts.version = Version::HTTP_11;
    parts.extensions.clear();
    if !parts.headers.contains_key(header::CONTENT_LENGTH) && !body.is_end_stream() {
        let chunked = HeaderValue::from_static("chunked");
        parts.headers.insert(header::TRANSFER_ENCODING, chunked);
    }
    let close = HeaderValue::from_static("close");
    parts.headers.insert(header::CONNECTION, close);
    Some(Request::from_parts(parts, body))
}

/// Sends the request and waits for the head of the answer; `hyper` writes the
/// body meanwhile.
async fn ask(
    stream: tokio::net::TcpStream,
    request: Request,
) -> Option<(hyper::Response<hyper::body::Incoming>, Link)> {
    let request = outgoing(request)?;
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(HEAD_LIMIT)
        .max_header_size(HEAD_LIMIT)
        .max_headers(HEADER_COUNT)
        .title_case_headers(false)
        .allow_obsolete_multiline_headers_in_responses(false)
        .allow_spaces_after_header_name_in_responses(false)
        .ignore_invalid_headers_in_responses(false)
        .handshake(hyper_util::rt::TokioIo::new(stream))
        .await
        .ok()?;
    let link = Link(tokio::spawn(connection).abort_handle());
    let answer = sender.send_request(request).await.ok()?;
    Some((answer, link))
}

/// The old app's answer as it goes to the client; `None` where it is not one.
fn answered(
    answer: hyper::Response<hyper::body::Incoming>,
    link: Link,
    idle: Duration,
) -> Option<Response> {
    let (head, mut body) = answer.into_parts();
    let mut headers = head.headers;
    // An upgrade was never asked for.
    if head.status == StatusCode::SWITCHING_PROTOCOLS {
        return None;
    }
    // Any other coding would be taken off the body without a word.
    let coded: Vec<&HeaderValue> = headers.get_all(header::TRANSFER_ENCODING).iter().collect();
    if !coded.is_empty() {
        match coded[..] {
            [one] if one.as_bytes().eq_ignore_ascii_case(b"chunked") => {}
            _ => return None,
        }
        // Where both are given, the chunks say where the body ends.
        headers.remove(header::CONTENT_LENGTH);
    }
    strip(&mut headers);
    let (pieces, passed) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        let _link = link;
        let read = async {
            loop {
                let next = tokio::time::timeout(idle, body.frame());
                let piece = match next.await {
                    Ok(None) => return,
                    // Trailers are not passed on.
                    Ok(Some(Ok(frame))) => match frame.into_data() {
                        Ok(data) => Ok(data),
                        Err(_) => continue,
                    },
                    // An early end is an error, so that a part is never taken
                    // for the whole.
                    _ => Err(std::io::Error::other("the old app stopped half way")),
                };
                let last = piece.is_err();
                if pieces.send(piece).await.is_err() || last {
                    return;
                }
            }
        };
        tokio::select! {
            // The client left: the old app is let go.
            () = pieces.closed() => {}
            () = read => {}
        }
    });
    let mut response = Response::new(Body::new(Passed(passed)));
    *response.status_mut() = head.status;
    *response.headers_mut() = headers;
    Some(response)
}

type Piece = std::io::Result<Bytes>;

/// The old app's answer, piece by piece. Its size is not told here, so that
/// nothing is added to the headers it sent.
struct Passed(Receiver<Piece>);

impl hyper::body::Body for Passed {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.0
            .poll_recv(context)
            .map(|piece| piece.map(|p| p.map(Frame::data)))
    }
}
