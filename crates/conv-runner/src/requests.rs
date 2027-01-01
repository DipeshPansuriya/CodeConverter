//! What is asked of both apps: the operations of the old app's own OpenAPI
//! document, then the routes the graph knows. Every value is made up here. The
//! document comes from the box: it is data, and every size is capped.

use crate::bodies::Action;
use crate::judge::{Rows, plain};
use conv_core::front::shape;
use serde_json::{Map, Value, json};

/// Routes beyond this are listed as not compared.
pub const MOST_ROUTES: usize = 60;
const DEEPEST: u8 = 4;
const MOST_KEYS: usize = 40;
/// The most a made-up body may take, and the longest path asked.
const MOST_BODY: usize = 64 * 1024;
const LONGEST_PATH: usize = 300;

/// A route the graph knows.
#[derive(Debug, Clone)]
pub struct Route {
    pub method: String,
    pub path: String,
    /// Some check of who calls was seen on it.
    pub guarded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    None,
    Json(Value),
    /// The route takes one, and no source says of what.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Planned {
    pub method: String,
    /// As the source writes it.
    pub path: String,
    /// What is sent: the path with made-up values.
    pub sent: String,
    pub body: Body,
    pub guarded: bool,
    /// A check was seen in the source. A document can declare a login for
    /// every operation, also for those that take anyone.
    pub checked: bool,
    /// Bodies the app is to turn down, each with what is wrong with it.
    pub others: Vec<(String, Value)>,
    /// Why no body is known.
    pub why: Option<String>,
}

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// Two paths that differ only in the names of their parameters are one.
fn key(method: &str, path: &str) -> String {
    let parts: Vec<String> = path
        .trim_matches('/')
        .split('/')
        .map(|p| {
            if p.starts_with('{') {
                "{}".into()
            } else {
                p.to_ascii_lowercase()
            }
        })
        .collect();
    format!("{} {}", method.to_ascii_uppercase(), parts.join("/"))
}

/// The value of a path parameter from its name or its constraint.
fn path_value(part: &str, types: &Map<String, Value>) -> String {
    let inner = part.trim_matches(['{', '}', '*', '?']);
    let (name, constraint) = inner.split_once(':').unwrap_or((inner, ""));
    let name = name.trim_end_matches('?');
    if let Some(sample) = types.get(name) {
        return match sample {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
    }
    match constraint {
        "guid" => "00000000-0000-4000-8000-000000000001".into(),
        "int" | "long" => "1".into(),
        _ if name.to_ascii_lowercase().ends_with("id") => "1".into(),
        _ => "made-up".into(),
    }
}

fn filled(path: &str, types: &Map<String, Value>) -> Option<String> {
    let parts: Vec<String> = path
        .split('/')
        .map(|p| {
            if p.starts_with('{') {
                path_value(p, types)
            } else {
                p.to_string()
            }
        })
        .collect();
    let sent = parts.join("/");
    let fine = sent.starts_with('/')
        && sent.len() < 2000
        && sent.chars().all(|c| c.is_ascii_graphic() && c != '#');
    fine.then_some(sent)
}

fn resolve<'a>(document: &'a Value, schema: &'a Value) -> &'a Value {
    let mut schema = schema;
    for _ in 0..DEEPEST {
        let Some(to) = schema.get("$ref").and_then(Value::as_str) else {
            break;
        };
        let Some(found) = to.strip_prefix('#').and_then(|p| document.pointer(p)) else {
            break;
        };
        schema = found;
    }
    schema
}

/// A made-up value of this schema.
fn made(document: &Value, schema: &Value, depth: u8, room: &mut usize) -> Value {
    // Spent: what is left out makes the whole body too large to use.
    if *room == 0 {
        return Value::Null;
    }
    *room = room.saturating_sub(8);
    let schema = resolve(document, schema);
    if let Some(first) = schema.get("enum").and_then(|e| e.get(0)) {
        let size = first
            .as_str()
            .map_or_else(|| first.to_string().len(), str::len);
        if size >= *room {
            *room = 0;
            return Value::Null;
        }
        *room -= size;
        return first.clone();
    }
    for whole in ["allOf", "oneOf", "anyOf"] {
        if let Some(first) = schema.get(whole).and_then(|e| e.get(0))
            && depth < DEEPEST
        {
            return made(document, first, depth + 1, room);
        }
    }
    let kind = match schema.get("type") {
        Some(Value::String(one)) => one.as_str(),
        Some(Value::Array(all)) => all
            .iter()
            .filter_map(Value::as_str)
            .find(|k| *k != "null")
            .unwrap_or("string"),
        _ if schema.get("properties").is_some() => "object",
        _ => "string",
    };
    match kind {
        "integer" => json!(1),
        "number" => json!(1.5),
        "boolean" => json!(true),
        "array" if depth < DEEPEST => {
            let item = schema.get("items").unwrap_or(&Value::Null);
            json!([made(document, item, depth + 1, room)])
        }
        "object" if depth < DEEPEST => {
            let properties = schema.get("properties").and_then(Value::as_object);
            Value::Object(
                properties
                    .into_iter()
                    .flatten()
                    .take(MOST_KEYS)
                    .map_while(|(name, s)| {
                        *room = room.saturating_sub(name.len());
                        (*room > 0)
                            .then(|| (name.clone(), named(document, name, s, depth + 1, room)))
                    })
                    .collect(),
            )
        }
        "array" => json!([]),
        "object" => json!({}),
        _ => json!(match schema.get("format").and_then(Value::as_str) {
            Some("email") => "made-up@example.invalid",
            Some("date-time") => "2001-02-03T04:05:06Z",
            Some("date") => "2001-02-03",
            Some("uuid") => "00000000-0000-4000-8000-000000000001",
            _ => "made-up",
        }),
    }
}

fn named(document: &Value, name: &str, schema: &Value, depth: u8, room: &mut usize) -> Value {
    let value = made(document, schema, depth, room);
    if value == "made-up" && name.to_ascii_lowercase().contains("email") {
        return json!("made-up@example.invalid");
    }
    value
}

/// The path that `servers` puts before every path.
fn prefix(document: &Value) -> String {
    let url = document
        .pointer("/servers/0/url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("", |at| &rest[at..]),
        None => url,
    };
    path.trim_end_matches('/').to_string()
}

/// The operations of the document, then the routes of the graph that it does
/// not have.
pub fn plan(document: Option<&Value>, routes: &[Route]) -> Vec<Planned> {
    let guarded = |wanted: &str| {
        routes
            .iter()
            .any(|r| r.guarded && key(&r.method, &r.path) == wanted)
    };
    let mut planned: Vec<(String, Planned)> = Vec::new();
    if let Some(document) = document {
        let before = prefix(document);
        let paths = document.get("paths").and_then(Value::as_object);
        for (path, item) in paths.into_iter().flatten().take(4 * MOST_ROUTES) {
            if before.len() + path.len() > LONGEST_PATH {
                continue;
            }
            let path = plain(&format!("{before}{path}"));
            for method in METHODS {
                let Some(operation) = item.get(method) else {
                    continue;
                };
                let mut types = Map::new();
                let mut query = Vec::new();
                let parameters = [item.get("parameters"), operation.get("parameters")];
                for parameter in parameters
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_array)
                    .flatten()
                {
                    let parameter = resolve(document, parameter);
                    let Some(name) = parameter.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let schema = parameter.get("schema").unwrap_or(&Value::Null);
                    let mut room = LONGEST_PATH;
                    let value = made(document, schema, DEEPEST, &mut room);
                    match parameter.get("in").and_then(Value::as_str) {
                        Some("path") => {
                            types.insert(name.to_string(), value);
                        }
                        Some("query") if parameter.get("required") == Some(&json!(true)) => {
                            let value = value
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_string);
                            query.push(format!("{name}={value}"));
                        }
                        _ => {}
                    }
                }
                let body = operation.get("requestBody").map(|b| resolve(document, b));
                let body = match body {
                    None => Body::None,
                    Some(body) => body.pointer("/content/application~1json/schema").map_or(
                        Body::Unknown,
                        |s| {
                            let mut room = MOST_BODY;
                            let value = made(document, s, 0, &mut room);
                            match room {
                                0 => Body::Unknown,
                                _ => Body::Json(value),
                            }
                        },
                    ),
                };
                let Some(mut sent) = filled(&path, &types) else {
                    continue;
                };
                if !query.is_empty() {
                    sent = format!("{sent}?{}", query.join("&"));
                }
                if sent.len() > 2 * LONGEST_PATH {
                    continue;
                }
                let found = key(method, &path);
                let secured = operation
                    .get("security")
                    .or_else(|| document.get("security"))
                    .and_then(Value::as_array)
                    .is_some_and(|s| !s.is_empty());
                planned.push((
                    found.clone(),
                    Planned {
                        method: method.to_ascii_uppercase(),
                        path: path.clone(),
                        sent,
                        body,
                        guarded: secured || guarded(&found),
                        checked: guarded(&found),
                        others: Vec::new(),
                        why: None,
                    },
                ));
            }
        }
    }
    for route in routes {
        let found = key(&route.method, &route.path);
        let path = if route.path.starts_with('/') {
            plain(&route.path)
        } else {
            format!("/{}", plain(&route.path))
        };
        if let Some(there) = planned.iter_mut().find(|(k, _)| *k == found) {
            // The graph's own writing of the path is what the user knows.
            there.1.path = path;
            continue;
        }
        let Some(sent) = filled(&path, &Map::new()) else {
            continue;
        };
        let method = route.method.to_ascii_uppercase();
        if !METHODS.contains(&method.to_ascii_lowercase().as_str()) {
            continue;
        }
        let body = match method.as_str() {
            "GET" | "DELETE" => Body::None,
            _ => Body::Unknown,
        };
        planned.push((
            found,
            Planned {
                method,
                path,
                sent,
                body,
                guarded: route.guarded,
                checked: route.guarded,
                others: Vec::new(),
                why: None,
            },
        ));
    }
    planned.into_iter().map(|(_, p)| p).collect()
}

/// Gives the routes that no document describes the bodies that the source of
/// the old app is certain about.
pub(crate) fn typed(planned: &mut [Planned], actions: &[Action]) {
    for one in planned.iter_mut().filter(|p| p.body == Body::Unknown) {
        let wanted = key(&one.method, &one.path);
        let found: Vec<&Action> = actions
            .iter()
            .filter(|a| key(&a.method, &a.path) == wanted)
            .collect();
        let [action] = found[..] else {
            one.why = Some("no single controller action is this route".into());
            continue;
        };
        match &action.body {
            Ok(None) => one.body = Body::None,
            Ok(Some(made)) => {
                if made.good.to_string().len() > MOST_BODY {
                    one.why = Some("the body would be too large".into());
                    continue;
                }
                one.body = Body::Json(made.good.clone());
                let missing = made.missing.iter();
                let missing = missing.map(|(f, b)| (format!("a body without `{f}`"), b.clone()));
                let wrong = made.wrong.iter();
                let wrong = wrong.map(|(f, b)| (format!("a wrong type for `{f}`"), b.clone()));
                one.others = missing.chain(wrong).map(|(w, b)| (plain(&w), b)).collect();
            }
            Err(why) => one.why = Some(plain(why)),
        }
    }
}

/// What the app itself answered when rows were made or listed, each with the
/// shape of the address it came from: the values that stand for real rows.
#[derive(Default)]
pub(crate) struct Known(Vec<(Vec<String>, Value)>);

/// A name as two spellings of it have it.
fn bare(name: &str) -> String {
    name.to_ascii_lowercase().replace(['-', '_'], "")
}

/// A value that can stand in a path as it is.
fn in_path(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return None,
    };
    let fine = !text.is_empty()
        && text.len() <= 200
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"/\\?#%{}".contains(&b));
    fine.then_some(text)
}

/// The first value of this name, the outer ones first; of a list, its first.
fn named_value(value: &Value, name: &str, depth: u8) -> Option<String> {
    match value {
        Value::Array(all) => named_value(all.first()?, name, depth),
        Value::Object(all) => all
            .iter()
            .filter(|(key, _)| bare(key) == name)
            .find_map(|(_, v)| in_path(v))
            .or_else(|| {
                (depth < DEEPEST).then_some(())?;
                all.values().find_map(|v| named_value(v, name, depth + 1))
            }),
        _ => None,
    }
}

impl Known {
    pub fn add(&mut self, path: &str, answer: &[u8]) {
        if let Ok(value) = serde_json::from_slice(answer) {
            self.0.push((shape(path), value));
        }
    }

    /// The value of the parameter `name` that follows `before`: of a row that
    /// came from that very address, by its name or as its `id`; else, by its
    /// name only, from anywhere.
    fn value(&self, before: &[String], name: &str) -> Option<String> {
        let name = bare(name);
        let near = self.0.iter().filter(|(from, _)| from == before);
        near.clone()
            .find_map(|(_, v)| named_value(v, &name, 0))
            .or_else(|| {
                name.ends_with("id")
                    .then(|| near.clone().find_map(|(_, v)| named_value(v, "id", 0)))
                    .flatten()
            })
            .or_else(|| {
                (name != "id")
                    .then(|| self.0.iter().find_map(|(_, v)| named_value(v, &name, 0)))
                    .flatten()
            })
    }

    /// `path` with a real value in each parameter; `None` where one has none.
    pub fn fill(&self, path: &str) -> Option<String> {
        let shape = shape(path);
        let mut at = 0;
        let mut parts = Vec::new();
        for part in path.split('/') {
            if part.is_empty() {
                parts.push(String::new());
                continue;
            }
            if part.starts_with('{') {
                let inner = part.trim_matches(['{', '}', '*', '?']);
                let name = inner.split(':').next().unwrap_or(inner);
                parts.push(self.value(&shape[..at], name.trim_end_matches('?'))?);
            } else {
                parts.push(part.to_string());
            }
            at += 1;
        }
        let filled = parts.join("/");
        (filled.starts_with('/') && filled.chars().all(|c| c.is_ascii_graphic())).then_some(filled)
    }

    /// Puts real rows into what is asked; the query stays as it was.
    pub fn put(&self, planned: &mut [Planned]) {
        for one in planned.iter_mut().filter(|p| p.path.contains('{')) {
            let Some(mut sent) = self.fill(&one.path) else {
                continue;
            };
            if let Some((_, query)) = one.sent.split_once('?') {
                sent = format!("{sent}?{query}");
            }
            one.sent = sent;
        }
    }
}

/// An edit that repeats what a row holds changes nothing, and shows nothing:
/// its made-up texts are others than those the rows were made with.
pub(crate) fn changed(planned: &mut [Planned]) {
    for one in planned
        .iter_mut()
        .filter(|p| ["PUT", "PATCH"].contains(&p.method.as_str()))
    {
        if let Body::Json(body) = &mut one.body {
            marked(body, "-changed");
        }
    }
}

/// Puts `end` after every password.
pub(crate) fn marked_passwords(value: &mut Value, end: &str) {
    match value {
        Value::Object(all) => {
            for (key, inner) in all {
                match inner {
                    Value::String(s) if key.to_ascii_lowercase().contains("password") => {
                        s.push_str(end);
                    }
                    other => marked_passwords(other, end),
                }
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|v| marked_passwords(v, end)),
        _ => {}
    }
}

/// Puts `end` after every made-up text, so that two rows can be told apart.
pub(crate) fn marked(value: &mut Value, end: &str) {
    match value {
        Value::String(s) if s == "made-up" => s.push_str(end),
        Value::Array(all) => all.iter_mut().for_each(|v| marked(v, end)),
        Value::Object(all) => all.values_mut().for_each(|v| marked(v, end)),
        _ => {}
    }
}

/// The addresses that make a relation: a POST without a body to a path that
/// also has a DELETE, as a follow or a favourite has.
pub(crate) fn relations(planned: &[Planned]) -> Vec<&Planned> {
    planned
        .iter()
        .filter(|p| p.method == "POST" && p.body == Body::None)
        .filter(|p| {
            let removed = key("DELETE", &p.path);
            planned.iter().any(|d| key(&d.method, &d.path) == removed)
        })
        .collect()
}

/// Whether a name in a body or a query names a row.
fn names_one(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    ["id", "ids", "key"].contains(&low.as_str())
        || ["Id", "ID", "Ids", "IDs", "_id", "_ids"]
            .iter()
            .any(|end| name.ends_with(end))
        || ["slug", "guid", "userid", "username"]
            .iter()
            .any(|end| low.ends_with(end))
}

/// Whether a row of `rows` holds this value.
fn there(rows: &Rows, value: &Value) -> bool {
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.to_ascii_lowercase()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let Some(wanted) = text(value) else {
        return false;
    };
    rows.values()
        .flatten()
        .filter_map(Value::as_object)
        .any(|row| row.values().any(|v| text(v).as_ref() == Some(&wanted)))
}

/// The body with made-up texts of this one request's own (`tag`), so that no
/// two requests send the same name, mail or other value. A value that names a
/// row that is there stays.
pub(crate) fn own(body: &Value, tag: &str, rows: &Rows) -> Value {
    fn put(value: &mut Value, key: &str, tag: &str, rows: &Rows) {
        let keep = names_one(key) && there(rows, value);
        match value {
            Value::String(s) if s.starts_with("made-up") && !keep => match s.find('@') {
                Some(at) => s.insert_str(at, &format!("-{tag}")),
                None => s.push_str(&format!("-{tag}")),
            },
            Value::Array(all) => all.iter_mut().for_each(|v| put(v, key, tag, rows)),
            Value::Object(all) => all.iter_mut().for_each(|(k, v)| put(v, k, tag, rows)),
            _ => {}
        }
    }
    let mut body = body.clone();
    put(&mut body, "", tag, rows);
    body
}

/// Whether a body holds a value that an app may want to be its only one.
pub(crate) fn holds_a_name(body: &Value) -> bool {
    match body {
        Value::Object(all) => all.iter().any(|(k, v)| {
            let low = k.to_ascii_lowercase();
            ["email", "name", "title", "slug"]
                .iter()
                .any(|w| low.contains(w))
                && v.is_string()
                || holds_a_name(v)
        }),
        Value::Array(all) => all.iter().any(holds_a_name),
        _ => false,
    }
}

/// The login body `login`, with the password, mail and name that `written`
/// sent.
pub(crate) fn signing_in(login: &mut Value, written: &Value) {
    fn sent<'a>(value: &'a Value, word: &str) -> Option<&'a Value> {
        match value {
            Value::Object(all) => all
                .iter()
                .find(|(k, v)| k.to_ascii_lowercase().contains(word) && v.is_string())
                .map(|(_, v)| v)
                .or_else(|| all.values().find_map(|v| sent(v, word))),
            Value::Array(all) => all.iter().find_map(|v| sent(v, word)),
            _ => None,
        }
    }
    match login {
        Value::Object(all) => {
            for (key, value) in all {
                let low = key.to_ascii_lowercase();
                let word = ["password", "email", "name"]
                    .iter()
                    .find(|w| low.contains(*w));
                match word.and_then(|w| sent(written, w)) {
                    Some(found) if value.is_string() => *value = found.clone(),
                    _ => signing_in(value, written),
                }
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|v| signing_in(v, written)),
        _ => {}
    }
}

/// Whether what is sent names a row: in the path or the query by its name, in
/// the body by a value that a row of `rows` holds.
pub(crate) fn names_a_row(route: &Planned, rows: &Rows) -> bool {
    fn within(value: &Value, rows: &Rows) -> bool {
        match value {
            Value::Object(all) => all
                .iter()
                .any(|(k, v)| (names_one(k) && there(rows, v)) || within(v, rows)),
            Value::Array(all) => all.iter().any(|v| within(v, rows)),
            _ => false,
        }
    }
    let query = route.sent.split_once('?').map_or("", |(_, q)| q);
    let query = query
        .split('&')
        .any(|one| names_one(one.split('=').next().unwrap_or_default()));
    let body = matches!(&route.body, Body::Json(value) if within(value, rows));
    route.path.contains('{') || query || body
}

/// Whether two requests are about one path.
pub(crate) fn same_path(a: &Planned, b: &Planned) -> bool {
    key("", &a.path) == key("", &b.path)
}

/// The routes that make a row when they are asked, those of a row last: a POST
/// with a body that neither makes a user nor signs one in.
pub(crate) fn creates(planned: &[Planned]) -> Vec<&Planned> {
    let mut all: Vec<&Planned> = planned
        .iter()
        .filter(|p| p.method == "POST" && matches!(p.body, Body::Json(_)))
        .filter(|p| {
            !is_one_of(
                p,
                &["register", "signup", "users", "login", "signin", "token"],
            )
        })
        .collect();
    all.sort_by_key(|p| p.path.matches('{').count());
    all
}

/// A route that makes a user or signs one in, by its path.
pub fn is_one_of(planned: &Planned, ends: &[&str]) -> bool {
    let last = planned
        .path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .replace(['-', '_'], "");
    planned.method == "POST" && ends.contains(&last.as_str())
}

/// The body with the name and password of a made-up user in the places that ask
/// for them.
pub fn as_user(body: &Body, who: &str) -> Value {
    fn put(value: &mut Value, who: &str) {
        match value {
            Value::Object(all) => {
                for (key, inner) in all {
                    let key = key.to_ascii_lowercase();
                    if key.contains("password") {
                        *inner = json!("Made-up-Passw0rd!");
                    } else if key.contains("email") {
                        *inner = json!(format!("{who}@example.invalid"));
                    } else if key.contains("name") {
                        *inner = json!(who);
                    } else {
                        put(inner, who);
                    }
                }
            }
            Value::Array(all) => all.iter_mut().for_each(|v| put(v, who)),
            _ => {}
        }
    }
    let mut value = match body {
        Body::Json(value) => value.clone(),
        _ => json!({"email": "", "username": "", "password": "", "name": ""}),
    };
    put(&mut value, who);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_come_from_the_document_first_then_the_graph() {
        let document = json!({
            "openapi": "3.0.1",
            "paths": {"/api/items/{id}": {"put": {
                "parameters": [{"name": "id", "in": "path", "schema": {"type": "integer"}}],
                "requestBody": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/I"}}}}
            }}},
            "components": {"schemas": {"I": {"type": "object", "properties": {
                "ownerEmail": {"type": "string"}, "tags": {"type": "array", "items": {"$ref": "#/components/schemas/I"}}
            }}}}
        });
        let route = |method: &str, path: &str| Route {
            method: method.into(),
            path: path.into(),
            guarded: true,
        };
        let planned = plan(
            Some(&document),
            &[
                route("PUT", "/api/items/{id:int}"),
                route("POST", "api/other"),
            ],
        );
        assert_eq!(planned.len(), 2, "{planned:?}");
        assert_eq!(
            (planned[0].sent.as_str(), planned[0].guarded),
            ("/api/items/1", true)
        );
        let Body::Json(body) = &planned[0].body else {
            panic!("{planned:?}")
        };
        // A schema that holds itself ends.
        assert_eq!(body["ownerEmail"], "made-up@example.invalid");
        assert_eq!(planned[1].body, Body::Unknown);
    }

    #[test]
    fn a_path_takes_the_rows_that_the_app_made() {
        let mut known = Known::default();
        known.add(
            "/api/users",
            br#"{"user":{"id":7,"userName":"made-up-user-a"}}"#,
        );
        known.add(
            "/api/things",
            br#"{"thing":{"slug":"made-up","owner":{"id":9}}}"#,
        );
        known.add(
            "/api/things/{slug}/notes",
            br#"{"note":{"id":3,"author":{"id":9}}}"#,
        );
        known.add("/api/lists", br#"{"items":[{"listId":"l-1"}]}"#);
        for (path, filled) in [
            ("/api/things/{slug}", Some("/api/things/made-up")),
            (
                "/api/things/{slug}/notes/{id}",
                Some("/api/things/made-up/notes/3"),
            ),
            // By its name from anywhere.
            (
                "/api/profiles/{username}/follow",
                Some("/api/profiles/made-up-user-a/follow"),
            ),
            ("/api/lists/{listId:int}", Some("/api/lists/l-1")),
            // An `id` of another kind of row is not taken.
            ("/api/others/{id}", None),
            ("/api/things/{missing}", None),
        ] {
            assert_eq!(known.fill(path).as_deref(), filled, "{path}");
        }
        // A value that would be another path is not put into one.
        let mut odd = Known::default();
        odd.add("/a", br#"{"id":"../x"}"#);
        assert_eq!(odd.fill("/a/{id}"), None);
    }

    /// N11: a small document made a 23 MB request body.
    #[test]
    fn a_small_document_cannot_make_a_large_request() {
        let mut properties = Map::new();
        for n in 0..40 {
            properties.insert(format!("p{n}"), json!({"$ref": "#/components/schemas/I"}));
        }
        let post = |schema: Value| json!({"post": {"requestBody": {"content": {"application/json": {"schema": schema}}}}});
        let document = json!({
            "paths": {
                "/api/deep": post(json!({"$ref": "#/components/schemas/I"})),
                "/api/long": post(json!({"type": "object", "properties": {("n".repeat(100_000)): {}}})),
                (format!("/api/{}", "x".repeat(1000))): post(json!({})),
            },
            "components": {"schemas": {"I": {"type": "object", "properties": properties}}}
        });
        let planned = plan(Some(&document), &[]);
        assert_eq!(planned.len(), 2, "a path that long is not asked");
        for one in planned {
            assert_eq!(one.body, Body::Unknown, "{}", one.path);
        }
    }

    /// N14: the path of a document is shown to the user.
    #[test]
    fn a_path_is_kept_without_direction_characters() {
        let document = json!({"paths": {"/api/{a\u{202e}\n}": {"get": {}}}});
        let planned = plan(Some(&document), &[]);
        assert_eq!(planned[0].path, "/api/{a}");
    }

    #[test]
    fn each_request_sends_its_own_values_and_keeps_those_that_name_a_row() {
        let rows = Rows::from([(
            "Posts".to_owned(),
            vec![json!({"Id": 1, "Slug": "made-up"})],
        )]);
        let body = json!({"slug": "made-up", "user": {"username": "made-up-changed", "email": "made-up@example.invalid"}, "id": 1});
        let sent = own(&body, "a", &rows);
        assert_eq!(sent["slug"], "made-up");
        assert_eq!(sent["user"]["username"], "made-up-changed-a");
        assert_eq!(sent["user"]["email"], "made-up-a@example.invalid");
        assert_eq!(sent["id"], 1);
        let route = |body: Value| Planned {
            method: "PUT".into(),
            path: "/api/user".into(),
            sent: "/api/user".into(),
            body: Body::Json(body),
            guarded: true,
            checked: true,
            others: Vec::new(),
            why: None,
        };
        // A new value names no row; a value a row holds does.
        assert!(!names_a_row(
            &route(json!({"username": "made-up-changed"})),
            &rows
        ));
        assert!(names_a_row(&route(json!({"postId": 1})), &rows));
        assert!(names_a_row(
            &route(json!({"a": [{"slug": "made-up"}]})),
            &rows
        ));
        assert!(!names_a_row(&route(json!({"postId": 7})), &rows));
    }
}
