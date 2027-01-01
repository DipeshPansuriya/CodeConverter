use axum::Json;
use axum::extract::{FromRequest, Request};
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub kind: &'static str,
    pub message: String,
    /// What the C# exception keeps for its error handler. Sent only by the
    /// error handler, where one is converted.
    pub value: Option<Box<serde_json::Value>>,
}

pub type AppResult<T> = Result<T, AppError>;

/// What sends a request to its handler. Each request has one method, written
/// beside its handler.
#[derive(Debug, Clone, Default)]
pub struct Sender {
    /// Where the handlers' services come from.
    pub scope: Scope,
}

impl Sender {
    pub fn new(scope: Scope) -> Self {
        Self { scope }
    }
}

/// The objects made so far: one scope for each request.
#[derive(Debug, Clone, Default)]
pub struct Scope(std::sync::Arc<std::sync::Mutex<Made>>);

type Made = std::collections::HashMap<std::any::TypeId, std::sync::Arc<dyn std::any::Any + Send + Sync>>;

impl Scope {
    fn made(&self) -> std::sync::MutexGuard<'_, Made> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The object of this type, made at the first use. It is made outside
    /// the lock, as making it may take others.
    pub fn get<T: Send + Sync + 'static>(
        &self,
        make: impl FnOnce() -> AppResult<T>,
    ) -> AppResult<std::sync::Arc<T>> {
        let key = std::any::TypeId::of::<T>();
        let found = self.made().get(&key).cloned();
        let one = match found {
            Some(one) => one,
            None => {
                let new: std::sync::Arc<dyn std::any::Any + Send + Sync> = std::sync::Arc::new(make()?);
                self.made().entry(key).or_insert(new).clone()
            }
        };
        one.downcast().map_err(|_| AppError::internal("Service"))
    }
}

/// The singletons: one for the whole program.
pub fn singletons() -> &'static Scope {
    static ONE: std::sync::LazyLock<Scope> = std::sync::LazyLock::new(Scope::default);
    &ONE
}

/// Stands for a C# type no rule maps, in the signature of a stub only.
#[derive(Debug, Clone)]
pub struct Unmapped;

/// One failed rule of a validator, as FluentValidation gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValidationFailure {
    #[serde(rename = "PropertyName")]
    pub property_name: String,
    #[serde(rename = "ErrorMessage")]
    pub error_message: String,
}

impl AppError {
    pub fn new(status: StatusCode, kind: &'static str, message: impl Into<String>) -> Self {
        Self { status, kind, message: message.into(), value: None }
    }
    pub fn with_value(mut self, value: serde_json::Value) -> Self {
        self.value = Some(Box::new(value));
        self
    }
    /// What FluentValidation throws: 500, unless an error handler says more.
    pub fn validation(failures: Vec<ValidationFailure>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "ValidationException", "")
            .with_value(serde_json::to_value(failures).unwrap_or_default())
    }
    pub fn internal(kind: &'static str) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, kind, "")
    }
    pub fn not_converted(code: &'static str) -> Self {
        Self::new(StatusCode::NOT_IMPLEMENTED, code, "not converted")
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!(kind = self.kind, message = %self.message, "request failed");
        }
        let mut response = problem(self.status);
        response.extensions_mut().insert(Thrown {
            kind: self.kind,
            status: self.status,
            value: self.value.map(|v| std::sync::Arc::new(*v)),
        });
        response
    }
}

/// What was thrown, kept with the response for an error handler.
#[derive(Clone)]
pub struct Thrown {
    pub kind: &'static str,
    pub status: StatusCode,
    pub value: Option<std::sync::Arc<serde_json::Value>>,
}

/// `{"errors":..}` as the error handler of the original writes it.
pub fn error_body(status: StatusCode, errors: String) -> Response {
    let body = format!("{{\"errors\":{errors}}}");
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

/// The failures by field, in the order each field is first met; `None` when
/// they were not kept.
pub fn grouped(failures: &serde_json::Value, field: fn(&str) -> String, distinct: bool) -> Option<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for failure in failures.as_array()? {
        let key = field(failure.get("PropertyName")?.as_str()?);
        let message = failure.get("ErrorMessage")?.as_str()?.to_string();
        let at = groups.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        let messages = &mut groups.get_mut(at)?.1;
        if !distinct || !messages.contains(&message) {
            messages.push(message);
        }
    }
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let parts: Vec<String> = groups
        .iter()
        .map(|(key, messages)| {
            let all: Vec<String> = messages.iter().map(|m| text(m)).collect();
            format!("{}:[{}]", text(key), all.join(","))
        })
        .collect();
    Some(format!("{{{}}}", parts.join(",")))
}

/// The last part of a property path, its first letter in lower case.
pub fn camel_field(path: &str) -> String {
    let name = path.rsplit('.').next().unwrap_or(path);
    let mut rest = name.chars();
    let Some(first) = rest.next() else {
        return String::new();
    };
    let mut lower = first.to_lowercase();
    let first = match (lower.next(), lower.next()) {
        (Some(one), None) if first.len_utf16() == 1 => one,
        _ => first,
    };
    format!("{first}{}", rest.as_str())
}

pub fn problem(status: StatusCode) -> Response {
    let body = serde_json::json!({
        "title": status.canonical_reason().unwrap_or(""),
        "status": status.as_u16(),
    });
    (status, [(header::CONTENT_TYPE, "application/problem+json")], body.to_string()).into_response()
}

pub fn json<T: Serialize>(status: StatusCode, value: &T) -> AppResult<Response> {
    let bytes = net_json::to_vec(value).map_err(|_| AppError::internal("Serialize"))?;
    Ok((status, [(header::CONTENT_TYPE, "application/json; charset=utf-8")], bytes).into_response())
}

/// `return value;` and `Ok(value)`: a null value is 204, as in ASP.NET.
pub fn ok<T: Serialize>(value: &T) -> AppResult<Response> {
    let bytes = net_json::to_vec(value).map_err(|_| AppError::internal("Serialize"))?;
    if bytes == b"null" {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok(([(header::CONTENT_TYPE, "application/json; charset=utf-8")], bytes).into_response())
}

/// A `string` result is plain text in ASP.NET, not JSON.
pub fn text(value: Option<String>) -> Response {
    match value {
        Some(s) => {
            let kept = StringResult(std::sync::Arc::from(s.as_str()));
            let mut response = s.into_response();
            response.extensions_mut().insert(kept);
            response
        }
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// The string of a `string` result, for the choice by `Accept`.
#[derive(Clone)]
pub struct StringResult(std::sync::Arc<str>);

/// A `string` result of a controller, written as the formatter ASP.NET takes
/// for the request: plain text unless JSON is asked for first.
pub fn by_accept(headers: &axum::http::HeaderMap, response: Response) -> Response {
    let values = headers.get_all(header::ACCEPT).iter();
    let Ok(values) = values.map(|v| std::str::from_utf8(v.as_bytes())).collect::<Result<Vec<_>, _>>() else {
        // Kestrel refuses a header that is no UTF-8.
        return StatusCode::BAD_REQUEST.into_response();
    };
    match accepted(&values.join(",")) {
        Ok(Some(kind)) => as_json(response, kind),
        Ok(None) => response,
        Err(()) if response.extensions().get::<StringResult>().is_none() => response,
        Err(()) => AppError::not_converted("BE-X007").into_response(),
    }
}

/// The JSON type an `Accept` value asks for before plain text; `Err` for a
/// writing that is not read here.
fn accepted(header: &str) -> Result<Option<&'static str>, ()> {
    let token = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    let mut ranges: Vec<(f64, bool, String, String)> = Vec::new();
    // A quoted text could hold the separators.
    if header.contains('\\') || header.split('"').skip(1).step_by(2).any(|q| q.contains([',', ';'])) {
        return Err(());
    }
    'entry: for entry in header.split(',') {
        let mut parts = entry.split(';');
        let Some((kind, sub)) = parts.next().and_then(|m| m.split_once('/')) else { continue };
        let (kind, sub) = (kind.trim().to_ascii_lowercase(), sub.trim().to_ascii_lowercase());
        if !token(&kind) || !token(&sub) {
            continue;
        }
        let (mut quality, mut given, mut narrowed) = (1.0, false, false);
        for part in parts {
            let Some((name, value)) = part.split_once('=') else { continue 'entry };
            let (name, value) = (name.trim(), value.trim());
            if name.eq_ignore_ascii_case("q") && !given {
                let value = value.trim_matches('"');
                if !value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    continue 'entry;
                }
                let Ok(read) = value.parse::<f64>() else { continue 'entry };
                (quality, given) = (read, true);
            } else if !given {
                // Before `q`: a part of the type, which no formatter has.
                narrowed = true;
            }
        }
        ranges.push((quality, narrowed, kind, sub));
    }
    if ranges.iter().any(|(_, _, kind, sub)| kind == "*" && sub == "*") {
        return Ok(None);
    }
    ranges.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, narrowed, kind, sub) in &ranges {
        if *narrowed {
            continue;
        }
        let (kind, sub) = (kind.as_str(), sub.as_str());
        if matches!(kind, "*" | "text") && matches!(sub, "*" | "plain") {
            return Ok(None);
        }
        if matches!(kind, "*" | "application") && matches!(sub, "*" | "json") {
            return Ok(Some("application/json; charset=utf-8"));
        }
        if matches!(kind, "*" | "text") && sub == "json" {
            return Ok(Some("text/json; charset=utf-8"));
        }
    }
    Ok(None)
}

/// A string result as JSON; any other response as it is.
pub fn as_json(response: Response, kind: &'static str) -> Response {
    let Some(StringResult(text)) = response.extensions().get::<StringResult>().cloned() else {
        return response;
    };
    let (mut head, _) = response.into_parts();
    head.headers.remove(header::CONTENT_LENGTH);
    head.headers.insert(header::CONTENT_TYPE, axum::http::HeaderValue::from_static(kind));
    Response::from_parts(head, axum::body::Body::from(quoted(&text)))
}

/// A JSON string as the encoder of ASP.NET writes it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || (c.is_whitespace() && c != ' ') || u32::from(c) > 0xFFFF => {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One value an action binds: its name, the values sent, whether it may be
/// left empty, and whether a value can be read.
pub struct Bound<'a> {
    pub name: &'static str,
    pub values: Vec<&'a str>,
    pub nullable: bool,
    pub read: fn(&str) -> bool,
}

/// The answer of `[ApiController]` when a route or query value cannot be read:
/// every such value, by name, before the action runs.
pub fn unread(bound: &[Bound<'_>]) -> Option<Response> {
    let mut errors: Vec<(&str, String)> = Vec::new();
    for one in bound {
        let Some(first) = one.values.first() else { continue };
        let blank = first.trim().is_empty();
        if (blank && one.nullable) || (!blank && (one.read)(first)) {
            continue;
        }
        let sent = one.values.join(",");
        let what = if sent.trim().is_empty() { "is invalid" } else { "is not valid" };
        errors.push((one.name, format!("The value '{sent}' {what}.")));
    }
    if errors.is_empty() {
        return None;
    }
    errors.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let errors: Vec<String> = errors.iter().map(|(name, message)| format!("{}:[{}]", quoted(name), quoted(message))).collect();
    let body = format!(
        "{{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"One or more validation errors occurred.\",\"status\":400,\"errors\":{{{}}},\"traceId\":\"00-{:016x}{:016x}-{:016x}-00\"}}",
        errors.join(","),
        random(),
        random(),
        random(),
    );
    let kind = [(header::CONTENT_TYPE, "application/problem+json; charset=utf-8")];
    Some((StatusCode::BAD_REQUEST, kind, body).into_response())
}

/// A number that differs each time, for a trace id only: not a secret.
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// `Redirect` (302) and `RedirectPermanent` (301).
pub fn redirect(status: StatusCode, location: &str) -> Response {
    (status, [(header::LOCATION, location.to_string())]).into_response()
}

pub struct AppJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for AppJson<T> {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(JsonRejection::MissingJsonContentType(_)) => {
                Err(problem(StatusCode::UNSUPPORTED_MEDIA_TYPE))
            }
            Err(_) => Err(problem(StatusCode::BAD_REQUEST)),
        }
    }
}

/// A body before it is read, with the names in the query.
pub struct RawBody {
    bytes: axum::body::Bytes,
    query: Vec<String>,
}

impl<S: Send + Sync> FromRequest<S> for RawBody {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let kind = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let kind = kind.unwrap_or("").to_ascii_lowercase();
        let mut parts = kind.split(';').map(str::trim);
        let kind = parts.next().unwrap_or("");
        let json = kind == "application/json" || kind == "text/json" || (kind.starts_with("application/") && kind.ends_with("+json"));
        // Only UTF-8 is read here.
        let other = parts.filter_map(|p| p.strip_prefix("charset=")).any(|set| set.trim_matches('"') != "utf-8");
        if !json || other {
            return Err(problem(StatusCode::UNSUPPORTED_MEDIA_TYPE));
        }
        let query = axum::extract::Query::<Vec<(String, String)>>::try_from_uri(req.uri())
            .map(|q| q.0.into_iter().map(|(name, _)| name).collect())
            .unwrap_or_default();
        match axum::body::Bytes::from_request(req, state).await {
            Ok(bytes) => Ok(Self { bytes, query }),
            Err(rejected) => Err(problem(rejected.into_response().status())),
        }
    }
}

/// One property of a body, as ASP.NET checks it before the action.
pub struct Member {
    /// Its name in the JSON.
    json: &'static str,
    /// Its name in C#, which the answer says.
    name: &'static str,
    missing_refused: bool,
    null_refused: bool,
    shape: Shape,
}

pub const fn member(
    json: &'static str,
    name: &'static str,
    missing_refused: bool,
    null_refused: bool,
    shape: Shape,
) -> Member {
    Member { json, name, missing_refused, null_refused, shape }
}

/// What stands below a value. An object names its type by its place in the
/// table, so a type may hold itself.
pub enum Shape {
    Value,
    Object(usize),
    List(&'static Shape),
    Map(&'static Shape),
    /// A whole number; `true` when it may be below zero.
    Whole(bool),
    /// `double`, or `float` when `true`.
    Real(bool),
    Decimal,
    Guid,
    /// `DateTime` and `DateTimeOffset`.
    Stamp,
    Date,
    Time,
    Char,
}

pub type Types = &'static [&'static [Member]];

/// The errors by key, in the order ASP.NET writes them.
pub type Errors = Vec<(String, String)>;

fn required(name: &str) -> String {
    format!("The {name} field is required.")
}

fn check(value: &mut serde_json::Value, shape: &Shape, types: Types, key: &str, errors: &mut Errors, renamed: &mut bool) -> Result<(), ()> {
    // As many errors as ASP.NET keeps are not imitated.
    if errors.len() > 190 {
        return Err(());
    }
    match (shape, value) {
        (Shape::Object(at), serde_json::Value::Object(object)) => {
            for member in types.get(*at).copied().unwrap_or_default() {
                // .NET reads a name without regard to case.
                let mut found = object.keys().filter(|k| k.eq_ignore_ascii_case(member.json));
                let name = found.next().cloned();
                // Which of two spellings .NET takes is not kept here.
                if found.next().is_some() {
                    return Err(());
                }
                if let Some(other) = name.as_deref().filter(|n| *n != member.json)
                    && let Some(moved) = object.remove(other)
                {
                    object.insert(member.json.to_string(), moved);
                    *renamed = true;
                }
                let below = if key.is_empty() {
                    member.name.to_string()
                } else {
                    format!("{key}.{}", member.name)
                };
                match object.get_mut(member.json) {
                    None if member.missing_refused => errors.push((below, required(member.name))),
                    None => {}
                    Some(serde_json::Value::Null) if member.null_refused => errors.push((below, required(member.name))),
                    Some(inner) => check(inner, &member.shape, types, &below, errors, renamed)?,
                }
            }
        }
        (Shape::List(item), serde_json::Value::Array(all)) => {
            for (at, inner) in all.iter_mut().enumerate() {
                check(inner, item, types, &format!("{key}[{at}]"), errors, renamed)?;
            }
        }
        (Shape::Map(item), serde_json::Value::Object(all)) => {
            for (name, inner) in all.iter_mut() {
                check(inner, item, types, &format!("{key}.{name}"), errors, renamed)?;
            }
        }
        // .NET makes no object or list of another kind of value; the
        // reader here would fill an object from a list.
        (Shape::Object(_) | Shape::List(_) | Shape::Map(_), other) if !other.is_null() => return Err(()),
        // Whether null is taken is for the reader.
        (_, serde_json::Value::Null) => {}
        (shape, value) => {
            if let Some(written) = dotnet_value(value, shape)? {
                *value = written;
                *renamed = true;
            }
        }
    }
    Ok(())
}

/// One value as `System.Text.Json` takes it with ASP.NET's settings: `Err` is
/// refused, `Some` is the same value written as the reader here takes it.
/// What .NET takes and no rule writes again is refused too.
fn dotnet_value(value: &serde_json::Value, shape: &Shape) -> Result<Option<serde_json::Value>, ()> {
    use serde_json::Value::{Number, String as Text};
    Ok(match (shape, value) {
        // ASP.NET reads a number written as text too.
        (Shape::Whole(signed), Text(text)) => {
            // No sign at all in a type without one.
            let digits = if *signed { text.strip_prefix(['+', '-']).unwrap_or(text) } else { text };
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(());
            }
            let number: i128 = text.parse().map_err(|_| ())?;
            Some(serde_json::from_str(&number.to_string()).map_err(|_| ())?)
        }
        // `-0` is zero in a signed type and nothing in the others.
        (Shape::Whole(true), Number(number)) if number.to_string() == "-0" => Some(0.into()),
        (Shape::Real(single), Text(text)) => {
            let written = json_number(text).ok_or(())?;
            finite(&written, *single)?;
            Some(serde_json::from_str(&written).map_err(|_| ())?)
        }
        // .NET reads a number too large as infinity and cannot answer with it.
        (Shape::Real(single), Number(number)) => {
            finite(&number.to_string(), *single)?;
            None
        }
        (Shape::Decimal, Text(text)) => {
            json_number(text).ok_or(())?;
            None
        }
        // Only `8-4-4-4-12`, in either case.
        (Shape::Guid, Text(text)) => {
            let all = text.len() == 36
                && text.bytes().enumerate().all(|(at, b)| match at {
                    8 | 13 | 18 | 23 => b == b'-',
                    _ => b.is_ascii_hexdigit(),
                });
            if !all {
                return Err(());
            }
            None
        }
        (Shape::Stamp, Text(text)) => Some(Text(stamp(text).ok_or(())?)),
        (Shape::Date, Text(text)) => {
            day(text.as_bytes()).ok_or(())?;
            None
        }
        (Shape::Time, Text(text)) => {
            let bytes = text.as_bytes();
            let hours = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            let rest = bytes.get(hours..).unwrap_or_default();
            if !(1..=2).contains(&hours) || two(bytes, 0, hours).is_none_or(|h| h > 23) || rest.first() != Some(&b':') {
                return Err(());
            }
            let mut at = hours + 1;
            if two(bytes, at, 2).is_none_or(|m| m > 59) {
                return Err(());
            }
            at += 2;
            if bytes.get(at) == Some(&b':') {
                if two(bytes, at + 1, 2).is_none_or(|s| s > 59) {
                    return Err(());
                }
                at += 3;
                if bytes.get(at) == Some(&b'.') {
                    let digits = bytes.iter().skip(at + 1).take_while(|b| b.is_ascii_digit()).count();
                    if !(1..=7).contains(&digits) {
                        return Err(());
                    }
                    at += 1 + digits;
                }
            }
            if at != bytes.len() {
                return Err(());
            }
            None
        }
        // A .NET `char` is one UTF-16 unit.
        (Shape::Char, Text(text)) => {
            let mut all = text.chars();
            if all.next().is_none_or(|c| c.len_utf16() != 1) || all.next().is_some() {
                return Err(());
            }
            None
        }
        _ => None,
    })
}

/// `+1`, `007`, `.5` and `5.` as .NET takes a number in text, written as a
/// JSON number. No space, separator or name.
fn json_number(text: &str) -> Option<String> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'-' => ("-", text.get(1..)?),
        b'+' => ("", text.get(1..)?),
        _ => ("", text),
    };
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (rest, None),
    };
    let (whole, part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(part) || (whole.is_empty() && part.is_empty()) {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let mut out = format!("{sign}{}", if whole.is_empty() { "0" } else { whole });
    if !part.is_empty() {
        out = format!("{out}.{part}");
    }
    if let Some(exponent) = exponent {
        let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if unsigned.is_empty() || !digits(unsigned) {
            return None;
        }
        out = format!("{out}e{exponent}");
    }
    Some(out)
}

fn finite(number: &str, single: bool) -> Result<(), ()> {
    let read: f64 = number.parse().map_err(|_| ())?;
    #[allow(clippy::cast_possible_truncation)]
    let fits = if single { (read as f32).is_finite() } else { read.is_finite() };
    fits.then_some(()).ok_or(())
}

/// The number in `length` digits at `at`.
fn two(bytes: &[u8], at: usize, length: usize) -> Option<u32> {
    let digits = bytes.get(at..at + length)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// `yyyy-MM-dd` and nothing else, from year 1.
fn day(bytes: &[u8]) -> Option<chrono::NaiveDate> {
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = two(bytes, 0, 4).filter(|y| *y > 0)?;
    chrono::NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, two(bytes, 5, 2)?, two(bytes, 8, 2)?)
}

/// `yyyy-MM-dd[THH:mm[:ss[.f]][Z|±HH[:mm]]]`, the ISO 8601 `System.Text.Json`
/// reads, written in full with the seven places of a .NET tick.
fn stamp(text: &str) -> Option<String> {
    use chrono::Datelike;
    let bytes = text.as_bytes();
    let date = day(bytes.get(..10)?)?;
    let mut at = 10;
    let (mut hour, mut minute, mut second, mut ticks) = (0, 0, 0, String::new());
    let mut zone = String::new();
    let mut offset = 0i64;
    if at < bytes.len() {
        if bytes.get(at) != Some(&b'T') {
            return None;
        }
        hour = two(bytes, at + 1, 2).filter(|h| *h < 24)?;
        if bytes.get(at + 3) != Some(&b':') {
            return None;
        }
        minute = two(bytes, at + 4, 2).filter(|m| *m < 60)?;
        at += 6;
        if bytes.get(at) == Some(&b':') {
            second = two(bytes, at + 1, 2).filter(|s| *s < 60)?;
            at += 3;
            if bytes.get(at) == Some(&b'.') {
                let digits = bytes.iter().skip(at + 1).take_while(|b| b.is_ascii_digit()).count();
                if digits > 16 || (digits == 0 && bytes.get(at + 1) != Some(&b'Z')) {
                    return None;
                }
                ticks = text.get(at + 1..at + 1 + digits.min(7))?.to_string();
                at += 1 + digits;
            }
        }
        match bytes.get(at) {
            None => {}
            Some(b'Z') if at + 1 == bytes.len() => zone = "Z".to_string(),
            Some(&sign @ (b'+' | b'-')) => {
                let hours = two(bytes, at + 1, 2)?;
                let minutes = match bytes.len() - at {
                    3 => 0,
                    6 if bytes.get(at + 3) == Some(&b':') => two(bytes, at + 4, 2).filter(|m| *m < 60)?,
                    _ => return None,
                };
                if hours * 60 + minutes > 14 * 60 {
                    return None;
                }
                offset = i64::from(hours * 60 + minutes) * if sign == b'+' { 1 } else { -1 };
                zone = format!("{}{hours:02}:{minutes:02}", sign as char);
            }
            _ => return None,
        }
    }
    // The same instant in UTC is still a .NET date.
    let local = date.and_hms_opt(hour, minute, second)?;
    let utc = local.checked_sub_signed(chrono::TimeDelta::minutes(offset))?;
    if !(1..=9999).contains(&utc.year()) {
        return None;
    }
    let point = if ticks.is_empty() { "" } else { "." };
    Some(format!("{}T{hour:02}:{minute:02}:{second:02}{point}{ticks}{zone}", date.format("%Y-%m-%d")))
}

/// The whole JSON, walked once: a name written twice in one object, or more
/// than the 32 levels MVC reads, is not read.
fn walked(bytes: &[u8]) -> Result<(), serde_json::Error> {
    if reserved(bytes) {
        return Err(serde::de::Error::custom("reserved name"));
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    serde::de::DeserializeSeed::deserialize(Walk(0), &mut reader)?;
    reader.end()
}

/// Whether a name or text of the body is one `serde_json` keeps for itself:
/// an object with that name is read as the number written in it.
fn reserved(bytes: &[u8]) -> bool {
    let mut at = 0;
    while let Some(found) = bytes.get(at..).and_then(|rest| rest.iter().position(|b| *b == b'"')) {
        let from = at + found;
        let mut to = from + 1;
        while let Some(&byte) = bytes.get(to) {
            to += if byte == b'\\' { 2 } else { 1 };
            if byte == b'"' {
                break;
            }
        }
        let text = bytes.get(from..to).and_then(|t| serde_json::from_slice::<String>(t).ok());
        if text.is_some_and(|t| t.starts_with("$serde_json::private::")) {
            return true;
        }
        at = to;
    }
    false
}

/// The number of objects and lists around the value.
struct Walk(usize);

impl<'de> serde::de::DeserializeSeed<'de> for Walk {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, reader: D) -> Result<(), D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Walk {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        if self.0 >= 32 {
            return Err(serde::de::Error::custom("too deep"));
        }
        while all.next_element_seed(Walk(self.0 + 1))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        let mut next = all.next_key::<String>()?;
        // With arbitrary precision a number is given as this map.
        if next.as_deref() == Some("$serde_json::private::Number") {
            all.next_value::<String>()?;
            return Ok(());
        }
        if self.0 >= 32 {
            return Err(serde::de::Error::custom("too deep"));
        }
        let mut names = std::collections::HashSet::new();
        while let Some(name) = next {
            if !names.insert(name) {
                return Err(serde::de::Error::custom("a name twice"));
            }
            all.next_value_seed(Walk(self.0 + 1))?;
            next = all.next_key::<String>()?;
        }
        Ok(())
    }
}

/// ASP.NET lists the keys level by level; within one, a shorter name first,
/// then without regard to case.
fn place(key: &str) -> (usize, Vec<(usize, String)>) {
    let parts: Vec<(usize, String)> = key
        .replace('[', ".[")
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| (p.encode_utf16().count(), p.to_uppercase()))
        .collect();
    (parts.len(), parts)
}

fn in_order(errors: &mut Errors) {
    errors.sort_by_cached_key(|(key, _)| place(key));
}

/// `{"Name":["..."],..}`, the keys in the order given.
fn listed(errors: &Errors, text: fn(&str) -> String) -> String {
    let parts: Vec<String> = errors
        .iter()
        .map(|(key, message)| format!("{}:[{}]", text(key), text(message)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn plain_text(value: &str) -> String {
    net_json::text(value)
}

fn trace_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("00-{:016x}{:016x}-{:016x}-00", random(), random(), random())
}

/// The answer `[ApiController]` gives to a refused body.
pub fn refused(errors: &Errors) -> Response {
    let body = format!(
        "{{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"One or more validation errors occurred.\",\"status\":400,\"errors\":{},\"traceId\":\"{}\"}}",
        listed(errors, plain_text),
        trace_id()
    );
    let kind = "application/problem+json; charset=utf-8";
    (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, kind)], body).into_response()
}

impl RawBody {
    /// The body as the type `parameter` of the action takes it, or the errors
    /// ASP.NET lists before it runs the action. `Err(Err(..))` is a body .NET
    /// cannot read: the status is the same, the text is not.
    pub fn read<T: DeserializeOwned>(
        &self,
        types: Types,
        parameter: &str,
    ) -> Result<T, Result<Errors, Response>> {
        let unread = || Err(problem(StatusCode::BAD_REQUEST));
        let bytes: &[u8] = self.bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&self.bytes);
        let empty = bytes.iter().all(u8::is_ascii_whitespace);
        let value = if empty {
            serde_json::Value::Null
        } else {
            walked(bytes).map_err(|_| unread())?;
            serde_json::from_slice(bytes).map_err(|_| unread())?
        };
        if value.is_null() {
            let none = (String::new(), "A non-empty request body is required.".to_string());
            return Err(Ok(vec![none, (parameter.to_string(), required(parameter))]));
        }
        if !value.is_object() {
            return Err(unread());
        }
        let mut value = value;
        let (mut errors, mut renamed) = (Errors::new(), false);
        check(&mut value, &Shape::Object(0), types, "", &mut errors, &mut renamed).map_err(|()| unread())?;
        if !errors.is_empty() {
            // A query value named after the parameter puts it before the keys.
            let prefixed = self.query.iter().any(|q| {
                q.split(['.', '[']).next().is_some_and(|first| first.eq_ignore_ascii_case(parameter))
            });
            if prefixed {
                for (key, _) in &mut errors {
                    *key = format!("{parameter}.{key}");
                }
            }
            in_order(&mut errors);
            return Err(Ok(errors));
        }
        if renamed {
            serde_json::from_value(value).map_err(|_| unread())
        } else {
            serde_json::from_slice(bytes).map_err(|_| unread())
        }
    }
}

/// [`RawBody`] in a controller without `[ApiController]`: what is not taken as
/// a body is answered with the status alone.
pub struct BareBody(pub RawBody);

impl<S: Send + Sync> FromRequest<S> for BareBody {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match RawBody::from_request(req, state).await {
            Ok(body) => Ok(Self(body)),
            Err(answer) => Err(answer.status().into_response()),
        }
    }
}

/// A string as `System.Text.Json` writes it when nothing is set: quotes,
/// `<>&'+` and backtick, controls and all that is not ASCII as `\uXXXX`.
fn dotnet_text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' | '<' | '>' | '&' | '\'' | '+' | '`' => out.push_str(&format!("\\u{:04X}", c as u32)),
            ' '..='~' => out.push(c),
            other => {
                let mut units = [0; 2];
                for unit in other.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// ASP.NET's model state, for the filter that answers with all of it: each
/// value that was bound, with its errors.
#[derive(Default)]
pub struct ModelState(Errors, Vec<String>);

impl ModelState {
    pub fn new() -> Self {
        Self::default()
    }

    /// A value was bound under this name and nothing is wrong with it.
    pub fn seen(&mut self, name: &str) {
        self.1.push(name.to_string());
    }

    fn error(&mut self, key: &str, message: String) {
        self.0.push((key.to_string(), message));
    }

    /// A `string`: missing and blank are both refused.
    pub fn required_string(&mut self, name: &str, given: &[&str]) -> String {
        match self.string(name, given) {
            Some(value) => value,
            None => {
                self.error(name, required(name));
                String::new()
            }
        }
    }

    /// A `string?`: blank is null.
    pub fn string(&mut self, name: &str, given: &[&str]) -> Option<String> {
        let first = given.first()?;
        self.seen(name);
        (!first.trim().is_empty()).then(|| first.to_string())
    }

    /// A number, or with `T = bool` a flag. A value .NET takes in another
    /// writing (`0x1F`) is refused here.
    pub fn value<T: std::str::FromStr + 'static>(&mut self, name: &str, given: &[&str], optional: bool) -> Option<T> {
        let first = given.first()?;
        self.seen(name);
        let text = first.trim();
        // What the answer quotes: every value given.
        let tried = given.iter().filter(|v| !v.is_empty()).copied().collect::<Vec<_>>().join(",");
        if text.is_empty() {
            if !optional {
                self.error(name, format!("The value '{tried}' is invalid."));
            }
            return None;
        }
        let value = bindable(text, std::any::TypeId::of::<T>())
            .then(|| text.parse().ok().or_else(|| text.to_ascii_lowercase().parse().ok()))
            .flatten();
        if value.is_none() {
            self.error(name, format!("The value '{tried}' is not valid."));
        }
        value
    }

    /// The body, or `None` with the reasons added.
    pub fn body<T: DeserializeOwned>(&mut self, body: &BareBody, types: Types, parameter: &str) -> Option<T> {
        match body.0.read(types, parameter) {
            Ok(value) => return Some(value),
            Err(Ok(errors)) => self.0.extend(errors),
            // .NET says where it stopped reading; that is not made here.
            Err(Err(_)) => {
                self.error("$", "The request body could not be read.".to_string());
                self.error(parameter, required(parameter));
            }
        }
        None
    }

    pub fn valid(&self) -> bool {
        self.0.is_empty()
    }

    /// 422 with every entry, a value without an error as an empty list.
    pub fn refused(&self) -> Response {
        let mut all: Vec<(String, Vec<&str>)> = Vec::new();
        let seen = self.1.iter().map(|key| (key, None));
        for (key, message) in seen.chain(self.0.iter().map(|(k, m)| (k, Some(m)))) {
            let at = all.iter().position(|(k, _)| k.to_uppercase() == key.to_uppercase());
            let at = at.unwrap_or_else(|| {
                all.push((key.clone(), Vec::new()));
                all.len() - 1
            });
            if let Some(message) = message {
                all[at].1.push(message);
            }
        }
        all.sort_by_cached_key(|(key, _)| place(key));
        let entries: Vec<String> = all
            .iter()
            .map(|(key, messages)| {
                let messages: Vec<String> = messages.iter().map(|m| dotnet_text(m)).collect();
                format!("{}:[{}]", dotnet_text(key), messages.join(","))
            })
            .collect();
        let body = format!("{{\"errors\":{{{}}}}}", entries.join(","));
        let kind = "application/json";
        (StatusCode::UNPROCESSABLE_ENTITY, [(header::CONTENT_TYPE, kind)], body).into_response()
    }
}

/// A form, which ASP.NET would also read values from.
pub fn is_form(headers: &axum::http::HeaderMap) -> bool {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("application/x-www-form-urlencoded") || kind.starts_with("multipart/")
}

/// Whether ASP.NET could take one of `names` from this body: a form field of
/// the name comes before the route and the query. What is not read here (a
/// multipart body, another charset, more fields than ASP.NET takes) counts.
pub fn form_binds(headers: &axum::http::HeaderMap, body: &[u8], names: &[&str]) -> bool {
    if !is_form(headers) {
        return false;
    }
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.to_ascii_lowercase().replace(['"', ' '], "");
    let plain = kind.starts_with("application/x-www-form-urlencoded")
        && (!kind.contains("charset=") || kind.contains("charset=utf-8"));
    let fields = || body.split(|b| *b == b'&').filter(|f| !f.is_empty());
    !plain
        || fields().count() > 1024
        || fields().any(|field| {
            let key = field.split(|b| *b == b'=').next().unwrap_or_default();
            let key: Vec<u8> = key.iter().map(|b| if *b == b'+' { b' ' } else { *b }).collect();
            let mut decoded = Vec::new();
            let mut at = 0;
            while let Some(byte) = key.get(at) {
                let hex = key
                    .get(at + 1..at + 3)
                    .filter(|_| *byte == b'%')
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                decoded.push(hex.unwrap_or(*byte));
                at += if hex.is_some() { 3 } else { 1 };
            }
            decoded.len() > 2048
                || !decoded.is_ascii()
                || names.iter().any(|name| {
                    decoded.get(..name.len()).is_some_and(|s| s.eq_ignore_ascii_case(name.as_bytes()))
                        && matches!(decoded.get(name.len()), None | Some(b'.' | b'['))
                })
        })
}

/// Every value of a query key, in order.
pub fn query_all<'a>(pairs: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    pairs.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect()
}

/// Query keys are case-insensitive in ASP.NET.
pub fn query<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// A route or query value. `status` is 404 for a route with a constraint,
/// which takes fewer writings than a value that is only bound.
pub fn parse<T: std::str::FromStr + 'static>(value: &str, status: StatusCode) -> AppResult<T> {
    let refused = || AppError::new(status, "Binding", value);
    let kind = std::any::TypeId::of::<T>();
    if !bindable(value.trim(), kind) {
        return Err(refused());
    }
    if status == StatusCode::BAD_REQUEST
        && let Some(written) = hexadecimal(value.trim(), kind)
    {
        return written.parse().map_err(|_| refused());
    }
    value.trim().parse().map_err(|_| refused())
}

/// False for what the reader here takes and ASP.NET does not: `urn:uuid:`,
/// `1_000`, `inf`, `NaN` and a number too large for the type.
fn bindable(value: &str, kind: std::any::TypeId) -> bool {
    let is = |other: std::any::TypeId| kind == other;
    if is(std::any::TypeId::of::<uuid::Uuid>()) {
        return !value.starts_with("urn:");
    }
    let single = is(std::any::TypeId::of::<f32>());
    if single || is(std::any::TypeId::of::<f64>()) {
        return json_number(value).is_some_and(|written| finite(&written, single).is_ok());
    }
    !is(std::any::TypeId::of::<rust_decimal::Decimal>()) || json_number(value).is_some()
}

/// `0x1F`, `#1F` and `&h1F` as .NET binds them to a whole number, written in
/// decimal: the bits of the type, so `0xFFFFFFFF` is an `int` of -1.
fn hexadecimal(value: &str, kind: std::any::TypeId) -> Option<String> {
    let digits = ["0x", "0X", "&h", "&H", "#"].iter().find_map(|start| value.strip_prefix(start))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bits = u64::from_str_radix(digits, 16).ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let written = if kind == std::any::TypeId::of::<i32>() {
        (u32::try_from(bits).ok()? as i32).to_string()
    } else if kind == std::any::TypeId::of::<i64>() {
        (bits as i64).to_string()
    } else {
        return None;
    };
    Some(written)
}

pub fn datetime_min() -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap_or_default().and_time(chrono::NaiveTime::MIN).and_utc()
}

pub fn date_min() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap_or_default()
}

/// .NET `OrdinalIgnoreCase`: each character to its single upper case, so that
/// one character never becomes two.
pub fn ordinal_upper(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// `DateTime` input may have no offset; it is then read as UTC.
pub fn utc<'de, D: serde::Deserializer<'de>>(d: D) -> Result<chrono::DateTime<chrono::Utc>, D::Error> {
    let text = <String as serde::Deserialize>::deserialize(d)?;
    parse_utc(&text).ok_or_else(|| serde::de::Error::custom("bad date"))
}

pub fn utc_opt<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, D::Error> {
    match <Option<String> as serde::Deserialize>::deserialize(d)? {
        Some(text) => parse_utc(&text).map(Some).ok_or_else(|| serde::de::Error::custom("bad date")),
        None => Ok(None),
    }
}

pub fn parse_utc(text: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    text.parse()
        .ok()
        .or_else(|| text.parse::<chrono::NaiveDateTime>().ok().map(|n| n.and_utc()))
}

/// `UseCors` with any origin, header and method, as ASP.NET's `CorsMiddleware`
/// answers: nothing without `Origin`, a preflight ends here with 204.
pub async fn cors_any(req: Request, next: Next) -> Response {
    if !req.headers().contains_key(header::ORIGIN) {
        return next.run(req).await;
    }
    let any = axum::http::HeaderValue::from_static("*");
    let wanted = req.headers().get(header::ACCESS_CONTROL_REQUEST_METHOD).cloned();
    if req.method() == axum::http::Method::OPTIONS && let Some(method) = wanted {
        let asked: Vec<&str> = req
            .headers()
            .get_all(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect();
        let asked = axum::http::HeaderValue::from_str(&asked.join(",")).ok();
        let mut answer = StatusCode::NO_CONTENT.into_response();
        let headers = answer.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
        headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, method);
        if let Some(asked) = asked.filter(|v| !v.is_empty()) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, asked);
        }
        return answer;
    }
    let mut answer = next.run(req).await;
    answer.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
    answer
}

/// What stands before the routes, as in ASP.NET: the refusals of its server,
/// its host filtering, and its way of finding a route.
pub async fn front(
    hosts: &'static [&'static str],
    routes: &'static [&'static str],
    mut request: Request,
    next: Next,
) -> Response {
    // Kestrel takes no NUL in a path.
    if request.uri().path().contains("%00") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !hosts.is_empty() && !host_allowed(&request, hosts) {
        let body = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\"\"http://www.w3.org/TR/html4/strict.dtd\">\r\n<HTML><HEAD><TITLE>Bad Request</TITLE>\r\n<META HTTP-EQUIV=\"Content-Type\" Content=\"text/html; charset=us-ascii\"></ HEAD >\r\n<BODY><h2>Bad Request - Invalid Hostname</h2>\r\n<hr><p>HTTP Error 400. The request hostname is invalid.</p>\r\n</BODY></HTML>";
        return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "text/html")], body).into_response();
    }
    // Kestrel takes `.` and `..` out of a path before it is routed; here such a
    // path is no route, so neither is ever a route value.
    let dots = |part: &str| matches!(unescaped(part).as_slice(), b"." | b"..");
    if request.uri().path().split('/').any(dots) {
        return StatusCode::NOT_FOUND.into_response();
    }
    // ASP.NET matches no route with an empty segment; here `{name}` would take
    // one, so such a request is sent to an address no route has.
    let inner = request.uri().path().strip_prefix('/').unwrap_or_default();
    let inner = inner.strip_suffix('/').unwrap_or(inner);
    let empty = !inner.is_empty() && inner.split('/').any(str::is_empty);
    let found = routed(request.uri().path(), routes);
    let found = found.or_else(|| empty.then(|| "/-".repeat(64)));
    if let Some(path) = found {
        let mut parts = request.uri().clone().into_parts();
        let whole = match request.uri().query() {
            Some(query) => format!("{path}?{query}"),
            None => path,
        };
        if let Ok(whole) = whole.parse() {
            parts.path_and_query = Some(whole);
            if let Ok(uri) = axum::http::Uri::from_parts(parts) {
                *request.uri_mut() = uri;
            }
        }
    }
    next.run(request).await
}

/// `HostFilteringMiddleware` with the names of `AllowedHosts`, and what
/// Kestrel refuses before it: two hosts, a host that is not the one of an
/// address written in full, a port that is no number.
fn host_allowed(request: &Request, hosts: &[&str]) -> bool {
    let mut given = request.headers().get_all(header::HOST).iter();
    let (first, second) = (given.next(), given.next());
    let Some(value) = first else {
        // HTTP/1.0 may be without; an empty host is allowed.
        return request.version() == axum::http::Version::HTTP_10;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let other = request.uri().authority().is_some_and(|a| !a.as_str().eq_ignore_ascii_case(value));
    if second.is_some() || other {
        return false;
    }
    if value.is_empty() {
        return true;
    }
    let (name, port) = match value.find(']') {
        Some(end) => {
            let (name, rest) = value.split_at(end + 1);
            match rest.strip_prefix(':') {
                Some(port) => (name, Some(port)),
                None if rest.is_empty() => (name, None),
                None => return false,
            }
        }
        None => match value.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (value, None),
        },
    };
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let name = name.as_bytes();
    hosts.iter().any(|pattern| {
        let pattern = pattern.as_bytes();
        match pattern.strip_prefix(b"*") {
            Some(below) if below.starts_with(b".") => {
                name.len() >= pattern.len()
                    && name
                        .get(name.len() - below.len()..)
                        .is_some_and(|end| end.eq_ignore_ascii_case(below))
            }
            _ => name.eq_ignore_ascii_case(pattern),
        }
    })
}

/// The path written as the route it means is registered: ASP.NET compares the
/// fixed parts without regard to case and takes one `/` at the end, and gives
/// a route value decoded except for `%2F`. `None`: no route means it.
fn routed(path: &str, routes: &[&str]) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    let whole: Vec<&str> = rest.split('/').collect();
    let short = match rest.strip_suffix('/') {
        Some(short) if !short.ends_with('/') => short.split('/').collect(),
        _ => whole.clone(),
    };
    // 0 a fixed part, 1 a value, 2 the rest; the lowest wins.
    let mut best: Option<(Vec<u8>, String)> = None;
    for route in routes {
        let wanted: Vec<&str> = route.strip_prefix('/').unwrap_or(route).split('/').collect();
        let all = wanted.last().is_some_and(|w| w.starts_with("{*"));
        // A rest keeps its last `/`.
        let given = if all && whole.len() > wanted.len() - 1 && short.len() >= wanted.len() {
            &whole
        } else {
            &short
        };
        let fits = if all { given.len() >= wanted.len() } else { given.len() == wanted.len() };
        if !fits {
            continue;
        }
        let mut rank = Vec::new();
        let mut out = String::new();
        let mut same = true;
        for (at, part) in given.iter().enumerate() {
            let want = wanted.get(at).or(wanted.last()).copied().unwrap_or("");
            out.push('/');
            if want.starts_with('{') {
                let rest = want.starts_with("{*");
                same &= rest || !part.is_empty();
                rank.push(if rest { 2 } else { 1 });
                out.push_str(&route_value(part));
            } else {
                same &= unescaped(part).eq_ignore_ascii_case(want.as_bytes());
                rank.push(0);
                out.push_str(want);
            }
        }
        if same && best.as_ref().is_none_or(|(found, _)| rank < *found) {
            best = Some((rank, out));
        }
    }
    best.map(|(_, out)| out)
}

/// A segment decoded as Kestrel decodes a path: `%2F`, what is no UTF-8 and
/// what is no code stay as written.
fn unescaped(segment: &str) -> Vec<u8> {
    let bytes = segment.as_bytes();
    let code = |at: usize| -> Option<u8> {
        let hex = |b: &u8| char::from(*b).to_digit(16);
        let [b'%', high, low] = bytes.get(at..at + 3)? else {
            return None;
        };
        u8::try_from(hex(high)? * 16 + hex(low)?).ok().filter(|b| *b != b'/')
    };
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let mut run = Vec::new();
        let start = at;
        while let Some(byte) = code(at) {
            run.push(byte);
            at += 3;
        }
        if run.is_empty() {
            out.extend(bytes.get(at));
            at += 1;
            continue;
        }
        let mut done = 0;
        while let Some(left) = run.get(done..).filter(|l| !l.is_empty()) {
            let (valid, bad) = match std::str::from_utf8(left) {
                Ok(_) => (left.len(), 0),
                Err(e) => (e.valid_up_to(), e.error_len().unwrap_or(left.len() - e.valid_up_to())),
            };
            out.extend(left.get(..valid).unwrap_or_default());
            let from = start + (done + valid) * 3;
            out.extend(bytes.get(from..from + bad * 3).unwrap_or_default());
            done += valid + bad;
        }
    }
    out
}

/// The value written so that Axum decodes it to what Kestrel gives.
fn route_value(segment: &str) -> String {
    let mut out = String::new();
    for byte in unescaped(segment) {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Set by the routes whose C# gives the request's token to every step: only
/// those end when the caller goes away.
#[derive(Clone, Default)]
struct EndsWithCaller(std::sync::Arc<std::sync::atomic::AtomicBool>);

/// Dropped when the caller hangs up, or when the answer is ready, where it
/// does nothing.
struct Caller(EndsWithCaller, tokio::task::AbortHandle);

impl Drop for Caller {
    fn drop(&mut self) {
        // Ending the task drops an open transaction, which rolls back.
        if self.0.0.load(std::sync::atomic::Ordering::SeqCst) {
            self.1.abort();
        }
    }
}

pub async fn ends_with_caller(req: Request, next: Next) -> Response {
    if let Some(ends) = req.extensions().get::<EndsWithCaller>() {
        ends.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    next.run(req).await
}

/// Turns a panic (stub, divide by zero, index out of range) into a 500.
pub async fn catch_panic(mut req: Request, next: Next) -> Response {
    let ends = EndsWithCaller::default();
    req.extensions_mut().insert(ends.clone());
    // Its own task: it runs to its end unless the route says otherwise.
    let task = tokio::spawn(next.run(req));
    let _caller = Caller(ends, task.abort_handle());
    match task.await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, "request panicked");
            let said = error.try_into_panic().ok().and_then(|p| {
                let text = p.downcast_ref::<&str>().map(|s| (*s).to_string());
                text.or_else(|| p.downcast_ref::<String>().cloned())
            });
            // A function that is not converted says so: `unimplemented!("BE-..")`.
            if said.is_some_and(|s| s.starts_with("not implemented: BE-")) {
                problem(StatusCode::NOT_IMPLEMENTED)
            } else {
                AppError::internal("Panic").into_response()
            }
        }
    }
}

// A start check of the set-up that was read: the program stops with a message.
pub fn refuse_start(why: &str) -> ! {
    eprintln!("Start stopped: {why}");
    std::process::exit(1);
}

// Whether a setting of this section comes from the environment.
pub fn environment_sets(section: &str) -> bool {
    let start = format!("{}__", section.to_ascii_lowercase());
    std::env::vars_os().any(|(name, _)| name.to_string_lossy().to_ascii_lowercase().starts_with(&start))
}
