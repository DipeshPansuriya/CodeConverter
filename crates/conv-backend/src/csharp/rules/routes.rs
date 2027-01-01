//! `conv_routes.rs` (rule book 2.13): written with `Program.cs`, the one file
//! that shows whether a global policy or middleware guards the routes. A
//! route that is not certainly open answers 501.

use crate::rustgen::reach::CALLER_MARK;
use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{
    AroundState, Diagnostic, Location, OutputFile, Param, Part, Plan, RouteAccess, Severity,
    Symbol, SymbolKind,
};

use conv_core::report::NOT_CONVERTED;

use super::body::{self, children, text};
use super::guard;
use super::inputs;
use super::items::{File, VALIDATION};
use super::path;
use super::translate::Tx;
use super::types::{Kind, Ty, attribute_list, attribute_names, has, is_type};
use crate::csharp::accept;
use crate::csharp::actions::{self, Action};
use crate::rustgen::{Route, Verb, allow_lint, ident, router_with};

const RESULT: &str = "crate::conv_runtime::AppResult<axum::response::Response>";
/// Attributes that do not restrict who may call.
const OPEN: &[&str] = &[
    "ApiController",
    "Route",
    "HttpGet",
    "HttpPost",
    "HttpPut",
    "HttpDelete",
    "HttpPatch",
    "HttpHead",
    "HttpOptions",
    "AllowAnonymous",
    "NonAction",
    "Produces",
    "ProducesResponseType",
    "ProducesDefaultResponseType",
    "ApiExplorerSettings",
    "Consumes",
    "FromBody",
    "FromQuery",
    "FromRoute",
    "FromHeader",
    "FromServices",
    "FromForm",
    "JsonConverter",
];
/// The attribute lists of a controller and of its base classes of the project.
fn class_attributes(file: &File<'_, '_>, class: &Symbol) -> Vec<String> {
    let mut at = Some(class);
    let mut out = Vec::new();
    for _ in 0..9 {
        let Some(symbol) = at.take() else {
            break;
        };
        out.extend(symbol.attributes.iter().cloned());
        for base in &symbol.bases {
            at = file.project.find_strict(base, Some(symbol));
        }
    }
    out
}

/// Attributes of a parameter that only say where the value comes from.
const BINDING: &[&str] = &[
    "FromBody",
    "FromQuery",
    "FromRoute",
    "FromHeader",
    "FromServices",
    "FromForm",
];
const VERBS: &[(&str, Verb)] = &[
    ("HttpGet", Verb::Get),
    ("HttpPost", Verb::Post),
    ("HttpPut", Verb::Put),
    ("HttpDelete", Verb::Delete),
    ("HttpPatch", Verb::Patch),
    ("HttpHead", Verb::Head),
    ("HttpOptions", Verb::Options),
];

/// The template of every attribute `name`: `None` for one without, `{?}` for
/// what cannot be read or changes which action wins (`Order`).
pub(in crate::csharp) fn template(attributes: &[String], name: &str) -> Vec<Option<String>> {
    attribute_list(attributes)
        .into_iter()
        .filter(|(found, _)| found == name)
        .map(|(_, arguments)| {
            let mut template = None;
            for argument in arguments {
                match (argument.name.as_deref(), argument.value) {
                    (None, Some(text))
                        if !text.contains(|c: char| c == '"' || c == '\\' || c.is_control()) =>
                    {
                        template = Some(text);
                    }
                    // A name for links only.
                    (Some("Name"), _) => {}
                    _ => return Some("{?}".to_owned()),
                }
            }
            template
        })
        .collect()
}

/// A C# template as Axum paths, with the path keys of every parameter and
/// whether its constraint makes a bad value a 404.
pub(in crate::csharp) type Paths = (Vec<String>, BTreeMap<String, (BTreeSet<String>, bool)>);

fn axum_paths(written: &str) -> Option<Paths> {
    let mut paths = vec![String::new()];
    let mut params: BTreeMap<String, (BTreeSet<String>, bool)> = BTreeMap::new();
    let parts: Vec<&str> = written.split('/').filter(|p| !p.is_empty()).collect();
    for (at, part) in parts.iter().enumerate() {
        let mut optional = false;
        let last = at + 1 == parts.len();
        let text = if let Some(inner) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            if inner.contains(['{', '}']) {
                return None;
            }
            let rest = inner.starts_with('*');
            let inner = inner.trim_start_matches('*');
            let (inner, has_default) = match inner.split_once('=') {
                Some((name, _)) => (name, true),
                None => (
                    inner.strip_suffix('?').unwrap_or(inner),
                    inner.ends_with('?'),
                ),
            };
            let (name, constraint) = match inner.split_once(':') {
                Some((name, constraint)) => (name, Some(constraint)),
                None => (inner, None),
            };
            if name.is_empty()
                || constraint.is_some_and(|c| !matches!(c, "int" | "guid" | "long" | "bool"))
                || ((rest || has_default) && !last)
            {
                return None;
            }
            optional = has_default || rest;
            let key = format!("p{at}");
            let entry = params.entry(name.to_lowercase()).or_default();
            entry.0.insert(key.clone());
            entry.1 = constraint.is_some();
            format!("{{{}{key}}}", if rest { "*" } else { "" })
        } else {
            if part.contains(['{', '}', '?']) || part.starts_with([':', '*']) {
                return None;
            }
            (*part).to_owned()
        };
        let without = optional.then(|| paths.clone());
        for path in &mut paths {
            path.push('/');
            path.push_str(&text);
        }
        paths.extend(without.into_iter().flatten());
    }
    for path in &mut paths {
        if path.is_empty() {
            path.push('/');
        }
    }
    Some((paths, params))
}

/// Why the class as a whole cannot be served.
fn class_closed(file: &File<'_, '_>, class: &Symbol, open: &[&str]) -> Option<&'static str> {
    let project = &file.project;
    let mut at = Some(class);
    let mut depth = 0;
    while let Some(symbol) = at.take() {
        if attribute_names(&symbol.attributes)
            .iter()
            .any(|a| !open.contains(&a.as_str()))
        {
            return Some("BE-X010");
        }
        for base in &symbol.bases {
            match file.project.find_strict(base, Some(symbol)) {
                Some(found) if found.kind == SymbolKind::Interface => return Some("BE-X007"),
                Some(found) if depth < 8 => at = Some(found),
                Some(_) => return Some("BE-X010"),
                None if matches!(base.as_str(), "ControllerBase" | "Controller") => {}
                // A base of a library may require a login.
                None => return Some("BE-X010"),
            }
        }
        depth += 1;
    }
    if hidden_guard(file, class) {
        return Some("BE-X010");
    }
    let constructors = file
        .project
        .members(&class.id)
        .iter()
        .filter(|m| m.kind == SymbolKind::Constructor)
        .count();
    let takes_sender = class
        .params
        .iter()
        .any(|p| project.given(&p.type_name, class) == Some(Ty::Sender));
    if takes_sender && super::dispatch::blocked(file).is_some() {
        // A behaviour may refuse the request, and it is not converted.
        Some("BE-X010")
    } else if constructors <= 1
        && !project
            .symbol(&class.id)
            .is_some_and(|c| super::wiring::buildable(project, c, 0))
    {
        Some("BE-X003")
    } else if has(class, "partial") || !class.type_params.is_empty() || constructors > 1 {
        Some("BE-X007")
    } else {
        None
    }
}

/// What can guard a controller from inside: an override of the framework's
/// filter methods, an attribute on a member that is no action, and code that a
/// build may leave out.
fn hidden_guard(file: &File<'_, '_>, class: &Symbol) -> bool {
    has(class, "#if")
        || file.project.members(&class.id).iter().any(|member| {
            has(member, "override")
                || has(member, "#if")
                || (member.kind != SymbolKind::Method
                    && attribute_names(&member.attributes)
                        .iter()
                        .any(|a| !OPEN.contains(&a.as_str())))
        })
}

/// A parameter bound from the route, the query or a header.
fn scalar(ty: &Ty) -> bool {
    match ty {
        Ty::Option(inner) | Ty::Vec(inner) => scalar(inner),
        Ty::Str | Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Decimal | Ty::Guid | Ty::Enum(_) => {
            true
        }
        _ => false,
    }
}

fn default_name(file: &File<'_, '_>, method: &Symbol, param: &str) -> Option<String> {
    let method = &file.project.layout.placed(&method.id)?.name;
    Some(format!(
        "conv_default_{}_{}",
        method.trim_start_matches("r#"),
        ident(param).trim_start_matches("r#")
    ))
}

/// What a parameter of an action is when the request does not have it.
enum Fallback {
    /// A literal, or the type's own default: the router writes it.
    Value(String),
    /// Required: 400.
    Missing,
    /// An enum member or a constant: only the source of the controller can
    /// say it, so a helper there does.
    Helper,
}

fn fallback(param: &Param, ty: &Ty) -> Fallback {
    match &param.default {
        Some(written) => body::literal(written, ty).map_or(Fallback::Helper, Fallback::Value),
        None => match ty {
            Ty::Option(_) => Fallback::Value("None".into()),
            Ty::Str => Fallback::Missing,
            other => body::plain_default(other).map_or(Fallback::Missing, Fallback::Value),
        },
    }
}

/// The helpers for the defaults the router cannot write itself.
pub(super) fn defaults(file: &mut File<'_, '_>, class: &Symbol, method: &Symbol) -> String {
    let mut out = String::new();
    if !has(method, "public") || has(method, "static") || has(class, "partial") {
        return out;
    }
    for param in &method.params {
        let Some(ty) = file.project.ty(&param.type_name, Some(class)) else {
            continue;
        };
        let Some(name) = default_name(file, method, &param.name) else {
            continue;
        };
        // A list is bound key by key and has no fallback.
        let list = matches!(ty, Ty::Vec(_));
        if list || !scalar(&ty) || !matches!(fallback(param, &ty), Fallback::Helper) {
            continue;
        }
        let translated = file
            .node(method)
            .and_then(|n| n.child_by_field_name("parameters"))
            .map(children)
            .unwrap_or_default()
            .into_iter()
            .find(|n| {
                n.child_by_field_name("name")
                    .is_some_and(|c| text(file, c) == param.name)
            })
            .and_then(|n| children(n).into_iter().next_back())
            .and_then(|node| {
                let mut tx = Tx::new(file, class, node, Ty::Unit);
                tx.expr(node, Some(&ty))
                    .and_then(|(code, found)| tx.coerce(code, &found, &ty))
            });
        let value = match translated {
            Some(code) => format!("Ok({code})"),
            None => {
                let message = format!(
                    "{}.{}: the default of `{}` is not converted",
                    class.name, method.name, param.name
                );
                file.note("BE-X007", message, method);
                "Err(AppError::not_converted(\"BE-X007\"))".into()
            }
        };
        if let Some(allow) = allow_lint(&name) {
            out.push_str(&format!("    {allow}"));
        }
        out.push_str(&format!(
            "    pub fn {name}() -> AppResult<{}> {{\n        {value}\n    }}\n",
            file.project.rust(&ty, &file.uses)
        ));
    }
    out
}

fn missing_value() -> &'static str {
    "return Err(crate::conv_runtime::AppError::new(axum::http::StatusCode::BAD_REQUEST, \"Binding\", \"missing\"))"
}

fn parsed(file: &File<'_, '_>, ty: &Ty, status: &str) -> String {
    match ty {
        Ty::Str => "v.to_string()".into(),
        Ty::Bool => format!(
            "crate::conv_runtime::parse::<bool>(&v.to_ascii_lowercase(), axum::http::StatusCode::{status})?"
        ),
        other => format!(
            "crate::conv_runtime::parse::<{}>(v, axum::http::StatusCode::{status})?",
            file.project.rust(other, &BTreeSet::new())
        ),
    }
}

/// Whether the parameter is read from the body.
fn is_body(from: &[String], routed: bool, ty: &Ty) -> bool {
    from.iter().any(|a| a == "FromBody") || (from.is_empty() && !routed && !scalar(ty))
}

/// The content type of `[Produces]` on the action or its class; a writing that
/// is not written closes the route.
fn produced(method: &Symbol, class: &Symbol) -> Result<Option<&'static str>, &'static str> {
    let on = |symbol: &Symbol| {
        let written = symbol.attributes.iter().filter(|list| {
            attribute_names(std::slice::from_ref(list))
                .iter()
                .any(|a| a == "Produces")
        });
        // A list that does not read stays as written, and is not one known.
        let read = written.map(|list| {
            crate::csharp::syntax::canonical_attributes(list).unwrap_or_else(|| list.clone())
        });
        read.filter(|a| !a.starts_with("[Produces(typeof("))
            .collect::<Vec<_>>()
    };
    let mut found = on(method);
    if found.is_empty() {
        found = on(class);
    }
    match found.as_slice() {
        [] => Ok(None),
        [one] if one == "[Produces(\"application/json\")]" => Ok(Some("application/json")),
        [one] if one == "[Produces(\"text/plain\")]" => Ok(Some("text/plain")),
        _ => Err("BE-X009"),
    }
}

/// `[ApiController]`, on the class or a base of the project.
fn api_controller(file: &File<'_, '_>, class: &Symbol) -> bool {
    let mut at = Some(class);
    for _ in 0..8 {
        let Some(symbol) = at.take() else { break };
        if attribute_names(&symbol.attributes)
            .iter()
            .any(|a| a == "ApiController")
        {
            return true;
        }
        at = symbol
            .bases
            .iter()
            .find_map(|base| file.project.find_strict(base, Some(symbol)));
    }
    false
}

/// Names of route values the framework fills, which a parameter of the same
/// name would be bound from.
const ROUTED: &[&str] = &["action", "controller", "page", "area", "handler"];

/// The body parameter of an action, and the table its value is checked with or
/// why ASP.NET's check of it cannot be made.
fn checked_body(
    file: &File<'_, '_>,
    application: &path::Application,
    class: &Symbol,
    method: &Symbol,
    paths: &[Paths],
) -> Option<(String, Result<String, String>)> {
    let project = &file.project;
    for param in &method.params {
        if param.type_name == "CancellationToken" {
            continue;
        }
        let from = attribute_names(&param.attributes);
        let Some(ty) = project.ty(&param.type_name, Some(class)) else {
            continue;
        };
        let name = param.name.trim_start_matches('@');
        let routed = paths
            .iter()
            .any(|(_, found)| found.contains_key(&name.to_lowercase()));
        if !is_body(&from, routed, &ty) {
            continue;
        }
        let renamed = attribute_list(&param.attributes)
            .into_iter()
            .any(|(_, arguments)| !arguments.is_empty());
        let file_of_action = project.path(&method.id).unwrap_or_default();
        let api = api_controller(file, class);
        let filtered = application.startup.model_state;
        let answer = if !api && !filtered {
            Err("without `[ApiController]` ASP.NET runs the action with a refused or unread body")
        } else if !api && !from.iter().any(|a| a == "FromBody") {
            Err("without `[FromBody]` it is read from the form and the query")
        } else if !api && ROUTED.contains(&name.to_lowercase().as_str()) {
            Err("a route value of the framework has this name")
        } else if routed || renamed {
            Err("the parameter is bound under another name")
        } else if param.type_name.ends_with('?') || param.default.is_some() {
            Err("an empty body is accepted here, which is not converted")
        } else if !application.inputs.annotated.contains(file_of_action) {
            Err("nullable reference types are not shown to be on for the action")
        } else {
            Ok(())
        };
        let answer = answer.map_err(str::to_owned).and_then(|()| match &ty {
            Ty::Class(id) => inputs::table(file, &application.inputs, id, !api),
            _ => Err("a body that is not an object is not checked".into()),
        });
        return Some((name.to_owned(), answer));
    }
    None
}

/// The handler that binds the request and calls the method; `Err` is why it
/// must answer 501.
fn handler(
    file: &File<'_, '_>,
    class: &Symbol,
    method: &Symbol,
    name: &str,
    paths: &[Paths],
    get_only: bool,
    // The table a body is checked with; and, where the filter answers with the
    // model state, whether nullable reference types are on.
    (table, filtered, inputs): (Option<&str>, Option<bool>, &inputs::Inputs),
) -> Result<String, &'static str> {
    let project = &file.project;
    let reads = &|class: &Symbol| inputs::reads_itself(file, inputs, class);
    if ["virtual", "override", "abstract"]
        .iter()
        .any(|m| has(method, m))
    {
        return Err("BE-X006");
    }
    if has(method, "#else") || has(method, "extension") {
        return Err("BE-X015");
    }
    if !method.type_params.is_empty() || has(method, "static") {
        return Err("BE-X007");
    }
    let (is_async, ret) = project.returns(method, Some(class)).ok_or("BE-X008")?;
    let count = paths.iter().map(|p| p.0.len()).sum::<usize>();
    let with_params = paths
        .iter()
        .flat_map(|p| &p.0)
        .filter(|p| p.contains('{'))
        .count();
    let mut lines = String::new();
    let mut names = Vec::new();
    let (mut uses_path, mut uses_query, mut uses_headers, mut body_type) =
        (false, false, false, None);
    let mut uses_state = false;
    // What is read from the route or the query, to refuse all at once.
    let mut bound = Vec::new();
    // The names a form could give a value for.
    let mut formed = Vec::new();
    let strict = api_controller(file, class);
    for (i, param) in method.params.iter().enumerate() {
        if param.type_name == "CancellationToken" {
            continue;
        }
        let from = attribute_names(&param.attributes);
        // Any other attribute checks the value or takes it from elsewhere.
        if let Some(other) = from.iter().find(|a| !BINDING.contains(&a.as_str())) {
            return Err(if VALIDATION.contains(&other.as_str()) {
                "BE-X011"
            } else {
                "BE-X007"
            });
        }
        if from.iter().any(|a| a == "FromServices") {
            return Err("BE-X003");
        }
        if from.iter().any(|a| a == "FromForm") {
            return Err("BE-X007");
        }
        let ty = project.ty(&param.type_name, Some(class)).ok_or("BE-X008")?;
        if let Some(code) = project.checked_input(&ty, reads) {
            return Err(code);
        }
        let local = format!("a{i}");
        names.push(local.clone());
        let renamed = attribute_list(&param.attributes)
            .into_iter()
            .filter(|(name, _)| BINDING.contains(&name.as_str()))
            .flat_map(|(_, arguments)| arguments)
            .find(|a| a.name.as_deref() == Some("Name"));
        let has_name = renamed.is_some();
        let given = match renamed {
            Some(argument) => argument.value.ok_or("BE-X007")?,
            None => param.name.trim_start_matches('@').to_owned(),
        };
        formed.push(format!("{given:?}"));
        let mut keys = BTreeSet::new();
        let mut constrained = false;
        for (_, params) in paths {
            if let Some((found, strict)) = params.get(&given.to_lowercase()) {
                keys.extend(found.iter().cloned());
                constrained |= strict;
            }
        }
        if is_body(&from, !keys.is_empty(), &ty) {
            if body_type.is_some() || !project.deserialisable(&ty, reads) {
                return Err("BE-X007");
            }
            let parameter = param.name.trim_start_matches('@').to_owned();
            body_type = Some((local, project.rust(&ty, &BTreeSet::new()), parameter));
            continue;
        }
        if !scalar(&ty) {
            return Err("BE-X008");
        }
        let header = from.iter().any(|a| a == "FromHeader");
        let from_path = !header && !from.iter().any(|a| a == "FromQuery") && !keys.is_empty();
        if let Some(annotated) = filtered {
            // Only what is bound and answered here as ASP.NET does it.
            let everywhere = paths
                .iter()
                .flat_map(|p| &p.0)
                .all(|path| keys.iter().any(|k| path.contains(&format!("{{{k}}}"))));
            if header
                || has_name
                || param.default.is_some()
                || ROUTED.contains(&given.to_lowercase().as_str())
                || (from.iter().any(|a| a == "FromRoute") && keys.is_empty())
                || (from_path && !everywhere)
                || (ty == Ty::Str && !annotated)
            {
                return Err("BE-X007");
            }
        }
        let status = if from_path && constrained {
            "NOT_FOUND"
        } else {
            "BAD_REQUEST"
        };
        let (inner, optional) = match &ty {
            Ty::Option(inner) => (inner.as_ref(), true),
            other => (other, false),
        };
        if filtered.is_some() {
            if !matches!(inner, Ty::Str | Ty::Bool | Ty::Int(_)) {
                return Err("BE-X007");
            }
            uses_state = true;
            let values = if from_path {
                uses_path = true;
                let mut gets = keys.iter().map(|k| format!("path.get({k:?})"));
                let first = gets.next().unwrap_or_default();
                let all = gets.fold(first, |all, next| format!("{all}.or_else(|| {next})"));
                format!("{all}.map(String::as_str)")
            } else {
                uses_query = true;
                format!("&crate::conv_runtime::query_all(&q, {given:?})")
            };
            // A constraint is judged by the router, with 404.
            if from_path && constrained {
                let value = parsed(file, inner, status);
                let value = if optional {
                    format!("Some({value})")
                } else {
                    value
                };
                lines.push_str(&format!(
                    "    let {local} = match {values} {{\n        Some(v) => {value},\n        None => return Ok(crate::conv_runtime::problem(axum::http::StatusCode::NOT_FOUND)),\n    }};\n    state.seen({given:?});\n"
                ));
                continue;
            }
            let values = if from_path {
                format!("{values}.as_slice()")
            } else {
                values
            };
            lines.push_str(&match inner {
                Ty::Str if optional => {
                    format!("    let {local} = state.string({given:?}, {values});\n")
                }
                Ty::Str => format!("    let {local} = state.required_string({given:?}, {values});\n"),
                other => {
                    let of = file.project.rust(other, &BTreeSet::new());
                    let or = if optional { "" } else { ".unwrap_or_default()" };
                    format!(
                        "    let {local} = state.value::<{of}>({given:?}, {values}, {optional}){or};\n"
                    )
                }
            });
            continue;
        }
        // ASP.NET reads an empty or blank value as null.
        let blank = "v.trim().is_empty()";
        if let Ty::Vec(item) = inner {
            if header
                || from_path
                || optional
                || matches!(item.as_ref(), Ty::Option(_) | Ty::Vec(_))
            {
                return Err("BE-X007");
            }
            uses_query = true;
            let refuse = if **item == Ty::Str {
                format!(
                    "            if {blank} {{\n                {};\n            }}\n",
                    missing_value()
                )
            } else {
                String::new()
            };
            lines.push_str(&format!(
                "    let mut {local} = Vec::new();\n    for (k, v) in &q {{\n        if k.eq_ignore_ascii_case({given:?}) {{\n{refuse}            {local}.push({});\n        }}\n    }}\n",
                parsed(file, item, status)
            ));
            continue;
        }
        let fallback = match fallback(param, &ty) {
            Fallback::Value(value) => value,
            Fallback::Missing => missing_value().to_owned(),
            Fallback::Helper => {
                let helper = default_name(file, method, &param.name).ok_or("BE-X007")?;
                let class_path = project.layout.type_path(&class.id).ok_or("BE-X007")?;
                format!("{class_path}::{helper}()?")
            }
        };
        if strict && !header {
            let values = if from_path {
                let gets = keys.iter().map(|k| format!("path.get({k:?})"));
                let all = gets
                    .reduce(|all, next| format!("{all}.or_else(|| {next})"))
                    .unwrap_or_default();
                format!("{all}.map(String::as_str).into_iter().collect()")
            } else {
                format!("crate::conv_runtime::query_all(&q, {given:?})")
            };
            if *inner != Ty::Str {
                let read = parsed(file, inner, "BAD_REQUEST").replace('?', ".is_ok()");
                bound.push(format!(
                    "crate::conv_runtime::Bound {{ name: {given:?}, values: {values}, nullable: {optional}, read: |v| {read} }}"
                ));
            }
        }
        let value = parsed(file, inner, status);
        let value = if optional {
            format!("Some({value})")
        } else {
            value
        };
        let source = if header {
            uses_headers = true;
            format!("headers.get({given:?}).and_then(|h| h.to_str().ok())")
        } else if from_path {
            uses_path = true;
            let mut gets = keys.iter().map(|k| format!("path.get({k:?})"));
            let first = gets.next().unwrap_or_default();
            let all = gets.fold(first, |all, next| format!("{all}.or_else(|| {next})"));
            format!("{all}.map(String::as_str)")
        } else {
            uses_query = true;
            format!("crate::conv_runtime::query(&q, {given:?})")
        };
        // A null is refused for a `string`, and is `None` for a `T?`.
        // A route value too: `%20` reaches the action of neither.
        let empty = if optional {
            format!("        Some(v) if {blank} => None,\n")
        } else if *inner == Ty::Str {
            format!("        Some(v) if {blank} => {},\n", missing_value())
        } else {
            String::new()
        };
        lines.push_str(&format!(
            "    let {local} = match {source} {{\n{empty}        Some(v) => {value},\n        None => {fallback},\n    }};\n"
        ));
    }
    if !bound.is_empty() && body_type.is_none() {
        // Before the first value is read, so that each is named.
        let at = lines.find("    let ").unwrap_or(0);
        lines.insert_str(
            at,
            &format!(
                "    if let Some(answer) = crate::conv_runtime::unread(&[{}]) {{\n        return Ok(answer);\n    }}\n",
                bound.join(", ")
            ),
        );
    }
    let mut extractors = Vec::new();
    // ASP.NET also reads values from a form, which is not done here. A write
    // is refused only where the form could give one; else it is not read, as
    // there. A read keeps the plain check.
    let mut form = String::new();
    let mut reads_form = false;
    let guarded = match get_only {
        true => !method.params.is_empty(),
        false => !formed.is_empty(),
    };
    if filtered.is_some() && body_type.is_none() && guarded {
        uses_headers = true;
        reads_form = !get_only;
        let could = match get_only {
            true => "is_form(&headers)".to_owned(),
            false => format!("form_binds(&headers, &conv_form, &[{}])", formed.join(", ")),
        };
        form = format!(
            "    if crate::conv_runtime::{could} {{\n        return Err(crate::conv_runtime::AppError::not_converted(\"BE-X007\"));\n    }}\n"
        );
    }
    if get_only {
        extractors.push("method: axum::http::Method".into());
        lines.insert_str(
            0,
            "    if method == axum::http::Method::HEAD {\n        return Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::METHOD_NOT_ALLOWED));\n    }\n",
        );
    }
    if uses_path {
        let map = "axum::extract::Path<std::collections::HashMap<String, String>>";
        if with_params == count {
            extractors.push(format!("axum::extract::Path(path): {map}"));
        } else {
            extractors.push(format!("path: Option<{map}>"));
            lines.insert_str(0, "    let path = path.map(|p| p.0).unwrap_or_default();\n");
        }
    }
    if uses_query {
        extractors
            .push("axum::extract::Query(q): axum::extract::Query<Vec<(String, String)>>".into());
    }
    if uses_headers {
        extractors.push("headers: axum::http::HeaderMap".into());
    }
    if reads_form {
        extractors.push("conv_form: axum::body::Bytes".into());
    }
    if let Some((local, ty, parameter)) = &body_type
        && filtered.is_some()
    {
        let table = table.ok_or("BE-X007")?;
        extractors.push("body: crate::conv_runtime::BareBody".into());
        uses_state = true;
        lines.push_str(&format!(
            "    const CHECKED: crate::conv_runtime::Types = {table};\n    let {local}: Option<{ty}> = state.body(&body, CHECKED, {parameter:?});\n    let {local} = match {local} {{\n        Some(value) if state.valid() => value,\n        _ => return Ok(state.refused()),\n    }};\n"
        ));
    } else if uses_state {
        lines.push_str("    if !state.valid() {\n        return Ok(state.refused());\n    }\n");
    }
    if uses_state {
        let at = if get_only {
            lines.find("    }\n").map_or(0, |i| i + 6)
        } else {
            0
        };
        lines.insert_str(
            at,
            "    let mut state = crate::conv_runtime::ModelState::new();\n",
        );
    }
    lines.insert_str(0, &form);
    if let Some((local, ty, parameter)) = body_type.filter(|_| filtered.is_none()) {
        let table = table.ok_or("BE-X007")?;
        extractors.push("body: crate::conv_runtime::RawBody".into());
        // ASP.NET refuses a body before the action sees anything of it.
        let at = if get_only {
            lines.find("    }\n").map_or(0, |i| i + 6)
        } else {
            0
        };
        lines.insert_str(
            at,
            &format!(
                "    const CHECKED: crate::conv_runtime::Types = {table};\n    let {local}: {ty} = match body.read(CHECKED, {parameter:?}) {{\n        Ok(value) => value,\n        Err(Ok(errors)) => return Ok(crate::conv_runtime::refused(&errors)),\n        Err(Err(answer)) => return Ok(answer),\n    }};\n"
            ),
        );
    }
    let class_path = project.layout.type_path(&class.id).ok_or("BE-X007")?;
    let placed = &project.layout.placed(&method.id).ok_or("BE-X007")?.name;
    let call = format!(
        "controller.{placed}({}){}?",
        names.join(", "),
        if is_async { ".await" } else { "" }
    );
    let status = "axum::response::IntoResponse::into_response(axum::http::StatusCode::OK)";
    let produces = produced(method, class)?;
    let string = matches!(&ret, Ty::Str) || matches!(&ret, Ty::Option(t) if **t == Ty::Str);
    if produces == Some("text/plain") && !string {
        return Err("BE-X009");
    }
    // A string is written as the formatter the request asks for.
    let mut chosen = |result: String| match produces {
        Some("text/plain") => result,
        Some(_) => {
            format!("crate::conv_runtime::as_json({result}, \"application/json; charset=utf-8\")")
        }
        None => {
            if !uses_headers {
                // First: what reads the body must stay last.
                extractors.insert(0, "headers: axum::http::HeaderMap".into());
                uses_headers = true;
            }
            format!("crate::conv_runtime::by_accept(&headers, {result})")
        }
    };
    let answer = match &ret {
        Ty::Response(_) => format!("    Ok({})\n", chosen(call)),
        Ty::Unit => format!("    {call};\n    Ok({status})\n"),
        Ty::Str => format!(
            "    Ok({})\n",
            chosen(format!("crate::conv_runtime::text(Some({call}))"))
        ),
        Ty::Option(t) if **t == Ty::Str => format!(
            "    Ok({})\n",
            chosen(format!("crate::conv_runtime::text({call})"))
        ),
        t if project.serialisable(t) => {
            format!("    let value = {call};\n    crate::conv_runtime::ok(&value)\n")
        }
        _ => return Err("BE-X008"),
    };
    Ok(format!(
        "{}async fn {name}({}) -> {RESULT} {{\n{lines}    let mut controller = {class_path}::conv_new(&crate::conv_runtime::Scope::default())?;\n{answer}}}\n",
        allow(name),
        extractors.join(", ")
    ))
}

fn allow(name: &str) -> &'static str {
    if allow_lint(name).is_some() {
        "#[allow(non_snake_case)]\n"
    } else {
        ""
    }
}

fn closed(name: &str, code: &str) -> String {
    format!(
        "{}async fn {name}() -> {RESULT} {{\n    Err(crate::conv_runtime::AppError::not_converted({code:?}))\n}}\n",
        allow(name)
    )
}

pub(in crate::csharp) fn join(prefix: &str, action: &str) -> String {
    match action
        .strip_prefix("~/")
        .or_else(|| action.strip_prefix('/'))
    {
        Some(absolute) => absolute.to_owned(),
        None => format!("{prefix}/{action}"),
    }
}

/// The constants that spell the bearer scheme. A class name that more than one
/// type of the project has says nothing about which is meant.
fn bearer_names<'a>(file: &File<'_, '_>, application: &'a path::Application) -> Vec<&'a str> {
    let types = || file.project.files.iter().flat_map(|f| &f.symbols);
    application
        .constants
        .iter()
        .filter(|(name, value)| {
            let class = name.split('.').next().unwrap_or_default();
            *value == "Bearer"
                && types()
                    .filter(|s| is_type(s.kind) && s.name == class)
                    .count()
                    == 1
        })
        .map(|(name, _)| name.as_str())
        .collect()
}

/// Why the route answers 501, or why it answers without a login check.
fn access_why(code: Option<&str>, guarded: bool, anonymous: bool) -> String {
    match code {
        Some(_) if guarded => "the action carries an attribute that may restrict who calls".into(),
        Some("BE-X010") => "its class carries something that may restrict who calls".into(),
        Some(code) => format!("its action or class is not converted ({code})"),
        None if anonymous => {
            "[AllowAnonymous], and no guard was found in anything the build reads".into()
        }
        None => "no attribute restricts the class or the action, and no guard was found in \
                 anything the build reads"
            .into(),
    }
}

/// `whole` closes every route of the project, with its reason.
fn controller_routes(
    file: &mut File<'_, '_>,
    class: &Symbol,
    gate: Option<&str>,
    listed: &[Action<'_>],
    done: &mut BTreeSet<usize>,
    routes: &mut Vec<Route>,
    access: &mut Vec<(String, RouteAccess)>,
) {
    let application = path::read(file.index.settings.get(path::AROUND).map(String::as_str));
    // With login converted `[Authorize]` is checked before the action.
    let mut open = OPEN.to_vec();
    let login = application.setup.jwt.is_some();
    if login {
        open.push("Authorize");
    }
    let inherited = class_attributes(file, class);
    let whole = if gate.is_none() {
        class_closed(file, class, &open)
    } else {
        Some("BE-X010")
    };
    let members = file.project.members(&class.id).to_vec();
    for method in members {
        if method.kind != SymbolKind::Method || !has(method, "public") || has(method, "static") {
            continue;
        }
        let names = attribute_names(&method.attributes);
        let own: Vec<Option<String>> = template(&method.attributes, "Route");
        // ASP.NET then has both kinds of route, with other verbs each.
        let mixed = !own.is_empty()
            && VERBS
                .iter()
                .any(|(a, _)| template(&method.attributes, a).iter().any(Option::is_some));
        let mut all: Vec<(Verb, Paths)> = Vec::new();
        let mut written: Vec<usize> = Vec::new();
        for (at, action) in listed.iter().enumerate() {
            if action.class.id != class.id || action.method.id != method.id {
                continue;
            }
            match servable(&action.template) {
                Some(paths) => {
                    all.push((action.verb, paths));
                    written.push(at);
                }
                None => {
                    let message = format!(
                        "{}: route `{}` cannot be written",
                        method.name, action.template
                    );
                    file.note("BE-X009", message, method);
                }
            }
        }
        let Some(name) = file
            .project
            .layout
            .handler_name(&method.id)
            .map(str::to_owned)
        else {
            continue;
        };
        if all.is_empty() {
            continue;
        }
        done.extend(written);
        let guarded = names.iter().any(|a| !open.contains(&a.as_str()));
        // An override keeps the attributes of the method it replaces.
        let named = login.then(|| bearer_names(file, &application));
        let needs = login.then(|| {
            (!has(method, "override"))
                .then(|| {
                    let named = named.as_deref().unwrap_or_default();
                    super::auth::needs_code(&inherited, &method.attributes, named).ok()
                })
                .flatten()
        });
        let unknown = matches!(needs, Some(None));
        let path = file.project.path(&method.id).unwrap_or_default().to_owned();
        let only_get = all.iter().all(|(v, _)| matches!(v, Verb::Get));
        let writes = all
            .iter()
            .all(|(v, _)| !matches!(v, Verb::Get | Verb::Head | Verb::Any));
        let mut around = path::of_route(
            file,
            &application,
            class,
            method,
            &path,
            &open,
            (only_get, writes),
        );
        let paths: Vec<Paths> = all.iter().map(|(_, p)| p.clone()).collect();
        let checked = checked_body(file, &application, class, method, &paths);
        let mut table = None;
        match checked {
            Some((parameter, Ok(found))) => {
                around.push(path::step(
                    "request body",
                    &parameter,
                    AroundState::Converted,
                    "a missing or null value is refused as ASP.NET refuses it, with its answer",
                ));
                table = Some(found);
            }
            Some((parameter, Err(why))) => {
                around.push(path::step(
                    "request body",
                    &parameter,
                    AroundState::NotConverted,
                    &why,
                ));
            }
            None => {}
        }
        let stopped = path::blocking(&around)
            .map(|s| format!("on its way: {} `{}`: {}", s.kind, s.name, s.why));
        let why = whole
            .or((guarded || unknown).then_some("BE-X010"))
            .or(mixed.then_some("BE-X009"))
            .or(stopped.is_some().then_some("BE-X010"));
        // Axum answers HEAD with a GET handler; ASP.NET says 405.
        let get_only = all
            .iter()
            .all(|(v, _)| !matches!(v, Verb::Any | Verb::Head))
            && all.iter().any(|(v, _)| matches!(v, Verb::Get));
        let marked = writes && path::reads_caller(file, &application, class, method);
        let written = match why {
            Some(code) => Err(code),
            None => handler(
                file,
                class,
                method,
                &name,
                &paths,
                get_only,
                (
                    table.as_deref(),
                    (application.startup.model_state && !api_controller(file, class))
                        .then(|| application.inputs.annotated.contains(&path)),
                    &application.inputs,
                ),
            ),
        };
        let written = written.and_then(|text| match accept::generated(&text) {
            // Checked against the converted code, once all of it is written.
            Ok(()) if marked => Ok(text.replacen(" {\n", &format!(" {{\n    {CALLER_MARK}\n"), 1)),
            Ok(()) => Ok(text),
            Err(_) => Err("BE-X016"),
        });
        let anonymous = names.iter().any(|a| a == "AllowAnonymous")
            || attribute_names(&class.attributes)
                .iter()
                .any(|a| a == "AllowAnonymous");
        let code = written.as_ref().err().copied();
        let reason = match gate {
            Some(why) => format!("every route is closed: {why}"),
            None => match stopped {
                Some(stopped) if !guarded => stopped,
                _ => match &needs {
                    Some(Some(needs)) if code.is_none() && needs != "&[]" => {
                        "the token is checked before the action, as `[Authorize]` asks".into()
                    }
                    _ => access_why(code, guarded, anonymous),
                },
            },
        };
        for (verb, (paths, _)) in &all {
            for written in paths {
                access.push((
                    name.clone(),
                    RouteAccess {
                        verb: format!("{verb:?}").to_uppercase(),
                        path: format!("/{}", written.trim_start_matches('/')),
                        file: path.clone(),
                        line: method.span.start_line,
                        open: code.is_none(),
                        why: reason.clone(),
                        reach: None,
                        around: around.clone(),
                    },
                ));
            }
        }
        // The check travels with the handler: none is reached without it.
        let target = match (&written, &needs) {
            (Ok(_), Some(Some(needs))) => format!(
                "axum::handler::Handler::layer({name}, axum::middleware::from_fn(|r: axum::extract::Request, n: axum::middleware::Next| conv_guard({needs}, {get_only}, r, n)))"
            ),
            _ => name.clone(),
        };
        // Left alone, a request runs to its end although its caller is gone.
        let at = file.project.path(&class.id).unwrap_or_default();
        let line = method.span.start_line;
        let key = format!("{at}|{}|{}|{line}", class.name, method.name);
        let target = match written.is_ok() && application.ends.contains(&key) {
            true => format!(
                "axum::handler::Handler::layer({target}, axum::middleware::from_fn(crate::conv_runtime::ends_with_caller))"
            ),
            false => target,
        };
        let text = written.unwrap_or_else(|code| {
            let message = format!("{}.{}: the route answers 501", class.name, method.name);
            file.note(code, message, method);
            closed(&name, code)
        });
        for (verb, (paths, _)) in all {
            for path in paths {
                routes.push(Route {
                    path,
                    verb,
                    handler: target.clone(),
                    part: Part::fixed(text.clone()),
                });
            }
        }
    }
}

/// A template as the router writes it; `None` if it cannot.
pub(in crate::csharp) fn servable(template: &str) -> Option<Paths> {
    (!template.contains('['))
        .then(|| axum_paths(template))
        .flatten()
}

/// The addresses an action is listed at: as written, and one segment less for
/// each optional parameter at the end.
pub(in crate::csharp) fn addresses(template: &str) -> Vec<String> {
    let parts: Vec<&str> = template.split('/').filter(|p| !p.is_empty()).collect();
    let count = servable(template)
        .map_or(1, |p| p.0.len())
        .min(parts.len() + 1);
    (0..count)
        .map(|less| format!("/{}", parts[..parts.len() - less].join("/")))
        .collect()
}

/// An action whose route the new app does not have.
fn absent(file: &File<'_, '_>, action: &Action<'_>) -> Vec<RouteAccess> {
    let why = match (file.project.kind(action.class), servable(&action.template)) {
        (Kind::Unsupported(code), _) => format!("its controller is not converted ({code})"),
        (_, None) => "its address cannot be written in the new app (BE-X009)".into(),
        _ => "no handler is written for it (BE-X013)".into(),
    };
    addresses(&action.template)
        .into_iter()
        .map(|path| RouteAccess {
            verb: format!("{:?}", action.verb).to_uppercase(),
            path,
            file: action.file.to_owned(),
            line: action.method.span.start_line,
            open: false,
            why: format!("{NOT_CONVERTED}: {why}; the new app has no route for it"),
            reach: None,
            around: Vec::new(),
        })
        .collect()
}

/// Says that a class which reads as a controller has no route.
fn not_served(hidden: &actions::Hidden<'_>) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        Severity::Warning,
        format!(
            "{}: class `{}` is not served by the original app, since {}; it gets no route",
            hidden.file, hidden.class.name, hidden.why
        ),
    );
    diagnostic.location = Some(Location {
        path: hidden.file.to_owned(),
        line: hidden.class.span.start_line,
        column: 1,
    });
    diagnostic
}

/// The router of the whole project.
pub(super) fn file(file: &mut File<'_, '_>, plan: &Plan) -> (OutputFile, Vec<RouteAccess>) {
    let closed = guard::closed_by(file, OPEN);
    let controllers: Vec<&Symbol> = file
        .project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| is_type(s.kind) && file.project.kind(s) == Kind::Controller)
        .collect();
    let mut routes = Vec::new();
    let mut access = Vec::new();
    // Every route of the source; those that are not written are told below.
    let indexes = file.project.files;
    let listed = actions::list(indexes.iter());
    let mut done = BTreeSet::new();
    for class in controllers {
        controller_routes(
            file,
            class,
            closed.as_deref(),
            &listed,
            &mut done,
            &mut routes,
            &mut access,
        );
    }
    let mut access = shared(access);
    let taken = routes.iter().map(|r| (r.verb, shape(&r.path))).collect();
    let mut handled = super::handlers::written(file, plan, closed.as_deref(), &taken);
    super::fast::written(file, plan, closed.as_deref(), &taken, &mut handled);
    routes.extend(handled.routes);
    for (_, action) in listed
        .iter()
        .enumerate()
        .filter(|(at, _)| !done.contains(at))
    {
        access.extend(absent(file, action));
    }
    let hidden: Vec<Diagnostic> = actions::hidden(indexes.iter())
        .iter()
        .map(not_served)
        .collect();
    file.diagnostics.extend(hidden);
    if let Some(why) = closed.filter(|_| !routes.is_empty()) {
        let message = format!("every route is closed: {why}");
        file.diagnostics.push(Diagnostic::coded("BE-X010", message));
    }
    for (code, message) in [
        ("BE-W002", "JSON input is stricter than in C#"),
        ("BE-W003", "error bodies have a title and a status only"),
    ] {
        file.diagnostics.push(Diagnostic::coded(code, message));
    }
    let (mut outcome, mapped) = router_with(plan, &[], routes, &handled.told);
    let application = path::read(file.index.settings.get(path::AROUND).map(String::as_str));
    if let Some(handler) = &application.errors {
        super::errors::wrap(&mut outcome.value, handler);
    }
    file.diagnostics.extend(outcome.diagnostics);
    // A mapping on the route of an action: the router answers 501 for both.
    let taken: BTreeSet<(&str, String)> = mapped
        .iter()
        .map(|m| (m.verb.as_str(), shape(&m.path)))
        .collect();
    for route in access.iter_mut().filter(|r| r.open) {
        let other = |verb: &str| verb == route.verb || verb == "ANY";
        let path = shape(&route.path);
        if taken.iter().any(|(v, p)| other(v) && *p == path) {
            route.open = false;
            route.why = "a mapping shares this route (BE-X009)".into();
        }
    }
    access.extend(mapped);
    access.extend(handled.access);
    // Without the start check and the guard of login nothing may answer.
    if !super::setup::start::wrap(&mut outcome.value, &application.setup) {
        for route in &mut access {
            route.open = false;
            route.why = "the start check could not be written (BE-X010)".into();
        }
    }
    // A route without a handler has what holds for every route.
    let all = path::read(file.index.settings.get(path::AROUND).map(String::as_str)).steps;
    for route in access
        .iter_mut()
        .filter(|r| r.around.is_empty() && !r.verb.is_empty())
    {
        route.around.clone_from(&all);
    }
    (outcome.value, access)
}

/// A path with every parameter as `{}`, lower case.
pub(super) fn shape(path: &str) -> String {
    let segment = |s: &str| {
        if s.starts_with('{') {
            "{}".to_owned()
        } else {
            s.to_lowercase()
        }
    };
    let parts = path.split('/').filter(|s| !s.is_empty()).map(segment);
    format!("/{}", parts.collect::<Vec<_>>().join("/"))
}

/// Two actions on one verb and path are written as one that answers 501.
fn shared(access: Vec<(String, RouteAccess)>) -> Vec<RouteAccess> {
    let key = |r: &RouteAccess| (r.path.to_lowercase(), r.verb.clone());
    let mut handlers: BTreeMap<_, BTreeSet<String>> = BTreeMap::new();
    for (handler, route) in &access {
        handlers
            .entry(key(route))
            .or_default()
            .insert(handler.clone());
    }
    let mut seen: Vec<RouteAccess> = Vec::new();
    for (_, mut route) in access {
        if handlers.get(&key(&route)).is_some_and(|h| h.len() > 1) {
            route.open = false;
            route.why = "two actions share this route (BE-X009)".into();
        }
        if !seen.contains(&route) {
            seen.push(route);
        }
    }
    seen
}
