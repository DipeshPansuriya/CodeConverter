//! `src/conv_routes.rs`: every route of the project with its inputs. A route
//! with a dependency, or with anything that is not read, answers 501 and runs
//! nothing.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::RouteAccess;
use conv_core::report::{NOT_CONVERTED, UNCONVERTED};
use tree_sitter::Node;

use crate::python::analyze::{Found, line};
use crate::python::index::{Index, Value, arguments, bare, subscripted};
use crate::python::rules::{Rules, status_code};
use crate::rustgen::ident;

use super::access::{Handlers, ROUTE_KEYWORDS};
use super::database::{self, Database};
use super::login;
use super::models::{
    Models, Ty, checks, is_call_to, limit_name, number, one, optional, plain_of, string_literal,
};
use super::surface;

#[derive(Clone, Copy, PartialEq)]
enum From {
    Path,
    Query,
    Header,
    Body,
}

struct Input<'a> {
    name: &'a str,
    alias: String,
    from: From,
    ty: Ty,
    default: Option<String>,
    limits: Vec<(&'static str, String)>,
    embed: bool,
}

/// The `{name}` parts of a path; `{name:path}` takes the rest of it.
fn path_names(path: &str) -> BTreeSet<&str> {
    path.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}'))
        .map(|(n, _)| n.split(':').next().unwrap_or(n))
        .collect()
}

fn axum_path(path: &str) -> Option<String> {
    let mut out = Vec::new();
    for segment in path.split('/') {
        let made = match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            Some(name) => match name.split_once(':') {
                Some((name, "path")) => format!("{{*{name}}}"),
                Some(_) => return None,
                None => format!("{{{name}}}"),
            },
            None if segment.contains(['{', '}', '*', ':']) => return None,
            None => segment.to_owned(),
        };
        out.push(made);
    }
    let out = out.join("/");
    out.starts_with('/').then_some(out)
}

/// What a parameter asks for, when it is a dependency.
fn dependency(index: &Index<'_>, scope: usize, nodes: [Option<Node<'_>>; 2]) -> Option<String> {
    nodes.into_iter().flatten().find_map(|node| {
        let written = index.source(scope, node);
        // `Db = Annotated[Session, Depends(get_db)]`.
        let alias = index
            .constant(scope, node)
            .map(|(at, value)| index.source(at, value));
        [Some(written), alias]
            .into_iter()
            .flatten()
            .find_map(|text| {
                let after = ["Depends(", "Security("]
                    .iter()
                    .find_map(|mark| text.split_once(mark))?;
                let name = after.1.split([')', ',']).next().unwrap_or("");
                Some(name.chars().take(60).collect())
            })
    })
}

/// The function of the project that `Depends(name)` names.
fn depended<'a>(index: &Index<'a>, scope: usize, default: Option<Node<'a>>) -> Option<usize> {
    let default = default?;
    if !is_call_to(index, scope, default, "Depends") {
        return None;
    }
    let module = index.scopes[scope].module;
    let (plain, _) = arguments(bare(default), index.text(module));
    match index.eval(scope, *plain.first()?, 1) {
        Value::Function(f) => Some(f),
        _ => None,
    }
}

fn inputs<'a>(
    index: &Index<'a>,
    models: &mut Models<'_, 'a>,
    f: usize,
    path: &str,
    depth: usize,
) -> Result<Vec<Input<'a>>, String> {
    let function = &index.functions[f];
    let scope = function.outer;
    let in_path = path_names(path);
    let mut found = Vec::new();
    for p in &function.parameters {
        let name = p.name;
        let why = |what: &str| format!("the input {name} {what}");
        // What a dependency reads is an input of the route too. The route is
        // closed all the same: these only say what a request may hold.
        if dependency(index, scope, [p.annotation, p.default]).is_some() {
            if let Some(of) = depended(index, scope, p.default).filter(|_| depth < 4) {
                for input in inputs(index, models, of, path, depth + 1).unwrap_or_default() {
                    let known = |i: &Input<'_>| i.from == input.from && i.alias == input.alias;
                    if !found.iter().any(known) && !found.iter().any(|i| i.name == input.name) {
                        found.push(input);
                    }
                }
            }
            continue;
        }
        let annotation = p.annotation.ok_or_else(|| why("has no type"))?;
        let written = index.source(scope, annotation);
        let last = written.rsplit('.').next().unwrap_or(written);
        if ["Request", "Response", "BackgroundTasks"].contains(&last) {
            continue;
        }
        let ty = models
            .ty(scope, annotation, &[])
            .map_err(|e| why(&format!("is not certain: {e}")))?;
        let mut marker = p.default.filter(|d| {
            ["Query", "Path", "Header", "Body", "Cookie", "Form", "File"]
                .iter()
                .any(|m| is_call_to(index, scope, *d, m))
        });
        if let Some((base, args)) = subscripted(annotation)
            && index.source(scope, base).ends_with("Annotated")
        {
            if marker.is_some() || args.len() != 2 || bare(args[1]).kind() != "call" {
                return Err(why("has an Annotated part that is not converted"));
            }
            marker = Some(args[1]);
        }
        let mut input = Input {
            name,
            alias: name.to_owned(),
            from: From::Query,
            ty,
            default: None,
            limits: Vec::new(),
            embed: false,
        };
        let mut default = p.default;
        let mut kind = None;
        if let Some(call) = marker {
            let call = bare(call);
            let called = call
                .child_by_field_name("function")
                .ok_or_else(|| why("is not read"))?;
            let called = index.source(scope, called);
            kind = Some(match called.rsplit('.').next().unwrap_or("") {
                "Query" => From::Query,
                "Path" => From::Path,
                "Header" => From::Header,
                "Body" => From::Body,
                other => return Err(why(&format!("is a {other} input, which is not converted"))),
            });
            let (plain, named) = arguments(call, index.text(function.module));
            if p.default.is_some_and(|d| bare(d) == call) {
                default = plain.first().or_else(|| named.get("default")).copied();
            }
            for (key, v) in named {
                let text = index.source(scope, v);
                match key {
                    "default" | "title" | "description" | "example" | "examples" | "deprecated" => {
                    }
                    "alias" => {
                        input.alias = string_literal(text)
                            .ok_or_else(|| why("has an alias that is no literal"))?;
                    }
                    "embed" if text == "True" => input.embed = true,
                    "ge" | "gt" | "le" | "lt" if matches!(plain_of(&input.ty), Ty::Int) => {
                        let n = number(text).ok_or_else(|| why("has a limit that is no number"))?;
                        input.limits.push((limit_name(key), n));
                    }
                    "min_length" | "max_length" if matches!(plain_of(&input.ty), Ty::Str) => {
                        let n = number(text).ok_or_else(|| why("has a limit that is no number"))?;
                        input.limits.push((limit_name(key), n));
                    }
                    other => return Err(why(&format!("has {other}=, which is not converted"))),
                }
            }
        }
        let scalar = matches!(
            plain_of(&input.ty),
            Ty::Str
                | Ty::Int
                | Ty::Float
                | Ty::Bool
                | Ty::Enum(_)
                | Ty::Date
                | Ty::DateTime
                | Ty::Uuid
                | Ty::Checked(_)
        );
        input.from = match kind {
            Some(kind) => kind,
            None if in_path.contains(name) => From::Path,
            None if scalar => From::Query,
            None => From::Body,
        };
        if input.from == From::Header && input.alias == name {
            input.alias = name.replace('_', "-");
        }
        if input.from == From::Header {
            input.alias = input.alias.to_ascii_lowercase();
        }
        let listed = matches!(plain_of(&input.ty), Ty::List(_));
        if matches!(input.from, From::Path | From::Header) && !scalar
            || input.from == From::Query && !(scalar || listed)
        {
            return Err(why("has a type that does not stand there"));
        }
        if let Some(why_not) = models.unsure(&input.ty, true) {
            return Err(why(&format!("is not certain: {why_not}")));
        }
        input.default = match default {
            None if matches!(input.ty, Ty::Optional(_)) && marker.is_none() => Some("None".into()),
            None => None,
            Some(v) if v.kind() == "ellipsis" => None,
            Some(v) => {
                if v.kind() == "none" {
                    input.ty = optional(input.ty);
                }
                Some(
                    models
                        .literal(scope, v, &input.ty)
                        .ok_or_else(|| why("has a default that is not a literal"))?,
                )
            }
        };
        if input.from == From::Path {
            input.default = None;
        }
        found.push(input);
    }
    // The order of the errors: path, query, header, body.
    let order = |f: From| match f {
        From::Path => 0,
        From::Query => 1,
        From::Header => 2,
        From::Body => 3,
    };
    found.sort_by_key(|i| order(i.from));
    Ok(found)
}

/// `struct InputN` and `fn inputN`.
fn input_code(models: &Models<'_, '_>, n: usize, inputs: &[Input<'_>], invalid: &str) -> String {
    let mut out = format!("\npub struct Input{n} {{\n");
    for i in inputs {
        out.push_str(&format!(
            "    pub {}: {},\n",
            ident(i.name),
            models.rust(&i.ty, false)
        ));
    }
    out.push_str(&format!(
        "}}\n\nfn input{n}(request: &Request) -> Result<Input{n}, Response> {{\n    let mut all = Errors::default();\n"
    ));
    let bodies = inputs.iter().filter(|i| i.from == From::Body).count();
    let embedded = bodies > 1 || inputs.iter().any(|i| i.embed);
    if bodies > 0 {
        out.push_str("    let body = request.json()?;\n");
    }
    for (at, i) in inputs.iter().enumerate() {
        let alias = format!("{:?}", i.alias);
        let ty = models.rust(&i.ty, false);
        let (found, place) = match i.from {
            From::Path => (format!("request.path_value({alias})"), "path"),
            From::Query if matches!(plain_of(&i.ty), Ty::List(_)) => {
                (format!("request.query_list({alias})"), "query")
            }
            From::Query => (format!("request.query_value({alias})"), "query"),
            From::Header => (format!("request.header_value({alias})"), "header"),
            From::Body if embedded => (
                format!("body.as_ref().and_then(|b| b.get({alias})).cloned()"),
                "body",
            ),
            From::Body => ("body.clone()".to_owned(), "body"),
        };
        let named = i.from != From::Body || embedded;
        let missing = if named {
            format!("all.at({alias}, |e| e.missing())")
        } else {
            "all.missing()".into()
        };
        let absent = match &i.default {
            Some(default) => format!("Some({default})"),
            None => format!("{{\n                {missing};\n                None\n            }}"),
        };
        let read = format!(
            "let read = <{ty} as FromJson>::from_json(&v, errors);\n{}                read",
            checks(&i.ty, &i.limits, "                ")
        );
        let read = if named {
            format!("all.at({alias}, |errors| {{\n                {read}\n            }})")
        } else {
            format!(
                "{{\n                let errors = &mut *all;\n                {read}\n            }}"
            )
        };
        out.push_str(&format!(
            "    let v{at}: Option<{ty}> = all.at({place:?}, |all| match {found} {{\n        Some(v) => {read},\n        None => {absent},\n    }});\n"
        ));
    }
    out.push_str(&format!(
        "    let complete = all.found.is_empty();\n    match ({}) {{\n",
        (0..inputs.len())
            .map(|a| format!("v{a},"))
            .collect::<String>()
    ));
    let names: String = (0..inputs.len()).map(|a| format!("Some(v{a}),")).collect();
    let fields: String = inputs
        .iter()
        .enumerate()
        .map(|(a, i)| format!("{}: v{a}, ", ident(i.name)))
        .collect();
    out.push_str(&format!(
        "        ({names}) if complete => Ok(Input{n} {{ {fields}}}),\n        _ => Err({invalid}),\n    }}\n}}\n"
    ));
    out
}

pub(super) struct Made {
    pub file: String,
    pub routes: Vec<(String, RouteAccess)>,
    /// The `LOGIN` constant when a route checks one.
    pub login: Option<String>,
}

/// The keywords of the decorator or call that registers a route.
fn keywords<'a>(index: &Index<'a>, found: &Found<'a>) -> BTreeMap<&'a str, Node<'a>> {
    let module = index.scopes[found.scope].module;
    arguments(found.at, index.text(module)).1
}

pub(super) struct Project<'r, 'a> {
    pub index: &'r Index<'a>,
    pub handlers: &'r Handlers,
    pub closed: Option<String>,
    pub database: &'r Database,
    pub source: &'r conv_core::model::Project,
}

/// `functions`: the Rust path of every function of the project.
pub(super) fn routes<'a>(
    project: &Project<'_, 'a>,
    table: &[Found<'a>],
    rules: &mut Rules<'_, '_, 'a>,
    reader: &mut Models<'_, 'a>,
    served: &mut BTreeSet<usize>,
) -> Made {
    let index = project.index;
    let mut code = String::new();
    let mut seen = BTreeSet::new();
    let mut lines: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut routes = Vec::new();
    let mut guarded: Option<String> = None;
    for (n, found) in table.iter().enumerate() {
        let module = index.scopes[found.scope].module;
        let file = index.modules[module].file.path.clone();
        let mut access = RouteAccess {
            verb: found.method.clone(),
            path: found.path.clone(),
            file: file.clone(),
            line: line(found.at),
            open: false,
            why: String::new(),
            reach: None,
            around: Vec::new(),
        };
        let verb = match found.method.as_str() {
            "GET" => Some("get"),
            "POST" => Some("post"),
            "PUT" => Some("put"),
            "DELETE" => Some("delete"),
            "PATCH" => Some("patch"),
            "HEAD" => Some("head"),
            "OPTIONS" => Some("options"),
            _ => None,
        };
        let path = axum_path(&found.path);
        let (Some(verb), Some(path)) = (verb, path) else {
            access.why =
                format!("{NOT_CONVERTED}: its method or path is not known from the source");
            routes.push((file, access));
            continue;
        };
        // The first registration of an address answers it, as in Starlette.
        let shape: String = path
            .split('/')
            .map(|s| if s.starts_with('{') { "{}" } else { s })
            .collect::<Vec<_>>()
            .join("/");
        // Axum prefers a fixed part and answers HEAD with GET; Starlette takes
        // the first that matches. Which answers is not certain: both close.
        // A method that is not known may be any.
        let verbs = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
        let same = |a: &str, b: &str| {
            a == b || !verbs.contains(&a) || matches!((a, b), ("GET", "HEAD") | ("HEAD", "GET"))
        };
        let crossed = table.iter().enumerate().any(|(m, other)| {
            m != n
                && same(&other.method, &found.method)
                && axum_path(&other.path).is_none_or(|p| surface::overlap(&p, &path))
        });
        if !seen.insert((verb, shape)) {
            access.why = format!("{NOT_CONVERTED}: an earlier route has this address");
            routes.push((file, access));
            continue;
        }
        let named = keywords(index, found);
        let mut why = crossed.then(|| "another route can answer this address".to_owned());
        let mut kept = None;
        let mut checked = None;
        if let Some(f) = found.handler {
            let function = &index.functions[f];
            let needs: Vec<String> = function
                .parameters
                .iter()
                .filter(|p| {
                    // A repository on a pool connection asks for no login.
                    !(function.asynchronous
                        && database::provided(index, function.outer, p.default).is_some())
                })
                .filter_map(|p| dependency(index, function.outer, [p.annotation, p.default]))
                .collect();
            if why.is_some() {
            } else if !needs.is_empty()
                && found.listed == 0
                && login::reviewed()
                && surface::route_decorators(index, f)
                && named
                    .keys()
                    .all(|k| ["response_model", "name", "tags"].contains(k))
            {
                let model = named.get("response_model").map(|m| (found.scope, *m));
                match login::current_user(project.source, index, project.database, f, model) {
                    Ok(answer) => checked = Some(answer),
                    Err(e) => why = Some(format!("the login is not read: {e}")),
                }
            } else if !needs.is_empty() || found.listed > 0 {
                let what = if needs.is_empty() {
                    "declared on the route or a router".to_owned()
                } else {
                    needs.join(", ")
                };
                why = Some(format!(
                    "a dependency is not converted, so a login cannot be ruled out: {what}"
                ));
            } else if !surface::route_decorators(index, f) {
                why = Some("another decorator stands on the handler".to_owned());
            }
        } else {
            why = Some("the handler could not be followed".to_owned());
        }
        if why.is_none()
            && let Some(f) = found.handler
            && index.functions[f]
                .parameters
                .iter()
                .any(|p| database::provided(index, index.functions[f].outer, p.default).is_some())
            && let Err(e) = &project.database.address
        {
            why = Some(format!("the database connection is not read: {e}"));
        }
        if why.is_none()
            && let Some(key) = named.keys().find(|k| !ROUTE_KEYWORDS.contains(k))
        {
            why = Some(format!("the route has {key}=, which is not converted"));
        }
        if let Some(f) = found.handler {
            match inputs(index, reader, f, &found.path, 0) {
                Ok(list) if project.handlers.invalid.is_some() || list.is_empty() => {
                    if !list.is_empty() {
                        code.push_str(&input_code(reader, n, &list, "invalid(all.found)"));
                    }
                    kept = Some(list);
                }
                Ok(_) => {
                    why.get_or_insert_with(|| {
                        "the handler of a wrong input is not converted".into()
                    });
                }
                Err(e) => {
                    why.get_or_insert(e);
                }
            }
        }
        let mut guard = String::new();
        if why.is_none()
            && found.varies
            && !found.conditional
            && let Some(settings) = database::path_settings(index).filter(|s| !s.is_empty())
        {
            for (variable, default) in settings {
                let closed = format!("the path under another {variable}");
                guard.push_str(&format!(
                    "    if std::env::vars_os().any(|(n, v)| n.eq_ignore_ascii_case({variable:?}) && v != {default:?}) {{\n        return crate::conv_py::closed({closed:?});\n    }}\n"
                ));
            }
        } else if why.is_none() && found.varies {
            why = Some(
                "a setting may change its path, or it is registered only in some cases".into(),
            );
        }
        if why.is_none() {
            why = project.closed.clone();
        }
        // One login rule per project.
        if why.is_none()
            && let Some(answer) = &checked
        {
            let rule = answer.login.constant();
            if guarded.get_or_insert_with(|| rule.clone()) != &rule {
                why = Some("its login differs from the one of another route".into());
            }
        }
        let body = match (&why, found.handler, &kept) {
            (None, Some(f), Some(list)) if checked.is_some() && list.is_empty() => {
                access.open = true;
                access.why = "the login is checked: converted".into();
                served.insert(f);
                let address = project
                    .database
                    .address
                    .as_deref()
                    .unwrap_or("DATABASE_URL");
                let code = checked
                    .as_ref()
                    .map(login::Answer::code)
                    .unwrap_or_default();
                format!(
                    "{guard}{}",
                    code.replace("{address}", &format!("{address:?}"))
                )
            }
            (None, _, _) if checked.is_some() => {
                let reason = "the handler has inputs beside the login".to_owned();
                access.why = reason.clone();
                format!(
                    "    crate::conv_py::closed({:?})",
                    format!("{} {}: {reason}", found.method, found.path)
                )
            }
            (None, Some(f), Some(list)) => {
                access.open = true;
                match answer(project, rules, reader, f, list, &named, found) {
                    Ok(call) => {
                        served.insert(f);
                        access.why = "no dependency and no login: converted".into();
                        let read = if list.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "    let input = match input{n}(&request) {{\n        Ok(input) => input,\n        Err(answer) => return answer,\n    }};\n"
                            )
                        };
                        format!("{guard}{read}    {call}")
                    }
                    Err(reason) => {
                        access.why = UNCONVERTED.into();
                        let message =
                            format!("{:?}", format!("{} {}: {reason}", found.method, found.path));
                        let read = if list.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "    if let Err(answer) = input{n}(&request) {{\n        return answer;\n    }}\n"
                            )
                        };
                        format!("{guard}{read}    crate::conv_py::closed({message})")
                    }
                }
            }
            _ => {
                let reason = why.unwrap_or_else(|| "its inputs are not read".into());
                access.why = reason.clone();
                format!(
                    "    crate::conv_py::closed({:?})",
                    format!("{} {}: {reason}", found.method, found.path)
                )
            }
        };
        let handler = found
            .handler
            .map_or("", |f| index.functions[f].qualified.as_str());
        code.push_str(&format!(
            "\n/// `{}` `{}`: {} ({}:{})\nasync fn route{n}(path: RawPathParams, Query(query): Query<Vec<(String, String)>>, headers: HeaderMap, bytes: axum::body::Bytes) -> Response {{\n    let request = Request {{\n        path: path.iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),\n        query,\n        headers,\n        body: bytes.to_vec(),\n    }};\n{body}\n}}\n",
            found.method,
            one(&found.path).replace('`', ""),
            one(handler),
            one(&file),
            access.line,
        ));
        lines
            .entry(path)
            .or_default()
            .push(format!("{verb}(route{n})"));
        routes.push((file, access));
    }
    let start = if guarded.is_some() {
        "    crate::py_login::start(&crate::py_login::LOGIN);\n"
    } else {
        ""
    };
    // Starlette names no methods in a 405. Axum adds them last, so the header
    // is taken off around the whole router.
    let mut router = format!(
        "\npub fn router() -> Router {{\n{start}    Router::new()\n        .fallback_service(routed())\n        .layer(axum::middleware::map_response(without_allow))\n}}\n\nfn routed() -> Router {{\n    Router::new()\n"
    );
    for (path, methods) in &lines {
        let mut all = methods.join(".");
        // Axum answers HEAD with the GET handler; FastAPI refuses it.
        let has = |verb: &str| methods.iter().any(|m| m.starts_with(verb));
        if has("get(") && !has("head(") {
            all.push_str(".head(not_allowed)");
        }
        all = format!("axum::routing::{all}");
        router.push_str(&format!("        .route({path:?}, {all})\n"));
    }
    router.push_str("        .method_not_allowed_fallback(not_allowed)\n");
    if project.handlers.unmatched.is_some() {
        router.push_str("        .fallback(not_found)\n");
    }
    router.push_str("}\n");
    router.push_str(&unmatched(project.handlers.unmatched.as_ref()));
    router.push_str("\nasync fn without_allow(mut answer: Response) -> Response {\n    answer.headers_mut().remove(axum::http::header::ALLOW);\n    answer\n}\n");
    let (key, listed) = project
        .handlers
        .http
        .clone()
        .unwrap_or(("detail".into(), false));
    let detail = if listed { "[detail]" } else { "detail" };
    let (invalid_key, status) = project
        .handlers
        .invalid
        .clone()
        .unwrap_or(("detail".into(), 422));
    let head = format!(
        "//! The routes of the project. One that answers 501 runs nothing of it.\n\nuse axum::Router;\nuse axum::extract::{{Query, RawPathParams}};\nuse axum::http::HeaderMap;\nuse axum::response::Response;\nuse serde_json::{{Value, json}};\n\nuse crate::conv_py::{{Errors, FromJson, Request, reply}};\n\n/// An `HTTPException` as the project answers it.\npub fn http_error(status: u16, detail: String) -> Response {{\n    reply(status, &json!({{ {key:?}: {detail} }}))\n}}\n\n/// A wrong input. UNVERIFIED against the running Python app.\nfn invalid(errors: Vec<Value>) -> Response {{\n    reply({status}, &json!({{ {invalid_key:?}: errors }}))\n}}\n"
    );
    Made {
        file: format!("{head}{code}{router}"),
        routes,
        login: guarded,
    }
}

/// The call of the converted handler and its answer.
fn answer<'a>(
    project: &Project<'_, 'a>,
    rules: &mut Rules<'_, '_, 'a>,
    reader: &mut Models<'_, 'a>,
    f: usize,
    inputs: &[Input<'a>],
    named: &BTreeMap<&'a str, Node<'a>>,
    found: &Found<'a>,
) -> Result<String, String> {
    let index = project.index;
    let made = rules.function(f)?;
    let mut given = Vec::new();
    for (name, ty) in &made.params {
        let input = inputs
            .iter()
            .find(|i| i.name == name && i.ty == *ty)
            .ok_or_else(|| format!("the parameter {name} is not an input of the route"))?;
        given.push(format!("input.{}", ident(input.name)));
    }
    if let Some(model) = named.get("response_model") {
        let declared = reader.ty(found.scope, *model, &[])?;
        if declared != made.returns {
            return Err("it returns another type than its response_model".into());
        }
    }
    let status = match named.get("status_code") {
        Some(node) => {
            status_code(index.source(found.scope, *node)).ok_or("its status code is not known")?
        }
        None => 200,
    };
    let path = rules.paths.get(&f).ok_or("it has no Rust name")?;
    let mut open = String::new();
    if made.session {
        let variable = project.database.address.as_ref().map_err(Clone::clone)?;
        open = format!(
            "let mut session = match crate::py_db::session({variable:?}).await {{\n        Ok(session) => session,\n        Err(answer) => return answer,\n    }};\n    "
        );
        given.insert(0, "&mut session".into());
    }
    let wait = if made.asynchronous { ".await" } else { "" };
    Ok(format!(
        "{open}match {path}({}){wait} {{\n        Ok(value) => reply({status}, &value),\n        Err(stop) => stop.0,\n    }}",
        given.join(", ")
    ))
}

/// The answers of Starlette itself, through the project's handler where it
/// takes them.
fn unmatched(handler: Option<&(String, bool)>) -> String {
    let Some((key, listed)) = handler else {
        return "\nasync fn not_allowed() -> axum::http::StatusCode {\n    axum::http::StatusCode::METHOD_NOT_ALLOWED\n}\n".into();
    };
    [
        ("not_found", 404, "Not Found"),
        ("not_allowed", 405, "Method Not Allowed"),
    ]
    .map(|(name, status, detail)| {
        let detail = if *listed {
            format!("[{detail:?}]")
        } else {
            format!("{detail:?}")
        };
        format!(
            "\nasync fn {name}() -> Response {{\n    reply({status}, &json!({{ {key:?}: {detail} }}))\n}}\n"
        )
    })
    .concat()
}
