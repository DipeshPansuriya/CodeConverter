//! What "the same" means. Evened out: only ids, times, tokens and trace ids that
//! a side made itself, and the folder and port it ran on. A value that is set
//! stays different from one that is not, and equal ids stay equal within a run.
//! Never evened out: numbers that are ids, so who acted and error messages are
//! compared as they are.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::boxed::shown;

/// How much of a value a difference shows.
const SHOWN: usize = 60;
/// How many differences of one answer are said.
const MOST: usize = 4;
/// How much of the name of a key or a table is said.
const NAMED: usize = 80;

/// How a number is kept that a float or a 64-bit integer cannot hold as written.
const NUMBER: &str = "\u{1}number ";
/// The headers that are compared; no other header of an answer is read.
pub const HEADERS: [&str; 12] = [
    "content-type",
    "location",
    "www-authenticate",
    "set-cookie",
    "content-disposition",
    "cache-control",
    "content-security-policy",
    "strict-transport-security",
    "x-content-type-options",
    "x-frame-options",
    "access-control-allow-origin",
    "access-control-allow-credentials",
];
/// The name of a login of a run in [`Evener::new`]'s places.
pub(crate) const LOGIN: &str = "<login>";
/// Times this far from the run are compared by how far they are from it.
const NEAR: i64 = 2 * 86400;
/// The steps in which that distance is compared.
const STEP: i64 = 1800;

/// The rows of one database, by table, in the order they were written.
pub type Rows = BTreeMap<String, Vec<Value>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    /// Those of [`HEADERS`] that came.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// Evens out one run. Ids are numbered in the order they are first seen.
pub struct Evener {
    /// Text that differs only because of where this run was.
    places: Vec<(String, &'static str)>,
    /// Seconds since 1970 of the run.
    now: i64,
    ids: HashMap<String, usize>,
}

impl Evener {
    pub fn new(places: Vec<(String, &'static str)>, now: u64) -> Self {
        Self {
            places,
            now: i64::try_from(now).unwrap_or_default(),
            ids: HashMap::new(),
        }
    }

    fn id(&mut self, found: &str) -> String {
        let next = self.ids.len() + 1;
        let number = self.ids.entry(found.to_ascii_lowercase()).or_insert(next);
        format!("<id {number}>")
    }

    pub fn text(&mut self, text: &str) -> String {
        let mut text = text.to_string();
        for (place, name) in &self.places {
            // A token that is the whole text is compared by its claims.
            if *name != LOGIN || text != *place {
                text = text.replace(place.as_str(), name);
            }
        }
        if token(&text) {
            // One that cannot be read is compared as it is.
            return self.claims(&text).unwrap_or(text);
        }
        if let Some(time) = self.time(&text) {
            return time;
        }
        // Ids also inside longer text, such as an address.
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(at) = (0..rest.len()).find(|&at| guid(&rest.as_bytes()[at..])) {
            out.push_str(&rest[..at]);
            let found = rest[at..at + 36].to_string();
            out.push_str(&self.id(&found));
            rest = &rest[at + 36..];
        }
        out + rest
    }

    /// How far from the run a moment is, in words; `None` if it is not near.
    fn distance(&self, moment: i64) -> Option<String> {
        let apart = moment.checked_sub(self.now)?;
        if apart.abs() >= NEAR {
            return None;
        }
        Some(match (apart + STEP / 2).div_euclid(STEP) {
            0 => String::new(),
            steps => format!(" {:+} min", steps * STEP / 60),
        })
    }

    /// The header and claims of a signed token. The signature is not compared:
    /// the request with a changed one shows whether it is checked.
    fn claims(&mut self, token: &str) -> Option<String> {
        let mut parts = token.split('.').map(|p| {
            serde_json::from_slice::<Value>(&unbase64(p)?)
                .ok()
                .filter(Value::is_object)
        });
        let header = parts.next()??;
        let Value::Object(mut claims) = parts.next()?? else {
            return None;
        };
        let at = |v: Option<&Value>| v.and_then(Value::as_i64);
        // How long it is good for, whenever it was made.
        let start = at(claims.get("iat")).or_else(|| at(claims.get("nbf")));
        for name in ["iat", "nbf", "exp"] {
            let Some(moment) = at(claims.get(name)) else {
                continue;
            };
            let said = match start {
                Some(start) if name == "exp" => format!("{} s", moment.saturating_sub(start)),
                _ => match self.distance(moment) {
                    Some(far) => format!("<now{far}>"),
                    None => continue,
                },
            };
            claims.insert(name.into(), Value::String(said));
        }
        let claims = self.value(&Value::Object(claims), "");
        Some(format!("<token {header} {claims}>"))
    }

    /// `2026-01-31T10:11:12.5Z` near the run. What stays is how far from the run
    /// it is and how it was written: with `T` or a space, and its zone.
    fn time(&self, text: &str) -> Option<String> {
        let b = text.as_bytes();
        let shape = b"dddd-dd-dd";
        if b.len() < 16 || b.len() > 40 || !fits(&b[..10], shape) || !b"T ".contains(&b[10]) {
            return None;
        }
        let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
        let day = days(part(0, 4)?, part(5, 7)?, part(8, 10)?);
        if !fits(&b[11..16], b"dd:dd") {
            return None;
        }
        let seconds = text.get(17..19).and_then(|s| s.parse::<i64>().ok());
        let local = day * 86400 + part(11, 13)? * 3600 + part(14, 16)? * 60 + seconds.unwrap_or(0);
        let tail = &text[16..];
        let zone_at = tail.find(['Z', '+', '-']);
        let (clock, zone) = tail.split_at(zone_at.unwrap_or(tail.len()));
        if !clock
            .bytes()
            .all(|c| c.is_ascii_digit() || b":.".contains(&c))
        {
            return None;
        }
        let zone = match zone {
            "" => "no zone",
            "Z" => "Z",
            _ => "offset",
        };
        let offset = tail.get(zone_at.unwrap_or(tail.len())..).and_then(|z| {
            let sign = match z.get(..1)? {
                "+" => 1,
                "-" => -1,
                _ => return None,
            };
            let hours = z.get(1..3)?.parse::<i64>().ok()?;
            let minutes = z.get(z.len().checked_sub(2)?..)?.parse::<i64>().ok()?;
            Some(sign * (hours * 3600 + minutes * 60))
        });
        let far = self.distance(local - offset.unwrap_or(0))?;
        Some(format!("<time {} {zone}{far}>", char::from(b[10])))
    }

    pub fn value(&mut self, value: &Value, key: &str) -> Value {
        let key = key.to_ascii_lowercase();
        match value {
            Value::String(s) if !s.is_empty() && (key == "traceid" || key == "requestid") => {
                Value::String("<trace>".into())
            }
            // 32 digits are an id only where the name says so; a checksum is not.
            Value::String(s)
                if s.len() == 32
                    && s.bytes().all(|b| b.is_ascii_hexdigit())
                    && ["id", "guid", "stamp"].iter().any(|end| key.ends_with(end)) =>
            {
                Value::String(self.id(s))
            }
            Value::String(s) => Value::String(self.text(s)),
            // Seconds or milliseconds since 1970, near the run.
            Value::Number(n) => n
                .as_i64()
                .and_then(|n| self.distance(if n > 100_000_000_000 { n / 1000 } else { n }))
                .map_or_else(
                    || value.clone(),
                    |far| Value::String(format!("<time number{far}>")),
                ),
            Value::Array(all) => Value::Array(all.iter().map(|v| self.value(v, "")).collect()),
            Value::Object(all) => Value::Object(
                all.iter()
                    .map(|(k, v)| (k.clone(), self.value(v, k)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    pub fn reply(&mut self, reply: &Reply) -> Even {
        let headers = reply
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), self.text(value)))
            .collect();
        let body = if reply.body.is_empty() {
            Value::Null
        } else {
            match (exact(&reply.body), std::str::from_utf8(&reply.body)) {
                (Some(json), _) => self.value(&json, ""),
                (None, Ok(text)) => Value::String(self.text(text)),
                // Byte for byte.
                (None, Err(_)) => Value::String(format!(
                    "<bytes {}>",
                    reply
                        .body
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                )),
            }
        };
        Even {
            status: reply.status,
            headers,
            empty: reply.body.is_empty(),
            body,
        }
    }

    pub fn rows(&mut self, rows: &Rows) -> Rows {
        rows.iter()
            .map(|(table, all)| {
                let all = all.iter().map(|r| self.value(r, "")).collect();
                (table.clone(), all)
            })
            .collect()
    }
}

/// A reply after evening out.
#[derive(Debug, PartialEq)]
pub struct Even {
    pub status: u16,
    headers: BTreeMap<String, String>,
    empty: bool,
    body: Value,
}

fn fits(bytes: &[u8], shape: &[u8]) -> bool {
    bytes.len() == shape.len()
        && bytes.iter().zip(shape).all(|(&b, &s)| {
            if s == b'd' {
                b.is_ascii_digit()
            } else {
                b == s
            }
        })
}

fn guid(at: &[u8]) -> bool {
    at.len() >= 36
        && at[..36].iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// A JSON body with every number kept as it was written: a float would make two
/// long numbers one.
fn exact(body: &[u8]) -> Option<Value> {
    let value = serde_json::from_slice::<Value>(body).ok()?;
    let text = std::str::from_utf8(body).ok()?;
    let bytes = text.as_bytes();
    let (mut kept, mut copied, mut at, mut quoted) = (String::new(), 0, 0, false);
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if quoted => at += 1,
            b'"' => quoted = !quoted,
            b'-' | b'0'..=b'9' if !quoted => {
                let end = bytes[at..]
                    .iter()
                    .position(|c| !b"+-.eE0123456789".contains(c))
                    .map_or(bytes.len(), |n| at + n);
                let number = &text[at..end];
                // Text against text: a `Value` compared with `number` asks
                // whether it is that JSON string, which no number is.
                let same = serde_json::from_str::<Value>(number).is_ok_and(|v| {
                    let written = v.to_string();
                    written == number
                });
                if !same {
                    kept.push_str(&text[copied..at]);
                    kept.push_str(&format!("\"\\u0001number {number}\""));
                    copied = end;
                }
                at = end;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    if copied == 0 {
        return Some(value);
    }
    kept.push_str(&text[copied..]);
    serde_json::from_str(&kept).ok()
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for byte in text.trim_end_matches('=').bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        held = (held << 6) | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// A signed token: three parts of base64, the first a JSON header.
fn token(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_=+/".contains(&b))
        })
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let month = (month + 9) % 12;
    let of_year = (153 * month + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn hidden(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["password", "token", "secret", "hash", "salt"]
        .iter()
        .any(|w| name.contains(w))
}

fn short(value: &Value) -> String {
    let text = match value {
        Value::String(s) => s
            .strip_prefix(NUMBER)
            .map_or_else(|| value.to_string(), str::to_string),
        _ => value.to_string(),
    };
    let mut cut: String = plain(&text).chars().take(SHOWN).collect();
    if cut.len() < text.len() {
        cut.push_str("...");
    }
    cut
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "empty",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(s) if s.starts_with(NUMBER) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Text of an app as it is said: one line, without characters that turn it round.
pub fn plain(text: &str) -> String {
    let mut text = shown(text);
    text.retain(|c| !c.is_control());
    text
}

/// A name as it is said: the old app chooses it.
fn named(name: &str) -> String {
    plain(name).chars().take(NAMED).collect()
}

fn is_token(value: &Value) -> bool {
    value.as_str().is_some_and(|s| s.contains("<token "))
}

fn walk(at: &str, old: &Value, new: &Value, found: &mut Vec<String>) {
    if old == new || found.len() >= MOST {
        return;
    }
    let name = if at.is_empty() { "the body" } else { at };
    // The end of a long way down is what tells where it is.
    let below = |k: &str| {
        let whole = match at {
            "" => named(k),
            at => format!("{at}.{}", named(k)),
        };
        let cut = whole.chars().count().saturating_sub(2 * NAMED);
        whole.chars().skip(cut).collect::<String>()
    };
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in a {
                if found.len() >= MOST {
                    return;
                }
                match b.get(k) {
                    Some(other) => walk(&below(k), v, other, found),
                    None => found.push(format!("new has no key `{}`", below(k))),
                }
            }
            let room = MOST.saturating_sub(found.len());
            for k in b.keys().filter(|k| !a.contains_key(*k)).take(room) {
                found.push(format!("new has an extra key `{}`", below(k)));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                found.push(format!(
                    "{name}: old has {} entries, new {}",
                    a.len(),
                    b.len()
                ));
            }
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                walk(&format!("{at}[{i}]"), a, b, found);
            }
        }
        _ if kind(old) != kind(new) => found.push(format!(
            "{name}: old is {}, new is {}",
            kind(old),
            kind(new)
        )),
        _ if hidden(at) || is_token(old) || is_token(new) => {
            found.push(format!("{name}: differs (value not shown)"))
        }
        _ => found.push(format!("{name}: old {}, new {}", short(old), short(new))),
    }
}

/// What differs between two answers, in plain words; nothing if they are the
/// same.
pub fn replies(old: Option<&Even>, new: Option<&Even>) -> Vec<String> {
    let (old, new) = match (old, new) {
        (Some(old), Some(new)) => (old, new),
        (None, None) => return Vec::new(),
        (Some(_), None) => return vec!["new gave no answer".into()],
        (None, Some(_)) => return vec!["old gave no answer".into()],
    };
    let mut found = Vec::new();
    if old.status != new.status {
        found.push(format!("status: old {}, new {}", old.status, new.status));
        return found;
    }
    for name in HEADERS {
        let (a, b) = (old.headers.get(name), new.headers.get(name));
        if a != b {
            let said = |v: Option<&String>| {
                v.map_or_else(|| "none".into(), |v| short(&Value::String(v.clone())))
            };
            found.push(format!("header {name}: old {}, new {}", said(a), said(b)));
        }
    }
    if old.empty != new.empty {
        let which = if old.empty { "old" } else { "new" };
        found.push(format!("{which} has no body"));
    } else {
        walk("", &old.body, &new.body, &mut found);
    }
    found
}

/// What differs between the databases the two sides left.
pub fn rows(old: &Rows, new: &Rows) -> Vec<String> {
    let mut found = Vec::new();
    let none = Vec::new();
    let tables: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for table in tables {
        if found.len() >= MOST {
            break;
        }
        let a = old.get(table).unwrap_or(&none);
        let b = new.get(table).unwrap_or(&none);
        let table = named(table);
        if a.len() != b.len() {
            let what = if a.len() > b.len() {
                "a row was not written"
            } else {
                "a row too many"
            };
            found.push(format!(
                "table {table}: {what} (rows the requests touched: old {}, new {})",
                a.len(),
                b.len()
            ));
            continue;
        }
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            walk(&format!("table {table} row {}", i + 1), a, b, &mut found);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// 2026-12-23 12:00 UTC.
    const NOW: u64 = 1_798_027_200;

    fn even(value: &Value) -> Value {
        Evener::new(vec![("/made/up".into(), "<folder>")], NOW).value(value, "")
    }

    #[test]
    fn only_what_a_side_made_is_evened_out() {
        let a = json!({"id": "0f8fad5b-d9cb-469f-a165-70867728950e", "at": "2026-12-23T11:59:01.5Z",
                       "again": "0f8fad5b-d9cb-469f-a165-70867728950e", "traceId": "abc",
                       "path": "in /made/up/x"});
        let b = json!({"id": "7c9e6679-7425-40de-944b-e07fc1f90ae7", "at": "2026-12-23T12:00:13Z",
                       "again": "7c9e6679-7425-40de-944b-e07fc1f90ae7", "traceId": "def",
                       "path": "in /made/up/x"});
        assert_eq!(even(&a), even(&b));
        for (a, b) in [
            // Who acted, when the id is a number.
            (json!({"createdBy": 1}), json!({"createdBy": 2})),
            // Set against not set.
            (json!({"at": "2026-12-23T10:00:00Z"}), json!({"at": null})),
            // A time that is not of this run.
            (json!("2001-02-03T04:05:06Z"), json!("2001-02-03T04:05:07Z")),
            (
                json!("2026-12-23T10:00:00Z"),
                json!("2026-12-23T10:00:00+05:30"),
            ),
            (json!({"error": "made-up"}), json!({"error": "Made-up"})),
        ] {
            assert_ne!(even(&a), even(&b), "{a} {b}");
        }
        // Two ids that were equal on one side must be equal on the other.
        let one = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let two = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
        assert_ne!(even(&json!([one, one])), even(&json!([one, two])));
    }

    #[test]
    fn a_secret_that_differs_is_not_shown() {
        let row = |hash: &str| Rows::from([("Users".into(), vec![json!({"PasswordHash": hash})])]);
        let said = rows(&row("made-up-a"), &row("made-up-b")).join(" ");
        assert!(
            said.contains("value not shown") && !said.contains("made-up-a"),
            "{said}"
        );
    }

    fn said(old: &[u8], new: &[u8]) -> Vec<String> {
        let even = |body: &[u8]| {
            let reply = Reply {
                status: 200,
                headers: BTreeMap::new(),
                body: body.to_vec(),
            };
            Evener::new(Vec::new(), NOW).reply(&reply)
        };
        replies(Some(&even(old)), Some(&even(new)))
    }

    fn base64(bytes: &[u8]) -> String {
        const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let mut all = [0u8; 3];
            all[..chunk.len()].copy_from_slice(chunk);
            let n = u32::from_be_bytes([0, all[0], all[1], all[2]]);
            for i in 0..=chunk.len() {
                out.push(char::from(SET[(n >> (18 - 6 * i)) as usize & 63]));
            }
        }
        out
    }

    fn signed(claims: &Value, alg: &str, signature: &str) -> Vec<u8> {
        let part = |v: &Value| base64(v.to_string().as_bytes());
        let header = json!({"alg": alg, "typ": "JWT"});
        format!(
            r#"{{"jwt":"{}.{}.{signature}"}}"#,
            part(&header),
            part(claims)
        )
        .into_bytes()
    }

    /// N12: "proven same" for answers that differ.
    #[test]
    fn answers_that_differ_are_not_the_same() {
        let token = |sub: &str, life: u64| {
            signed(
                &json!({"sub": sub, "iat": NOW, "exp": NOW + life}),
                "HS256",
                "c2ln",
            )
        };
        let hour = |later: u64| format!(r#"{{"expiresAt":{}}}"#, NOW + later).into_bytes();
        let pairs: [(&str, Vec<u8>, Vec<u8>); 8] = [
            (
                "a big number",
                br#"{"n":123456789012345678901234567890}"#.to_vec(),
                br#"{"n":123456789012345678901234567891}"#.to_vec(),
            ),
            (
                "a long decimal",
                br#"[0.1000000000000000000001]"#.to_vec(),
                br#"[0.1000000000000000000002]"#.to_vec(),
            ),
            ("bytes", vec![0xff, 1], vec![0xfe, 1]),
            ("claims", token("made-up-a", 3600), token("made-up-b", 3600)),
            (
                "token life",
                token("made-up-a", 3600),
                token("made-up-a", 86400),
            ),
            (
                "no signature",
                token("made-up-a", 3600),
                signed(
                    &json!({"sub": "made-up-a", "iat": NOW, "exp": NOW + 3600}),
                    "none",
                    "x",
                ),
            ),
            (
                "a 32 digit sum",
                br#"{"sum":"0123456789abcdef0123456789abcdef"}"#.to_vec(),
                br#"{"sum":"fedcba9876543210fedcba9876543210"}"#.to_vec(),
            ),
            ("expiry", hour(3600), hour(86400)),
        ];
        for (what, old, new) in pairs {
            assert!(!said(&old, &new).is_empty(), "{what}");
        }
        // What each side makes itself still passes.
        assert_eq!(
            said(
                br#"{"userId":"0123456789abcdef0123456789abcdef","n":5}"#,
                br#"{"userId":"fedcba9876543210fedcba9876543210","n":5}"#
            ),
            Vec::<String>::new()
        );
        let other = signed(
            &json!({"sub": "made-up-a", "iat": NOW + 3, "exp": NOW + 3603}),
            "HS256",
            "b3RoZXI",
        );
        assert_eq!(
            said(&token("made-up-a", 3600), &other),
            Vec::<String>::new()
        );
        let shown = said(&token("made-up-a", 3600), &token("made-up-b", 3600)).join(" ");
        assert!(!shown.contains("made-up-"), "{shown}");
    }

    /// N11: the old app's text cannot grow the result without end.
    #[test]
    fn what_is_said_about_an_answer_is_short() {
        let long = "k".repeat(20_000);
        let body = |prefix: &str| {
            let all: Vec<String> = (0..4000)
                .map(|n| format!(r#""{prefix}{long}{n}":1"#))
                .take(50)
                .collect();
            format!("{{{}}}", all.join(",")).into_bytes()
        };
        let found = said(&body("a"), &body("b"));
        assert!(found.len() <= MOST, "{}", found.len());
        assert!(found.iter().map(String::len).sum::<usize>() < 2000);
        let many = |v: u8| {
            let all: Vec<String> = (0..4000).map(|n| format!(r#""k{n}":{v}"#)).collect();
            format!("{{{}}}", all.join(",")).into_bytes()
        };
        assert_eq!(said(&many(1), &many(2)).len(), MOST);
        let table = |t: &str| Rows::from([(t.to_string(), vec![json!(1)])]);
        assert!(rows(&table(&long), &Rows::new()).join("").len() < 500);
    }

    /// N14: text direction characters can make a line read as another.
    #[test]
    fn no_direction_character_is_said() {
        let body = |v: &str| format!("{{\"a\u{202e}b\":\"{v}\u{2066}\"}}").into_bytes();
        let found = said(&body("x"), &body("y")).join(" ");
        let table = Rows::from([("t\u{200f}".to_string(), vec![json!(1)])]);
        let found = found + &rows(&table, &Rows::new()).join(" ");
        assert!(
            found.contains("ab") && found.contains("table t:"),
            "{found:?}"
        );
        for c in ['\u{202e}', '\u{2066}', '\u{200f}'] {
            assert!(!found.contains(c), "{found:?}");
        }
    }

    /// Only a number that cannot be kept as written is kept as text.
    #[test]
    fn a_number_that_can_be_kept_stays_a_number() {
        let kept = br#"{"a":5,"b":-1,"c":1.5,"d":"5"}"#;
        assert_eq!(
            exact(kept),
            Some(json!({"a": 5, "b": -1, "c": 1.5, "d": "5"}))
        );
        let long = exact(br#"[123456789012345678901234567890]"#).unwrap();
        assert!(
            long[0]
                .as_str()
                .unwrap()
                .ends_with("123456789012345678901234567890")
        );
    }
}
