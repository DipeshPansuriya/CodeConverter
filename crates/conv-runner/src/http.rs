//! One request to an app in a box, on this computer. A plain socket: no proxy
//! variable is read and no redirect is followed. Time and size are capped.

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crate::judge::{self, Reply};

/// How long one request may take, and how much of an answer is read.
const PATIENCE: Duration = Duration::from_secs(10);
const MAX_ANSWER: usize = 1024 * 1024;

/// `path` and `login`, a whole header line, are written as they are: the caller
/// passes only visible ASCII and spaces.
pub fn send(
    port: u16,
    method: &str,
    path: &str,
    login: Option<&str>,
    body: Option<&str>,
) -> io::Result<Reply> {
    exchange(port, method, path, login, body).map(|(reply, _)| reply)
}

/// As [`send`], and the cookies that the answer sets, as a `Cookie` header has
/// them. It is a login: it is used and never kept or shown.
pub fn exchange(
    port: u16,
    method: &str,
    path: &str,
    login: Option<&str>,
    body: Option<&str>,
) -> io::Result<(Reply, Option<String>)> {
    let plain = |t: &str| t.chars().all(|c| c.is_ascii_graphic() || c == ' ');
    if !(plain(method) && plain(path) && !path.contains(' ') && login.is_none_or(plain)) {
        return Err(io::Error::other("not a request"));
    }
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
         Connection: close\r\n"
    );
    if let Some(login) = login {
        request.push_str(&format!("{login}\r\n"));
    }
    if let Some(body) = body {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    } else if method != "GET" {
        request.push_str("Content-Length: 0\r\n");
    }
    request.push_str("\r\n");
    request.push_str(body.unwrap_or_default());

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(request.as_bytes())?;
    let started = Instant::now();
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        if bytes.len() > MAX_ANSWER || started.elapsed() >= PATIENCE {
            return Err(io::Error::other("the answer is too large or too slow"));
        }
        match stream.read(&mut buffer)? {
            0 => break,
            n => bytes.extend_from_slice(&buffer[..n]),
        }
    }
    let reply = parse(&bytes).ok_or_else(|| io::Error::other("not an HTTP answer"))?;
    Ok((reply, set_cookies(&bytes)))
}

fn parse(bytes: &[u8]) -> Option<Reply> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&bytes[..end]);
    let mut lines = head.lines();
    let mut first = lines.next()?.split(' ');
    if !first.next()?.starts_with("HTTP/") {
        return None;
    }
    let status = first.next()?.parse().ok()?;
    let mut headers = BTreeMap::new();
    let mut chunked = false;
    let mut cookies = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let name = name.to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "content-type" => {
                let kind = value.split(';').next().unwrap_or_default().trim();
                headers.insert(name, kind.to_ascii_lowercase());
            }
            "set-cookie" => cookies.push(cookie(value)),
            // Who answered, where a front says so.
            "x-conv-side" => {
                headers.insert(name, value.to_string());
            }
            "transfer-encoding" => chunked |= value.eq_ignore_ascii_case("chunked"),
            _ if judge::HEADERS.contains(&name.as_str()) => {
                headers.insert(name, value.to_string());
            }
            _ => {}
        }
    }
    if !cookies.is_empty() {
        cookies.sort();
        headers.insert("set-cookie".into(), cookies.join(" | "));
    }
    let body = &bytes[end + 4..];
    let body = if chunked { joined(body) } else { body.to_vec() };
    Some(Reply {
        status,
        headers,
        body,
    })
}

/// `name=value` of each cookie that is set to something.
fn set_cookies(bytes: &[u8]) -> Option<String> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&bytes[..end]);
    let pairs: Vec<&str> = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, value)| value.split(';').next())
        .map(str::trim)
        .filter(|pair| pair.split_once('=').is_some_and(|(_, v)| !v.is_empty()))
        .collect();
    let all = pairs.join("; ");
    (!all.is_empty() && all.len() < 8192 && all.chars().all(|c| c.is_ascii_graphic() || c == ' '))
        .then_some(all)
}

/// A cookie's name and its marks. Its value is not kept, nor the date it ends.
fn cookie(line: &str) -> String {
    let mut parts = line.split(';').map(str::trim);
    let name = parts.next().unwrap_or_default();
    let name = name.split('=').next().unwrap_or_default().to_string();
    let mut marks: Vec<String> = parts
        .map(str::to_ascii_lowercase)
        .map(|p| match p.strip_prefix("expires=") {
            Some(_) => "expires".into(),
            None => p,
        })
        .filter(|p| !p.is_empty())
        .collect();
    marks.sort();
    marks.insert(0, name);
    marks.join("; ")
}

/// The pieces of a chunked body; what was cut off is left out.
fn joined(mut rest: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&rest[..end])
            .ok()
            .and_then(|s| usize::from_str_radix(s.split(';').next()?.trim(), 16).ok());
        let after = &rest[end + 2..];
        match size {
            Some(size @ 1..) if size <= after.len() => {
                all.extend_from_slice(&after[..size]);
                rest = after.get(size + 2..).unwrap_or_default();
            }
            _ => break,
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N12: cookies and security headers are read; a cookie's value is not kept.
    #[test]
    fn cookies_and_security_headers_are_kept() {
        let reply = parse(
            b"HTTP/1.1 200 OK\r\nSet-Cookie: b=made-up-secret; Path=/; HttpOnly\r\n\
              set-cookie: a=1; Max-Age=60; Expires=Wed, 23 Dec 2026 12:00:00 GMT\r\n\
              X-Frame-Options: DENY\r\n\r\n",
        )
        .unwrap();
        assert_eq!(
            reply.headers["set-cookie"],
            "a; expires; max-age=60 | b; httponly; path=/"
        );
        assert_eq!(reply.headers["x-frame-options"], "DENY");
    }
}
