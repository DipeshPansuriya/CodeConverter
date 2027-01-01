//! The login check of a FastAPI project, written by the tool from the functions
//! of its dependency chain. The settings are read from the environment at
//! start; no secret stands in this file. The `.env` file of the original is not
//! read. Compared with the running RealWorld sample (row 3035): no token was
//! taken here that Python refused; some it takes are refused here.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::HeaderMap;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD as B64};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};

use crate::conv_db::{Row, Session, Val};
use crate::conv_py::reply;
use crate::conv_routes::http_error;

type Refusal = (u16, &'static str);

/// What one settings class reads.
pub struct Source {
    /// The value of the environment selector that picks this class.
    pub when: &'static str,
    pub secret: &'static str,
    pub prefix: &'static str,
    pub prefix_default: Option<&'static str>,
}

pub struct Rules {
    /// The environment name and default of the class selector, if there is one.
    pub selector: Option<(&'static str, &'static str)>,
    pub sources: &'static [Source],
    pub header: &'static str,
    pub missing: Refusal,
    pub malformed: Refusal,
    pub other_prefix: Refusal,
    pub bad_token: Refusal,
    pub no_user: Refusal,
    /// The claim that names the user, and the query that loads them.
    pub claim: &'static str,
    pub query: &'static str,
}

struct Settings {
    secret: String,
    prefix: String,
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

/// The variable of this name in any case, as pydantic reads it.
fn variable(name: &str) -> Option<String> {
    let mut all = std::env::vars_os().filter(|(n, _)| n.eq_ignore_ascii_case(name));
    all.next().and_then(|(_, v)| v.into_string().ok())
}

fn stop(why: &str) -> ! {
    eprintln!("the settings are not complete: {why}");
    std::process::exit(1)
}

fn settings(rules: &Rules) -> &'static Settings {
    SETTINGS.get_or_init(|| {
        let when = match rules.selector {
            Some((name, default)) => variable(name).unwrap_or_else(|| default.into()),
            None => String::new(),
        };
        let Some(source) = rules.sources.iter().find(|s| s.when == when) else {
            stop("the environment selector has a value that is not known")
        };
        let secret = match variable(source.secret) {
            Some(value) if !value.is_empty() => value,
            _ => stop(&format!("{} is not set", source.secret)),
        };
        // PyJWT refuses a public key as an HMAC secret.
        if secret.contains("-----BEGIN") || secret.starts_with("ssh-") {
            stop(&format!("{} holds a public key", source.secret));
        }
        let prefix = variable(source.prefix)
            .or_else(|| source.prefix_default.map(str::to_owned))
            .unwrap_or_else(|| stop(&format!("{} is not set", source.prefix)));
        Settings { secret, prefix }
    })
}

/// Stops the start when a required value is missing.
pub fn start(rules: &Rules) {
    settings(rules);
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn mac(key: &str, signed: &str) -> Option<Hmac<sha2::Sha256>> {
    let mut mac = <Hmac<sha2::Sha256>>::new_from_slice(key.as_bytes()).ok()?;
    mac.update(signed.as_bytes());
    Some(mac)
}

fn segment(text: &str) -> Option<Vec<u8>> {
    B64.decode(text).ok().or_else(|| URL_SAFE.decode(text).ok())
}

/// `int(claim)`; None where it is no whole number.
fn whole(claim: &Value) -> Option<i64> {
    match claim {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `jwt.decode(token, key, algorithms=["HS256"])` of PyJWT 2 with no option:
/// the signature, then `iat`, `nbf`, `exp`, and no `aud` since none is asked.
pub fn decode(token: &str, key: &str, now: i64) -> Option<serde_json::Map<String, Value>> {
    let (signed, signature) = token.rsplit_once('.')?;
    let (header, payload) = signed.split_once('.')?;
    let header: Value = serde_json::from_slice(&segment(header)?).ok()?;
    let header = header.as_object()?;
    if header.get("alg").and_then(Value::as_str) != Some("HS256")
        || header.get("b64") == Some(&Value::Bool(false))
        || header.get("kid").is_some_and(|k| !k.is_string())
    {
        return None;
    }
    let payload = segment(payload)?;
    mac(key, signed)?.verify_slice(&segment(signature)?).ok()?;
    let payload: Value = serde_json::from_slice(&payload).ok()?;
    let Value::Object(claims) = payload else {
        return None;
    };
    if claims.get("iat").is_some_and(|v| whole(v).is_none()) {
        return None;
    }
    if let Some(v) = claims.get("nbf")
        && whole(v)? > now
    {
        return None;
    }
    if let Some(v) = claims.get("exp")
        && whole(v)? <= now
    {
        return None;
    }
    if claims.get("aud").is_some_and(truthy) {
        return None;
    }
    Some(claims)
}

/// A JSON string as Python writes it with `ensure_ascii`.
fn ascii(text: &str) -> String {
    let mut out = String::new();
    for c in json!(text).to_string().chars() {
        if c <= '~' {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// `jwt.encode` of `{claim: name, "exp": ..., "sub": subject}`.
pub fn token(rules: &Rules, claim: &str, name: &str, subject: &str, seconds: i64) -> String {
    let header = B64.encode(br#"{"typ":"JWT","alg":"HS256"}"#);
    // The claims in PyJWT's order and escaping, so the same bytes are signed.
    let body = format!(
        "{{{}:{},\"exp\":{},\"sub\":{}}}",
        ascii(claim),
        ascii(name),
        now().saturating_add(seconds),
        ascii(subject)
    );
    let signed = format!("{header}.{}", B64.encode(body));
    let signature = mac(&settings(rules).secret, &signed)
        .map(|m| B64.encode(m.finalize().into_bytes()))
        .unwrap_or_default();
    format!("{signed}.{signature}")
}

fn refuse(refusal: Refusal) -> Response {
    http_error(refusal.0, refusal.1.to_owned())
}

/// The token the header holds; None where there is no header or it is empty.
/// `value.split(" ")` must give exactly the prefix and the token.
fn from_header<'a>(rules: &Rules, value: &'a str, prefix: &str) -> Result<&'a str, Response> {
    let parts: Vec<&str> = value.split(' ').collect();
    let [word, token] = parts[..] else {
        return Err(refuse(rules.malformed));
    };
    if word != prefix {
        return Err(refuse(rules.other_prefix));
    }
    Ok(token)
}

/// The user of the request. None only where the login is optional and the
/// request holds no token.
pub async fn user(
    rules: &Rules,
    session: &mut Session,
    headers: &HeaderMap,
    required: bool,
) -> Result<Option<Row>, Response> {
    let settings = settings(rules);
    // Starlette reads header bytes as latin-1.
    let value: String = headers
        .get(rules.header)
        .map(|v| v.as_bytes().iter().map(|b| char::from(*b)).collect())
        .unwrap_or_default();
    if value.is_empty() {
        return if required {
            Err(refuse(rules.missing))
        } else {
            Ok(None)
        };
    }
    let token = from_header(rules, &value, &settings.prefix)?;
    if token.is_empty() && !required {
        return Ok(None);
    }
    let name = decode(token, &settings.secret, now())
        .and_then(|mut claims| match claims.remove(rules.claim) {
            Some(Value::String(name)) => Some(name),
            _ => None,
        })
        .ok_or_else(|| refuse(rules.bad_token))?;
    let rows = session
        .fetch(rules.query, &[Val::Text(Some(name))])
        .await
        .map_err(|e| crate::py_db::failed(e).0)?;
    match rows.into_iter().next() {
        Some(row) => Ok(Some(row)),
        None => Err(refuse(rules.no_user)),
    }
}
