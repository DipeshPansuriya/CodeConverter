//! What the converted FastAPI routes share. Written by the tool.
//!
//! The 422 entries are those of pydantic 1, from its documentation: UNVERIFIED
//! until they are compared with the running Python app.

use std::collections::BTreeMap;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

/// Why a converted function ends early.
pub struct Stop(pub Response);

impl Stop {
    /// The original goes on where this program cannot.
    pub fn unsupported(what: &str) -> Self {
        Stop(closed(what))
    }
}

/// 501: the original answers this, this program does not yet.
pub fn closed(why: &str) -> Response {
    (StatusCode::NOT_IMPLEMENTED, format!("not converted: {why}")).into_response()
}

pub fn reply<T: serde::Serialize>(status: u16, value: &T) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if status == StatusCode::NO_CONTENT {
        return status.into_response();
    }
    match serde_json::to_vec(value) {
        Ok(body) => (status, [(header::CONTENT_TYPE, "application/json")], body).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// What a request holds.
pub struct Request {
    pub path: BTreeMap<String, String>,
    pub query: Vec<(String, String)>,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Request {
    pub fn path_value(&self, name: &str) -> Option<Value> {
        self.path.get(name).map(|v| Value::String(v.clone()))
    }
    /// The last one wins, as in Starlette.
    pub fn query_value(&self, name: &str) -> Option<Value> {
        let mut all = self.query.iter().rev();
        all.find(|(k, _)| k == name)
            .map(|(_, v)| Value::String(v.clone()))
    }
    pub fn query_list(&self, name: &str) -> Option<Value> {
        let all: Vec<Value> = self
            .query
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| Value::String(v.clone()))
            .collect();
        (!all.is_empty()).then_some(Value::Array(all))
    }
    pub fn header_value(&self, name: &str) -> Option<Value> {
        let found = self.headers.get(name)?;
        let text = found.as_bytes().iter().map(|b| char::from(*b)).collect();
        Some(Value::String(text))
    }
    /// `None`: no body. An error is a body that is not JSON.
    pub fn json(&self) -> Result<Option<Value>, Response> {
        if self.body.is_empty() {
            return Ok(None);
        }
        serde_json::from_slice(&self.body)
            .map(Some)
            .map_err(|_| closed("the answer of the original to a body that is not JSON"))
    }
}

/// Where a value stands, as `loc` names it.
#[derive(Default)]
pub struct Errors {
    pub loc: Vec<Value>,
    pub found: Vec<Value>,
}

impl Errors {
    pub fn add(&mut self, msg: &str, kind: &str, ctx: Option<Value>) {
        let mut entry = Map::new();
        entry.insert("loc".into(), Value::Array(self.loc.clone()));
        entry.insert("msg".into(), msg.into());
        entry.insert("type".into(), kind.into());
        if let Some(ctx) = ctx {
            entry.insert("ctx".into(), ctx);
        }
        self.found.push(Value::Object(entry));
    }
    pub fn at<T>(&mut self, part: impl Into<Value>, read: impl FnOnce(&mut Errors) -> T) -> T {
        self.loc.push(part.into());
        let value = read(self);
        self.loc.pop();
        value
    }
    pub fn missing(&mut self) {
        self.add("field required", "value_error.missing", None);
    }
    pub fn none(&mut self) {
        self.add(
            "none is not an allowed value",
            "type_error.none.not_allowed",
            None,
        );
    }
}

pub trait FromJson: Sized {
    /// `None` after an entry was added to `errors`.
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self>;
}

impl FromJson for String {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        match value {
            Value::String(text) => Some(text.clone()),
            Value::Null => {
                errors.none();
                None
            }
            _ => {
                errors.add("str type expected", "type_error.str", None);
                None
            }
        }
    }
}

/// `int(text)` of Python: spaces around, a sign, `_` between digits.
fn python_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let bad = digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.bytes().all(|b| b.is_ascii_digit() || b == b'_');
    if bad {
        return None;
    }
    text.replace('_', "").parse().ok()
}

impl FromJson for i64 {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        let found = match value {
            Value::Bool(b) => Some(i64::from(*b)),
            Value::Number(n) => n.as_i64().or_else(|| {
                let f = n.as_f64()?;
                (f.abs() < 9.0e18).then_some(f.trunc() as i64)
            }),
            Value::String(text) => python_int(text),
            Value::Null => {
                errors.none();
                return None;
            }
            _ => None,
        };
        if found.is_none() {
            errors.add("value is not a valid integer", "type_error.integer", None);
        }
        found
    }
}

impl FromJson for f64 {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        let found = match value {
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            Value::Number(n) => n.as_f64(),
            Value::String(text) => text.trim().parse().ok(),
            Value::Null => {
                errors.none();
                return None;
            }
            _ => None,
        };
        if found.is_none() {
            errors.add("value is not a valid float", "type_error.float", None);
        }
        found
    }
}

impl FromJson for bool {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        let found = match value {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => match n.as_f64() {
                Some(f) if f == 0.0 => Some(false),
                Some(f) if f == 1.0 => Some(true),
                _ => None,
            },
            Value::String(text) => match text.to_lowercase().as_str() {
                "0" | "off" | "f" | "false" | "n" | "no" => Some(false),
                "1" | "on" | "t" | "true" | "y" | "yes" => Some(true),
                _ => None,
            },
            Value::Null => {
                errors.none();
                return None;
            }
            _ => None,
        };
        if found.is_none() {
            errors.add(
                "value could not be parsed to a boolean",
                "type_error.bool",
                None,
            );
        }
        found
    }
}

impl<T: FromJson> FromJson for Option<T> {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        match value {
            Value::Null => Some(None),
            _ => T::from_json(value, errors).map(Some),
        }
    }
}

impl<T: FromJson> FromJson for Vec<T> {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        let Value::Array(items) = value else {
            if value.is_null() {
                errors.none();
            } else {
                errors.add("value is not a valid list", "type_error.list", None);
            }
            return None;
        };
        let before = errors.found.len();
        let read: Vec<T> = items
            .iter()
            .enumerate()
            .filter_map(|(i, v)| errors.at(i, |e| T::from_json(v, e)))
            .collect();
        (errors.found.len() == before).then_some(read)
    }
}

impl<T: FromJson> FromJson for BTreeMap<String, T> {
    fn from_json(value: &Value, errors: &mut Errors) -> Option<Self> {
        let Value::Object(items) = value else {
            if value.is_null() {
                errors.none();
            } else {
                errors.add("value is not a valid dict", "type_error.dict", None);
            }
            return None;
        };
        let before = errors.found.len();
        let read: BTreeMap<String, T> = items
            .iter()
            .filter_map(|(k, v)| {
                let value = errors.at(k.as_str(), |e| T::from_json(v, e))?;
                Some((k.clone(), value))
            })
            .collect();
        (errors.found.len() == before).then_some(read)
    }
}

/// An enum value that is none of the members.
pub fn not_a_member(errors: &mut Errors, members: &[&str]) {
    let listed: Vec<String> = members.iter().map(|m| format!("'{m}'")).collect();
    let msg = format!(
        "value is not a valid enumeration member; permitted: {}",
        listed.join(", ")
    );
    errors.add(
        &msg,
        "type_error.enum",
        Some(json!({ "enum_values": members })),
    );
}

/// `ge`, `gt`, `le`, `lt` of `Field` and `Query`.
pub fn number_limit(errors: &mut Errors, holds: bool, limit: &str, value: Value) {
    if holds {
        return;
    }
    let (words, code) = match limit {
        "ge" => ("greater than or equal to", "not_ge"),
        "gt" => ("greater than", "not_gt"),
        "le" => ("less than or equal to", "not_le"),
        _ => ("less than", "not_lt"),
    };
    errors.add(
        &format!("ensure this value is {words} {value}"),
        &format!("value_error.number.{code}"),
        Some(json!({ "limit_value": value })),
    );
}

/// `min_length` and `max_length` of a string.
pub fn length_limit(errors: &mut Errors, text: &str, min: Option<usize>, max: Option<usize>) {
    let length = text.chars().count();
    let (limit, words, code) = match (min, max) {
        (Some(min), _) if length < min => (min, "at least", "min_length"),
        (_, Some(max)) if length > max => (max, "at most", "max_length"),
        _ => return,
    };
    errors.add(
        &format!("ensure this value has {words} {limit} characters"),
        &format!("value_error.any_str.{code}"),
        Some(json!({ "limit_value": limit })),
    );
}

/// A `datetime` as FastAPI writes it: `isoformat()`.
#[derive(Debug, Clone, Default)]
pub struct DateTime {
    pub at: chrono::NaiveDateTime,
    /// Seconds east of UTC; none for a naive value.
    pub offset: Option<i32>,
}

impl DateTime {
    pub fn isoformat(&self) -> String {
        let micro = self.at.and_utc().timestamp_subsec_micros();
        let mut text = self.at.format("%Y-%m-%dT%H:%M:%S").to_string();
        if micro != 0 {
            text.push_str(&format!(".{micro:06}"));
        }
        if let Some(offset) = self.offset {
            let sign = if offset < 0 { '-' } else { '+' };
            let minutes = offset.unsigned_abs() / 60;
            text.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
        }
        text
    }
}

impl serde::Serialize for DateTime {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.isoformat())
    }
}

/// `dt.replace(tzinfo=utc).isoformat()` with `Z` for `+00:00`.
#[derive(Debug, Clone, Default)]
pub struct UtcZ(pub DateTime);

impl serde::Serialize for UtcZ {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let utc = DateTime {
            at: self.0.at,
            offset: None,
        };
        to.serialize_str(&format!("{}Z", utc.isoformat()))
    }
}
