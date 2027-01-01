//! Handlers that are not actions of a controller (rule 2.15a). The core takes
//! a method and the addresses it is mapped on, and knows nothing of how it was
//! found: it binds the parameters as ASP.NET binds a minimal API, calls the
//! converted method and writes the answer.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Part, Plan, RouteAccess, Symbol, SymbolKind};

use super::inputs;
use super::items::File;
use super::path;
use super::routes::{Paths, servable};
use super::types::{Ty, attribute_names, generic, has};
use crate::csharp::mapped::{Mapped, Mapping};
use crate::rustgen::{Route, Verb};

/// Stays `false` until karan-security has reviewed these handlers: no address
/// of a minimal API opens.
pub(super) const KARAN_REVIEWED_MINIMAL_API: bool = false;

#[cfg(test)]
std::thread_local! {
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_MINIMAL_API) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(super) fn with_minimal_api<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = OPEN.replace(on);
    let found = test();
    OPEN.set(before);
    found
}

pub(super) fn opens() -> bool {
    #[cfg(test)]
    let on = OPEN.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_MINIMAL_API;
    on
}

/// Result types of `Microsoft.AspNetCore.Http.HttpResults`.
pub(super) const RESULTS: &[&str] = &[
    "IResult",
    "Results",
    "Ok",
    "Created",
    "NoContent",
    "NotFound",
    "BadRequest",
    "UnauthorizedHttpResult",
    "Conflict",
    "UnprocessableEntity",
];

/// Whether a written return type is an answer the handler makes itself.
pub(super) fn is_result_type(file: &File<'_, '_>, written: &str) -> bool {
    let (mut head, args) = generic(written.trim());
    if matches!(head, "Task" | "ValueTask")
        && let [inner] = &args[..]
    {
        head = generic(inner).0;
    }
    let head = head.rsplit('.').next().unwrap_or(head);
    RESULTS.contains(&head) && !file.project.declares(head)
}

/// What a result helper of `TypedResults` or `Results` answers.
pub(super) enum Helper {
    /// The status, with no body.
    Empty(&'static str),
    /// The status, with the argument as JSON; nothing for a null one.
    Value(&'static str),
    Created,
}

/// The helper named `written` with this many arguments, if its answer is
/// known.
pub(super) fn helper(written: &str, count: usize) -> Option<Helper> {
    let name = written
        .strip_prefix("TypedResults.")
        .or_else(|| written.strip_prefix("Results."))?;
    let name = name.split('<').next().unwrap_or(name);
    let status = match name {
        "Ok" => "OK",
        "NoContent" => "NO_CONTENT",
        "NotFound" => "NOT_FOUND",
        "BadRequest" => "BAD_REQUEST",
        "Unauthorized" => "UNAUTHORIZED",
        "Conflict" => "CONFLICT",
        "UnprocessableEntity" => "UNPROCESSABLE_ENTITY",
        "Created" => return (count == 2).then_some(Helper::Created),
        _ => return None,
    };
    match (count, status) {
        (0, _) => Some(Helper::Empty(status)),
        (1, "NO_CONTENT" | "UNAUTHORIZED") => None,
        (1, _) => Some(Helper::Value(status)),
        _ => None,
    }
}

/// Attributes that only describe an endpoint.
const DESCRIBES: &[&str] = &[
    "EndpointSummary",
    "EndpointDescription",
    "EndpointName",
    "Tags",
];

/// Why a handler is not bound: the code and what it is about.
type Refused = (&'static str, String);

fn refused<T>(code: &'static str, why: impl Into<String>) -> Result<T, Refused> {
    Err((code, why.into()))
}

/// The handler `name` that calls `method` of `class`, mapped at the templates
/// `paths` (as Axum writes them, with the names of their parameters).
fn bind(
    file: &File<'_, '_>,
    inputs: &inputs::Inputs,
    class: &Symbol,
    method: &Symbol,
    name: &str,
    routed: &[Paths],
    get_only: bool,
) -> Result<String, Refused> {
    let project = &file.project;
    let is_result = method
        .type_name
        .as_deref()
        .is_some_and(|t| is_result_type(file, t));
    if !method.type_params.is_empty() {
        return refused("BE-X007", "a generic method is not bound");
    }
    if !has(method, "public") {
        return refused("BE-X007", "the method is not public");
    }
    let (is_async, ret) = if is_result {
        let task = method
            .type_name
            .as_deref()
            .is_some_and(|t| matches!(generic(t.trim()).0, "Task" | "ValueTask"));
        (task || has(method, "async"), Ty::Response(None))
    } else {
        project
            .returns(method, Some(class))
            .ok_or(("BE-X008", "its return type has no match".to_owned()))?
    };
    let mut lines = String::new();
    let mut names = Vec::new();
    let (mut uses_path, mut uses_query, mut uses_headers, mut uses_scope) =
        (false, false, false, false);
    let mut body = None;
    for param in &method.params {
        if param.type_name == "CancellationToken" {
            continue;
        }
        let written = param.name.trim_start_matches('@');
        let from = attribute_names(&param.attributes);
        if let Some(other) = from
            .iter()
            .find(|a| !matches!(a.as_str(), "FromRoute" | "FromQuery" | "FromBody"))
        {
            return refused("BE-X007", format!("`[{other}]` on `{written}`"));
        }
        if param.attributes.iter().any(|a| a.contains('(')) {
            return refused(
                "BE-X007",
                format!("`{written}` is bound under another name"),
            );
        }
        let ty = if is_result {
            project.given(&param.type_name, class)
        } else {
            project.ty(&param.type_name, Some(class))
        };
        let Some(ty) = ty else {
            return refused(
                "BE-X003",
                format!("`{}` is not made for a handler", param.type_name),
            );
        };
        let local = format!("a{}", names.len());
        names.push(local.clone());
        if ty == Ty::Sender && from.is_empty() {
            uses_scope = true;
            lines.push_str(&format!(
                "    let {local} = crate::conv_runtime::Sender::new(scope.clone());\n"
            ));
            continue;
        }
        let (inner, optional) = match &ty {
            Ty::Option(t) => (t.as_ref(), true),
            other => (other, false),
        };
        let in_path = routed
            .iter()
            .filter(|(_, names)| names.contains_key(&written.to_lowercase()))
            .count();
        let simple = matches!(inner, Ty::Str | Ty::Bool | Ty::Int(_) | Ty::Guid);
        if !simple {
            // A project class that is not injected is the JSON body.
            let data = matches!(inner, Ty::Class(_)) && project.serialisable(inner);
            if !data || optional || in_path > 0 || param.default.is_some() || body.is_some() {
                return refused(
                    if data { "BE-X007" } else { "BE-X003" },
                    format!("`{written}` of type `{}` is not bound", param.type_name),
                );
            }
            let Ty::Class(id) = inner else { unreachable!() };
            let table = inputs::table(file, inputs, id, false).map_err(|why| ("BE-X007", why))?;
            body = Some((
                local,
                project.rust(inner, &BTreeSet::new()),
                written.to_owned(),
                table,
            ));
            continue;
        }
        if *inner == Ty::Str && !optional && !file.nullable_on() {
            return refused("BE-X007", format!("`{written}` may be null here"));
        }
        let from_path = in_path > 0 || from.iter().any(|a| a == "FromRoute");
        if from_path && (in_path != routed.len() || optional || param.default.is_some()) {
            return refused("BE-X007", format!("`{written}` is not in every address"));
        }
        if !from_path && from.iter().any(|a| a == "FromBody") {
            return refused("BE-X007", format!("`{written}` is a simple body"));
        }
        let values = if from_path {
            uses_path = true;
            // The router names a parameter by its place.
            let keys: BTreeSet<&String> = routed
                .iter()
                .filter_map(|(_, names)| names.get(&written.to_lowercase()))
                .flat_map(|(keys, _)| keys)
                .collect();
            let gets: Vec<String> = keys.iter().map(|k| format!("path.get({k:?})")).collect();
            let first = gets
                .into_iter()
                .reduce(|all, next| format!("{all}.or({next})"));
            format!(
                "{}.map(String::as_str).into_iter().collect::<Vec<_>>()",
                first.unwrap_or_default()
            )
        } else {
            uses_query = true;
            format!("crate::conv_runtime::query_all(&q, {written:?})")
        };
        const BAD: &str = "return Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::BAD_REQUEST))";
        let missing = match param.default.as_deref().map(str::trim) {
            None if optional => "None".to_owned(),
            None => BAD.to_owned(),
            Some(value) => {
                let value = match inner {
                    Ty::Str => value
                        .strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .filter(|v| v.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '))
                        .map(|v| format!("{v:?}.to_string()")),
                    Ty::Bool => matches!(value, "true" | "false").then(|| value.to_owned()),
                    Ty::Int(_) => value.parse::<i32>().ok().map(|v| v.to_string()),
                    _ => None,
                };
                value
                    .filter(|_| !optional)
                    .ok_or(("BE-X007", format!("the default of `{written}`")))?
            }
        };
        // A value a constraint refuses finds no route.
        let constrained = routed
            .iter()
            .filter_map(|(_, names)| names.get(&written.to_lowercase()))
            .any(|(_, strict)| *strict);
        let bad = match from_path && constrained {
            true => BAD.replace("BAD_REQUEST", "NOT_FOUND"),
            false => BAD.to_owned(),
        };
        let read = match inner {
            Ty::Str => "v".to_owned(),
            other => format!(
                "match crate::conv_runtime::parse::<{}>(&v, axum::http::StatusCode::NOT_FOUND) {{ Ok(v) => v, Err(_) => {bad} }}",
                project.rust(other, &BTreeSet::new())
            ),
        };
        let read = if optional {
            format!("Some({read})")
        } else {
            read
        };
        // Several values of one name are joined, as ASP.NET joins them.
        lines.push_str(&format!(
            "    let {local} = match Some({values}).filter(|v| !v.is_empty()).map(|v| v.join(\",\")) {{\n        Some(v) => {read},\n        None => {missing},\n    }};\n"
        ));
    }
    let mut extractors = Vec::new();
    if uses_path {
        extractors.push(
            "axum::extract::Path(path): axum::extract::Path<std::collections::HashMap<String, String>>"
                .to_owned(),
        );
    }
    if uses_query {
        extractors.push(
            "axum::extract::Query(q): axum::extract::Query<Vec<(String, String)>>".to_owned(),
        );
    }
    if let Some((local, ty, parameter, table)) = &body {
        uses_headers = true;
        extractors.push(
            "body: Result<crate::conv_runtime::RawBody, axum::response::Response>".to_owned(),
        );
        // A body is judged before the other values, and answers with no text.
        lines.insert_str(
            0,
            &format!(
                "    const CHECKED: crate::conv_runtime::Types = {table};\n    let kind = headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();\n    let kind = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();\n    if !(kind == \"application/json\" || kind.starts_with(\"application/\") && kind.ends_with(\"+json\")) {{\n        return Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE));\n    }}\n    let {local}: {ty} = match body.map_err(|r| r.status()).and_then(|b| b.read(CHECKED, {parameter:?}).map_err(|e| e.map_or_else(|r| r.status(), |_| axum::http::StatusCode::BAD_REQUEST))) {{\n        Ok(value) => value,\n        Err(status) => return Ok(axum::response::IntoResponse::into_response(status)),\n    }};\n"
            ),
        );
    }
    // Axum answers HEAD with a GET handler; ASP.NET says 405.
    if get_only {
        extractors.insert(0, "method: axum::http::Method".to_owned());
        lines.insert_str(
            0,
            "    if method == axum::http::Method::HEAD {\n        return Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::METHOD_NOT_ALLOWED));\n    }\n",
        );
    }
    if uses_headers {
        extractors.insert(0, "headers: axum::http::HeaderMap".to_owned());
    }
    if uses_scope {
        lines.insert_str(
            0,
            "    let scope = crate::conv_runtime::Scope::default();\n",
        );
    }
    let class_path = project
        .layout
        .type_path(&class.id)
        .ok_or(("BE-X007", "its class is not written".to_owned()))?;
    let placed = &project
        .layout
        .placed(&method.id)
        .ok_or(("BE-X007", "it is not written".to_owned()))?
        .name;
    let call = format!(
        "{class_path}::{placed}({}){}?",
        names.join(", "),
        if is_async { ".await" } else { "" }
    );
    let answer = match &ret {
        Ty::Response(_) => format!("    Ok({call})\n"),
        Ty::Unit => format!(
            "    {call};\n    Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::OK))\n"
        ),
        Ty::Str if file.nullable_on() => {
            format!("    Ok(crate::conv_runtime::text(Some({call})))\n")
        }
        t if project.serialisable(t) && !matches!(t, Ty::Str | Ty::Option(_)) => format!(
            "    let value = {call};\n    crate::conv_runtime::json(axum::http::StatusCode::OK, &value)\n"
        ),
        _ => return refused("BE-X008", "its answer is not written"),
    };
    Ok(format!(
        "async fn {name}({}) -> crate::conv_runtime::AppResult<axum::response::Response> {{\n{lines}{answer}}}\n",
        extractors.join(", ")
    ))
}

fn verb(written: &str) -> Option<Verb> {
    Some(match written {
        "GET" => Verb::Get,
        "POST" => Verb::Post,
        "PUT" => Verb::Put,
        "DELETE" => Verb::Delete,
        "PATCH" => Verb::Patch,
        _ => return None,
    })
}

/// The mappings read over the project.
fn mapped(plan: &Plan) -> Option<Mapped> {
    let mut kept = plan
        .files
        .iter()
        .filter_map(|f| f.settings.get(crate::rustgen::MAPPED));
    serde_json::from_str(kept.next()?).ok()
}

/// What was made of the mappings whose handler is a method of the project.
#[derive(Default)]
pub(super) struct Written {
    pub(super) routes: Vec<Route>,
    pub(super) access: Vec<RouteAccess>,
    /// The mappings told here: file and bytes of the call.
    pub(super) told: BTreeSet<(String, (usize, usize))>,
}

/// One handler for each method that is mapped, with what closes its
/// addresses. `taken`: the verb and shape of the routes of controllers;
/// `closed`: why every route of the project is closed.
pub(super) fn written(
    file: &mut File<'_, '_>,
    plan: &Plan,
    closed: Option<&str>,
    taken: &BTreeSet<(Verb, String)>,
) -> Written {
    let mut found = Written::default();
    let Some(table) = mapped(plan) else {
        return found;
    };
    let application = path::read(file.index.settings.get(path::AROUND).map(String::as_str));
    let mut by_method: BTreeMap<(&str, usize), Vec<&Mapping>> = BTreeMap::new();
    let mut shapes: BTreeMap<(Verb, String), usize> = BTreeMap::new();
    for route in &table.routes {
        if let Some(verb) = verb(&route.verb) {
            *shapes
                .entry((verb, super::routes::shape(&route.path)))
                .or_default() += 1;
        }
        if let Some((path, at)) = &route.handler_at
            && !route.lambda
        {
            by_method.entry((path, *at)).or_default().push(route);
        }
    }
    let indexes = file.project.files;
    for ((source, at), mappings) in by_method {
        let symbol = indexes.iter().find(|f| f.path == source).and_then(|f| {
            f.symbols
                .iter()
                .find(|s| s.kind == SymbolKind::Method && s.span.start_byte == at)
        });
        let Some((method, class)) = symbol.and_then(|m| {
            let class = file.project.symbol(m.parent.as_ref()?)?;
            Some((m, class))
        }) else {
            continue;
        };
        // An instance method (FastEndpoints among them) is left to the router.
        if !has(method, "static") {
            continue;
        }
        let Some(name) = file
            .project
            .layout
            .handler_name(&method.id)
            .map(str::to_owned)
        else {
            continue;
        };
        let mut addresses = Vec::new();
        let mut unwritten = false;
        for mapping in &mappings {
            let verb = verb(&mapping.verb);
            let template = mapping.templates.join("/");
            let paths = mapping
                .unknown
                .is_none()
                .then(|| servable(template.trim_matches('/')))
                .flatten();
            match (verb, paths) {
                (Some(verb), Some((paths, names))) => {
                    addresses.push((*mapping, verb, paths, names));
                }
                _ => unwritten = true,
            }
        }
        // One mapping that cannot be written leaves them all to the router.
        if unwritten || addresses.is_empty() {
            continue;
        }
        let path = source.to_owned();
        let writes = addresses.iter().all(|a| !matches!(a.1, Verb::Get));
        let only_get = addresses.iter().all(|a| matches!(a.1, Verb::Get));
        let around = path::of_route(
            file,
            &application,
            class,
            method,
            &path,
            &[],
            (only_get, writes),
        );
        let stopped = path::blocking(&around)
            .map(|s| format!("on its way: {} `{}`: {}", s.kind, s.name, s.why));
        let checks: Vec<&str> = mappings
            .iter()
            .flat_map(|m| m.guards.iter().map(|g| g.name.as_str()))
            .collect();
        let attribute = attribute_names(&method.attributes)
            .into_iter()
            .find(|a| !DESCRIBES.contains(&a.as_str()));
        let shared = addresses.iter().any(|(m, verb, _, _)| {
            let key = (*verb, super::routes::shape(&m.path));
            taken.contains(&key) || shapes.get(&key).is_some_and(|n| *n > 1)
        });
        let why: Option<Refused> = if let Some(why) = closed {
            Some(("BE-X010", format!("every route is closed: {why}")))
        } else if let Some(check) = checks.first() {
            Some((
                "BE-X010",
                format!("{check} on the mapping is not converted for a minimal API"),
            ))
        } else if mappings.iter().any(|m| m.anonymous) {
            Some(("BE-X010", "AllowAnonymous on the mapping".to_owned()))
        } else if let Some(attribute) = attribute {
            Some(("BE-X010", format!("`[{attribute}]` on the handler")))
        } else if table.unfollowed || application.setup.jwt.is_some() {
            Some(("BE-X010", "the program has a sign-in check".to_owned()))
        } else if let Some(stopped) = stopped {
            Some(("BE-X010", stopped))
        } else if shared {
            Some((
                "BE-X009",
                "another mapping or action has this route".to_owned(),
            ))
        } else if mappings.iter().any(|m| m.conditional) {
            Some(("BE-X007", "it is mapped only in some cases".to_owned()))
        } else {
            None
        };
        let routed: Vec<Paths> = addresses
            .iter()
            .map(|a| (a.2.clone(), a.3.clone()))
            .collect();
        // A handler that cannot be bound says so, whatever else closes it.
        let bound = bind(
            file,
            &application.inputs,
            class,
            method,
            &name,
            &routed,
            only_get,
        )
        .and_then(|text| {
            super::super::accept::generated(&text.replace("{TABLE}", "todo!()"))
                .map_err(|_| ("BE-X016", "the handler was not accepted".to_owned()))?;
            Ok(text)
        });
        let written = match (why, bound) {
            (Some(why), _) => Err(why),
            (None, Err(why)) => Err(why),
            (None, Ok(_)) if !opens() => Err((
                "BE-X010",
                "a minimal API handler waits for the security review".to_owned(),
            )),
            (None, Ok(text)) => Ok(text),
        };
        let (open, reason) = match &written {
            Ok(_) => (
                true,
                "no guard was found in anything the build reads".to_owned(),
            ),
            Err((code, why)) => (false, format!("registered, answers 501 ({code}): {why}")),
        };
        let text = written.unwrap_or_else(|(code, why)| {
            file.note(
                code,
                format!("{}.{}: the route answers 501: {why}", class.name, method.name),
                method,
            );
            format!(
                "async fn {name}() -> crate::conv_runtime::AppResult<axum::response::Response> {{\n    Err(crate::conv_runtime::AppError::not_converted({code:?}))\n}}\n"
            )
        });
        for (mapping, verb, paths, _) in addresses {
            found.told.insert((mapping.file.clone(), mapping.call));
            for written in &paths {
                found.routes.push(Route {
                    path: written.clone(),
                    verb,
                    handler: name.clone(),
                    part: Part::fixed(text.clone()),
                });
            }
            // An open route is the method's, so that what it reaches is read.
            let (file_of, line) = match open {
                true => (path.clone(), method.span.start_line),
                false => (mapping.file.clone(), mapping.line),
            };
            found.access.push(RouteAccess {
                verb: mapping.verb.clone(),
                path: mapping.path.clone(),
                file: file_of,
                line,
                open,
                why: reason.clone(),
                reach: None,
                around: around.clone(),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_and_only_a_test_turns_it() {
        assert!(!opens());
        with_minimal_api(true, || assert!(opens()));
        assert!(!opens());
    }

    use crate::csharp::rules::tests::{convert_project, one};
    use conv_core::model::SourceFile;

    /// `conv_routes.rs` of a program with these mappings and handlers, with
    /// the switch on.
    pub(super) fn mapped_routes(mappings: &str, handlers: &str) -> String {
        let mut sources = one(&format!(
            "using Microsoft.AspNetCore.Http.HttpResults;\nnamespace J;\n{handlers}"
        ));
        sources.push(SourceFile::new(
            "Program.cs",
            format!("using J;\nvar builder = WebApplication.CreateBuilder(args);\nvar app = builder.Build();\n{mappings}\napp.Run();\n"),
        ));
        with_minimal_api(true, || {
            // Text is answered only where nullable reference types are on.
            let project = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup></Project>";
            convert_project(&sources, &[("App.csproj", project)]).files["src/conv_routes.rs"]
                .render()
                .text
        })
    }

    #[track_caller]
    fn opened(routes: &str, name: &str, open: bool) {
        let at = routes.find(&format!("async fn {name}(")).expect(routes);
        let body = &routes[at..at + routes[at..].find("\n}\n").unwrap()];
        assert_eq!(!body.contains("not_converted"), open, "{body}");
    }

    #[test]
    fn a_handler_that_answers_with_the_result_helpers_is_judged() {
        let routes = mapped_routes(
            "app.MapGet(\"/a/{id}\", H.Either);\napp.MapGet(\"/b/{id}\", H.Status);\napp.MapGet(\"/c/{id}\", H.Own);",
            r#"
public static class Mine { public static string Ok() { System.IO.File.Delete("x"); return ""; } }
public static class H
{
    public static Results<Ok<int>, NotFound> Either(int id)
    {
        if (id == 0) return TypedResults.NotFound();
        return TypedResults.Ok(id);
    }
    public static IResult Status(int id)
    {
        if (id == 1) return TypedResults.Conflict(id);
        if (id == 2) return TypedResults.UnprocessableEntity(id);
        if (id == 3) return TypedResults.Unauthorized();
        return Results.Created("/x", id);
    }
    public static string Own(int id) => Mine.Ok();
}
"#,
        );
        opened(&routes, "route_H_Either", true);
        opened(&routes, "route_H_Status", true);
        opened(&routes, "route_H_Own", false);
    }

    #[test]
    fn parameters_are_bound_from_the_route_the_query_and_the_body() {
        let routes = mapped_routes(
            "app.MapPost(\"/a/{id}\", H.Bound);\napp.MapGet(\"/b\", H.Header);\napp.MapGet(\"/c\", H.Group);",
            r#"
public class Item { public int Id { get; set; } }
public record Filter(int Page);
public static class H
{
    public static string Bound(int id, string? name, int size, Item item) => "x";
    public static string Header([Microsoft.AspNetCore.Mvc.FromHeader] string agent) => agent;
    public static string Group([AsParameters] Filter filter) => "x";
}
"#,
        );
        opened(&routes, "route_H_Bound", true);
        for bound in [
            "path.get(\"p1\")",
            "query_all(&q, \"name\")",
            "query_all(&q, \"size\")",
            "body.map_err",
        ] {
            assert!(routes.contains(bound), "{bound}: {routes}");
        }
        opened(&routes, "route_H_Header", false);
        opened(&routes, "route_H_Group", false);
    }

    #[test]
    fn only_the_helpers_whose_answer_is_known_are_taken() {
        assert!(matches!(
            helper("TypedResults.Ok", 0),
            Some(Helper::Empty("OK"))
        ));
        assert!(matches!(
            helper("Results.NotFound", 1),
            Some(Helper::Value("NOT_FOUND"))
        ));
        assert!(matches!(
            helper("TypedResults.Created", 2),
            Some(Helper::Created)
        ));
        for (name, count) in [
            ("TypedResults.NoContent", 1),
            ("TypedResults.Unauthorized", 1),
            ("Results.Problem", 0),
            ("Results.Ok", 2),
            ("Results.StatusCode", 1),
            ("Ok", 0),
        ] {
            assert!(helper(name, count).is_none(), "{name}");
        }
    }
}
