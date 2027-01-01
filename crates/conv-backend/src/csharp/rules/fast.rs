//! FastEndpoints classes (rule 2.15b, row 3010). `endpoints_fast` says which
//! class has the exact shape; this writes its handler. FastEndpoints 9.0.0 is
//! the reference (`spikes/b2f`): an address opens only with `AllowAnonymous`.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Part, Plan, Project as Sources, RouteAccess, Symbol, SymbolKind};

use crate::csharp::syntax;

use super::handlers::Written;
use super::items::File;
use super::path;
use super::routes::{Paths, servable, shape};
use super::types::{Project, Ty, generic};
use super::wiring;
use crate::csharp::mapped::Mapped;
use crate::rustgen::{Route, Verb};

/// Stays `false` until karan-security has reviewed these classes: nothing of
/// them is read or opened.
pub(super) const KARAN_REVIEWED_ENDPOINTS: bool = false;

#[cfg(test)]
std::thread_local! {
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_ENDPOINTS) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(super) fn with_endpoints<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = OPEN.replace(on);
    let found = test();
    OPEN.set(before);
    found
}

pub(super) fn opens() -> bool {
    #[cfg(test)]
    let on = OPEN.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_ENDPOINTS;
    on
}

/// `Endpoint<..>` of the package as a base: what the class takes from it is not
/// read, and its members are converted as those of a plain class.
pub(super) fn base(project: &Project<'_>, written: &str) -> bool {
    let head = generic(written.trim()).0;
    opens()
        && matches!(head, "Endpoint" | "EndpointWithoutRequest")
        && written.ends_with('>')
        && !project.declares(head)
}

/// Whether `class` is made from such a base.
pub(super) fn is_endpoint(project: &Project<'_>, class: &Symbol) -> bool {
    class.bases.iter().any(|b| base(project, b))
}

/// The sources with `: Endpoint<..>` blanked, each line and byte in its place.
pub(super) fn without_base(project: &Sources) -> Sources {
    let mut out = project.clone();
    for file in &mut out.files {
        if !file.text.contains("Endpoint") {
            continue;
        }
        let Some(tree) = syntax::parse(&file.text) else {
            continue;
        };
        let mut spans = Vec::new();
        let mut work = vec![tree.root_node()];
        while let Some(node) = work.pop() {
            work.extend(node.named_children(&mut node.walk()));
            if node.kind() != "base_list" {
                continue;
            }
            let written = file.text.get(node.byte_range()).unwrap_or_default();
            let base = written.trim_start_matches(':').trim_start();
            if (base.starts_with("Endpoint<") || base.starts_with("EndpointWithoutRequest<"))
                && base.ends_with('>')
            {
                spans.push(node.byte_range());
                // `Configure` was read whole, by exact shape, or the address
                // is closed.
                let body = node.parent().and_then(|c| c.child_by_field_name("body"));
                if let Some(body) = body {
                    spans.extend(
                        body.named_children(&mut body.walk())
                            .filter(|m| {
                                m.kind() == "method_declaration"
                                    && m.child_by_field_name("name").is_some_and(|n| {
                                        file.text.get(n.byte_range()) == Some("Configure")
                                    })
                            })
                            .map(|m| m.byte_range()),
                    );
                }
            }
        }
        let mut bytes = std::mem::take(&mut file.text).into_bytes();
        for span in spans {
            for byte in &mut bytes[span] {
                if !matches!(byte, b'\n' | b'\r') {
                    *byte = b' ';
                }
            }
        }
        file.text = String::from_utf8_lossy(&bytes).into_owned();
    }
    out
}

/// The statements of `Program.cs` that add the package: bare, or with the one
/// form that keeps it to the assembly of the program.
pub(super) fn statement(services: bool, method: &str, arguments: &[String]) -> bool {
    const OWN_ASSEMBLY: &str =
        "o=>{o.DisableAutoDiscovery=true;o.Assemblies=[typeof(Program).Assembly];}";
    opens()
        && match (services, method, arguments) {
            (false, "UseFastEndpoints", []) | (true, "AddFastEndpoints", []) => true,
            (true, "AddFastEndpoints", [one]) => {
                one.split_whitespace().collect::<String>() == OWN_ASSEMBLY
            }
            _ => false,
        }
}

/// The error answer of the package for a value of the route or the query that
/// is no number. A value with other characters is not written.
const NOT_A_NUMBER: &str = "fn conv_bad(errors: &[(&str, Vec<String>)]) -> crate::conv_runtime::AppResult<axum::response::Response> {
    let mut all = Vec::new();
    for (name, values) in errors {
        let mut said = Vec::new();
        for value in values {
            if !value.chars().all(|c| c.is_ascii_alphanumeric() || \" -.,+_\".contains(c)) {
                return Err(crate::conv_runtime::AppError::not_converted(\"BE-X007\"));
            }
            said.push(format!(\"\\\"Value [{value}] is not valid for a [Int32] property!\\\"\"));
        }
        all.push(format!(\"\\\"{name}\\\":[{}]\", said.join(\",\")));
    }
    let text = format!(\"{{\\\"statusCode\\\":400,\\\"message\\\":\\\"One or more errors occurred!\\\",\\\"errors\\\":{{{}}}}}\", all.join(\",\"));
    Ok(axum::response::IntoResponse::into_response((axum::http::StatusCode::BAD_REQUEST, [(axum::http::header::CONTENT_TYPE, \"application/problem+json; charset=utf-8\")], text)))
}
";

fn camel(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|c| c.to_ascii_lowercase())
        .into_iter()
        .chain(letters)
        .collect()
}

type Refused = (&'static str, String);

/// The handler of `method`, the `ExecuteAsync` of `class`.
fn handler<'a>(
    file: &File<'a, '_>,
    class: &'a Symbol,
    method: &Symbol,
    name: &str,
    routed: &[Paths],
    bound: &[String],
) -> Result<String, Refused> {
    let project = &file.project;
    let no = |code: &'static str, why: &str| (code, why.to_owned());
    let answered = method
        .type_name
        .as_deref()
        .is_some_and(|t| super::handlers::is_result_type(file, t));
    let ret = match answered {
        true => Ty::Response(None),
        false => {
            project
                .returns(method, Some(class))
                .ok_or(no("BE-X008", "its return type has no match"))?
                .1
        }
    };
    let (lets, made) = wiring::construct(file, class)?;
    let mut lines = String::new();
    for line in &lets {
        lines.push_str(&format!("    {line}\n"));
    }
    // The expression is written for the inside of the class, as `Self`.
    let made = match made.strip_prefix("Self") {
        Some(rest) => {
            let path = project
                .layout
                .type_path(&class.id)
                .ok_or(no("BE-X007", "its class is not written"))?;
            format!("{path}{rest}")
        }
        None => made,
    };
    lines.push_str(&format!("    let mut endpoint = {made};\n"));
    let mut extractors = vec!["method: axum::http::Method".to_owned()];
    let mut checks = String::new();
    let mut arguments = vec!["&mut endpoint".to_owned()];
    let request = method
        .params
        .iter()
        .find(|p| p.type_name != "CancellationToken");
    if let Some(request) = request {
        let Some(Ty::Class(id)) = project.ty(&request.type_name, Some(class)) else {
            return Err(no("BE-X007", "its request is not made"));
        };
        let made = project
            .layout
            .type_path(&id)
            .ok_or(no("BE-X007", "its request is not written"))?;
        extractors.push("headers: axum::http::HeaderMap".into());
        extractors.push(
            "axum::extract::Path(path): axum::extract::Path<std::collections::HashMap<String, String>>".into(),
        );
        extractors
            .push("axum::extract::Query(q): axum::extract::Query<Vec<(String, String)>>".into());
        extractors.push("body: axum::body::Bytes".into());
        // The package also binds from a JSON or a form body.
        checks.push_str(
            "    let kind = headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();\n    if !body.is_empty() && (kind.contains(\"json\") || kind.contains(\"form\")) {\n        return Err(crate::conv_runtime::AppError::not_converted(\"BE-X007\"));\n    }\n    let mut errors: Vec<(&str, Vec<String>)> = Vec::new();\n",
        );
        let mut values = Vec::new();
        for (at, property) in bound.iter().enumerate() {
            let lower = property.to_lowercase();
            let mut keys = BTreeSet::new();
            for (_, names) in routed {
                match names.get(&lower) {
                    Some((found, false)) => keys.extend(found.iter().cloned()),
                    _ => return Err(no("BE-X007", "a property is not in every address")),
                }
            }
            let gets: Vec<String> = keys.iter().map(|k| format!("path.get({k:?})")).collect();
            let first = gets
                .into_iter()
                .reduce(|all, next| format!("{all}.or({next})"))
                .ok_or(no("BE-X007", "a property is not in the address"))?;
            let error = camel(property);
            // A value of the query replaces one of the route; each is read.
            checks.push_str(&format!(
                "    // The package names the key as it is spelled; two spellings are refused.\n    if q.iter().filter(|(k, _)| k.eq_ignore_ascii_case({property:?})).map(|(k, _)| k).collect::<std::collections::BTreeSet<_>>().len() > 1 {{\n        return Err(crate::conv_runtime::AppError::not_converted(\"BE-X007\"));\n    }}\n    let mut b{at}: i32 = 0;\n    let asked = crate::conv_runtime::query_all(&q, {property:?});\n    let query = (!asked.is_empty()).then(|| asked.join(\",\"));\n    let mut wrong = Vec::new();\n    for value in [{first}.cloned(), query].into_iter().flatten() {{\n        match crate::conv_runtime::parse::<i32>(&value, axum::http::StatusCode::BAD_REQUEST) {{\n            Ok(v) => b{at} = v,\n            Err(_) => wrong.push(value),\n        }}\n    }}\n    if !wrong.is_empty() {{\n        errors.push(({error:?}, wrong));\n    }}\n"
            ));
            values.push(format!("b{at}"));
        }
        checks.push_str("    if !errors.is_empty() {\n        return conv_bad(&errors);\n    }\n");
        arguments.push(format!("{made}::new({})", values.join(", ")));
    }
    let class_path = project
        .layout
        .type_path(&class.id)
        .ok_or(no("BE-X007", "its class is not written"))?;
    let placed = &project
        .layout
        .placed(&method.id)
        .ok_or(no("BE-X007", "it is not written"))?
        .name;
    let call = format!("{class_path}::{placed}({}).await?", arguments.join(", "));
    let answer = match &ret {
        Ty::Response(_) => format!("    Ok({call})\n"),
        t @ Ty::Class(_) if project.serialisable(t) => format!(
            "    let value = {call};\n    crate::conv_runtime::json(axum::http::StatusCode::OK, &value)\n"
        ),
        _ => return Err(no("BE-X008", "its answer is not written")),
    };
    // Axum answers HEAD with a GET handler; the package says 405.
    let head = "    if method == axum::http::Method::HEAD {\n        return Ok(axum::response::IntoResponse::into_response(axum::http::StatusCode::METHOD_NOT_ALLOWED));\n    }\n";
    Ok(format!(
        "async fn {name}({}) -> crate::conv_runtime::AppResult<axum::response::Response> {{\n{head}{checks}    let scope = &crate::conv_runtime::Scope::default();\n{lines}{answer}}}\n",
        extractors.join(", ")
    ))
}

/// Whether `source` is under the folder of `Program.cs`.
fn own_project(program: &str, source: &str) -> bool {
    program.is_empty()
        || source
            .strip_prefix(program)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn mapped(plan: &Plan) -> Option<Mapped> {
    let mut kept = plan
        .files
        .iter()
        .filter_map(|f| f.settings.get(crate::rustgen::MAPPED));
    serde_json::from_str(kept.next()?).ok()
}

/// One handler for each endpoint class of the exact shape, added to `found`.
pub(super) fn written(
    file: &mut File<'_, '_>,
    plan: &Plan,
    closed: Option<&str>,
    taken: &BTreeSet<(Verb, String)>,
    found: &mut Written,
) {
    let Some(table) = mapped(plan).filter(|_| opens()) else {
        return;
    };
    let application = path::read(file.index.settings.get(path::AROUND).map(String::as_str));
    let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
    for route in table
        .routes
        .iter()
        .filter(|r| matches!(r.verb.as_str(), "GET" | "ANY"))
    {
        *shapes.entry(shape(&route.path)).or_default() += 1;
    }
    let indexes = file.project.files;
    let mut any_bad = false;
    for mapping in &table.routes {
        let (Some(bound), Some((source, at))) = (&mapping.fast, &mapping.handler_at) else {
            continue;
        };
        let symbol = indexes.iter().find(|f| &f.path == source).and_then(|f| {
            f.symbols
                .iter()
                .find(|s| s.kind == SymbolKind::Method && s.span.start_byte == *at)
        });
        let Some((method, class)) = symbol.and_then(|m| {
            let class = file.project.symbol(m.parent.as_ref()?)?;
            Some((m, class))
        }) else {
            continue;
        };
        let Some(name) = file
            .project
            .layout
            .handler_name(&method.id)
            .map(str::to_owned)
        else {
            continue;
        };
        // An endpoint of another project is served by the package only where
        // `AddFastEndpoints` scans it, which is not read: it is closed.
        let program = file.source.path.rsplit_once('/').map_or("", |(dir, _)| dir);
        if !own_project(program, source) {
            continue;
        }
        if mapping.verb != "GET" || mapping.unknown.is_some() || !is_endpoint(&file.project, class)
        {
            continue;
        }
        let Some(routed) = servable(mapping.templates.join("/").trim_matches('/')) else {
            continue;
        };
        let routed = vec![routed];
        let around = path::of_route(
            file,
            &application,
            class,
            method,
            source,
            &[],
            (true, false),
        );
        let stopped = path::blocking(&around)
            .map(|s| format!("on its way: {} `{}`: {}", s.kind, s.name, s.why));
        let key = (Verb::Get, shape(&mapping.path));
        let why: Option<Refused> = if let Some(why) = closed {
            Some(("BE-X010", format!("every route is closed: {why}")))
        } else if !mapping.anonymous || !mapping.guards.is_empty() {
            Some((
                "BE-X010",
                "it asks who calls, which is not converted".to_owned(),
            ))
        } else if table.unfollowed {
            Some((
                "BE-X010",
                "a mapping of the program is not followed".to_owned(),
            ))
        } else if let Some(stopped) = stopped {
            Some(("BE-X010", stopped))
        } else if taken.contains(&key) || shapes.get(&key.1).is_some_and(|n| *n > 1) {
            Some((
                "BE-X009",
                "another mapping or action has this route".to_owned(),
            ))
        } else {
            None
        };
        let written = handler(file, class, method, &name, &routed, bound).and_then(|text| {
            super::super::accept::generated(&text)
                .map_err(|_| ("BE-X016", "the handler was not accepted".to_owned()))?;
            Ok(text)
        });
        let written = match (why, written) {
            (Some(why), _) => Err(why),
            (None, written) => written,
        };
        let (open, reason) = match &written {
            Ok(_) => (true, "`AllowAnonymous` in `Configure`".to_owned()),
            Err((code, why)) => (false, format!("registered, answers 501 ({code}): {why}")),
        };
        any_bad |= open && !bound.is_empty();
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
        found.told.insert((mapping.file.clone(), mapping.call));
        for path in &routed[0].0 {
            found.routes.push(Route {
                path: path.clone(),
                verb: Verb::Get,
                handler: name.clone(),
                part: Part::fixed(text.clone()),
            });
        }
        let (file_of, line) = match open {
            true => (source.clone(), method.span.start_line),
            false => (mapping.file.clone(), mapping.line),
        };
        found.access.push(RouteAccess {
            verb: mapping.verb.clone(),
            path: mapping.path.clone(),
            file: file_of,
            line,
            open,
            why: reason,
            reach: None,
            around,
        });
    }
    if any_bad && let Some(last) = found.routes.last_mut() {
        let text = last.part.text.clone();
        last.part = Part::fixed(format!("{text}\n{NOT_A_NUMBER}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_of_another_project_and_an_unwritten_version_stay_closed() {
        assert!(own_project("src/Api", "src/Api/Books/Get.cs"));
        assert!(!own_project("src/Api", "src/ApiMore/Get.cs"));
        assert!(!own_project("src/Api", "src/Core/Get.cs"));
        let unpinned = |texts: &[&str]| crate::csharp::gate::unpinned(texts.iter().copied());
        let group = |e: &str| format!("<Project><ItemGroup>{e}</ItemGroup></Project>");
        let bare = group("<PackageReference Include=\"FastEndpoints\" />");
        let pinned = group("<PackageVersion Include=\"FastEndpoints\" Version=\"9.0.0\" />");
        let other = group("<PackageVersion Include=\"FastEndpoints\" Version=\"$(Fe)\" />");
        assert!(unpinned(&[&bare]).is_some() && unpinned(&[&bare, &other]).is_some());
        assert!(unpinned(&[&bare, &pinned]).is_none());
    }

    #[test]
    fn the_switch_is_off_and_only_the_known_statements_are_taken() {
        assert!(!KARAN_REVIEWED_ENDPOINTS && !statement(false, "UseFastEndpoints", &[]));
        with_endpoints(true, || {
            assert!(statement(false, "UseFastEndpoints", &[]));
            let prefix = ["c => c.Endpoints.RoutePrefix = \"x\"".to_owned()];
            assert!(!statement(false, "UseFastEndpoints", &prefix));
            assert!(!statement(true, "AddFastEndpoints", &prefix));
        });
    }
}
