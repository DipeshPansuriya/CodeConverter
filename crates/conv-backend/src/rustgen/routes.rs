//! `conv_routes.rs`: the handlers of all controllers and one router
//! (rule book 2.13).

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Diagnostic, Outcome, OutputFile, Part};

const CONFLICT: &str = "route_conv_conflict";

/// `Any` is an action with no verb attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verb {
    Get,
    Post,
    Put,
    Delete,
    Patch,
    Head,
    Options,
    Any,
}

impl Verb {
    fn function(self) -> &'static str {
        match self {
            Verb::Get => "get",
            Verb::Post => "post",
            Verb::Put => "put",
            Verb::Delete => "delete",
            Verb::Patch => "patch",
            Verb::Head => "head",
            Verb::Options => "options",
            Verb::Any => "any",
        }
    }
}

/// One URL template and verb of an action.
#[derive(Debug, Clone)]
pub struct Route {
    /// Axum path in the written casing, parameters as `{pN}` or `{*pN}`.
    pub path: String,
    pub verb: Verb,
    /// Function name of the handler (`Layout::handler_name`).
    pub handler: String,
    /// The handler function, with its stub. Routes that share a handler give
    /// the same part; it is written once.
    pub part: Part,
}

/// `conv_routes.rs` from all routes. `uses` are the `use` lines the handlers
/// need; the router itself needs none. Verbs of one path share a `.route`, a
/// path with a capital is also registered in lower case (`BE-W004`), and two
/// actions on one verb and shape get one handler answering 501 (`BE-X009`).
pub fn routes_file(uses: &[String], routes: Vec<Route>) -> Outcome<OutputFile> {
    routes_file_with(uses, routes, false, &[])
}

/// [`routes_file`]; with `cors` every request passes `cors_any` first. `hosts`
/// are the names of `AllowedHosts`, none when any host is answered.
pub(super) fn routes_file_with(
    uses: &[String],
    routes: Vec<Route>,
    cors: bool,
    hosts: &[String],
) -> Outcome<OutputFile> {
    #[derive(Default)]
    struct Path {
        written: BTreeSet<String>,
        verbs: BTreeMap<Verb, BTreeMap<String, Part>>,
    }
    let mut paths: BTreeMap<String, Path> = BTreeMap::new();
    let mut handlers: BTreeMap<String, Part> = BTreeMap::new();
    for mut route in routes {
        if !route.path.starts_with('/') {
            route.path.insert(0, '/');
        }
        handlers.insert(route.handler.clone(), route.part.clone());
        // Parameters are `{pN}`, so lower case changes literals only.
        let path = paths.entry(route.path.to_lowercase()).or_default();
        path.written.insert(route.path);
        path.verbs
            .entry(route.verb)
            .or_default()
            .insert(route.handler, route.part);
    }

    let mut diagnostics = Vec::new();
    let mut conflict = false;
    let mut lines = BTreeMap::new();
    for (key, path) in &paths {
        let mut calls = Vec::new();
        let mut any = None;
        for (verb, actions) in &path.verbs {
            if actions.len() > 1 {
                conflict = true;
                for (name, part) in actions {
                    let message = format!(
                        "{} {key}: {name} shares its route with another action; the route answers 501",
                        verb.function()
                    );
                    let mut d = Diagnostic::coded("BE-X009", message);
                    d.symbol = part.symbol.clone();
                    diagnostics.push(d);
                }
            }
            let handler = match actions.keys().next() {
                Some(only) if actions.len() == 1 => only.as_str(),
                _ => CONFLICT,
            };
            if *verb == Verb::Any {
                any = Some(handler);
            } else {
                calls.push((verb.function(), handler));
            }
        }
        let mut chain = String::new();
        for (verb, handler) in &calls {
            if chain.is_empty() {
                chain = format!("axum::routing::{verb}({handler})");
            } else {
                chain.push_str(&format!(".{verb}({handler})"));
            }
        }
        match any {
            Some(handler) if chain.is_empty() => chain = format!("axum::routing::any({handler})"),
            Some(handler) => chain.push_str(&format!(".fallback({handler})")),
            None => {}
        }
        let handlers: Vec<(&String, &Part)> = path.verbs.values().flatten().collect();
        for written in path.written.iter().chain([key]) {
            lines.insert(written.clone(), (chain.clone(), handlers.clone()));
        }
    }
    // Axum panics at start on a catch-all beside a parameter in its place, so
    // the catch-all is left out: its URLs give 404.
    let parameters: Vec<String> = lines.keys().cloned().collect();
    let mut left_out = BTreeSet::new();
    lines.retain(|path, (_, handlers)| {
        let Some((prefix, _)) = path.split_once("{*") else {
            return true;
        };
        let taken = parameters.iter().any(|other| {
            other
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('{') && !rest.starts_with("{*"))
        });
        if taken {
            for (name, part) in handlers {
                if left_out.insert((*name).clone()) {
                    let message = format!(
                        "{path}: {name} is not routed, a parameter route is in the same place"
                    );
                    let mut d = Diagnostic::coded("BE-X009", message);
                    d.symbol = part.symbol.clone();
                    diagnostics.push(d);
                }
            }
        }
        !taken
    });
    let mut text = String::new();
    for line in uses {
        text.push_str(line);
        text.push('\n');
    }
    if !text.is_empty() {
        text.push('\n');
    }
    let templates: Vec<&String> = lines.keys().collect();
    text.push_str(&format!(
        "pub fn router() -> axum::Router {{\n    const HOSTS: &[&str] = &{hosts:?};\n    const ROUTES: &[&str] = &{templates:?};\n    let routes = axum::Router::new()\n"
    ));
    for (path, (chain, _)) in &lines {
        text.push_str(&format!("        .route({path:?}, {chain})\n"));
    }
    text.push_str("        .layer(axum::middleware::from_fn(crate::conv_runtime::catch_panic))\n");
    // The last layer is the outermost: it also marks an answer to a panic.
    if cors {
        text.push_str("        .layer(axum::middleware::from_fn(crate::conv_runtime::cors_any))\n");
    }
    text.push_str("    ;\n    axum::Router::new().fallback_service(routes).layer(axum::middleware::from_fn(\n        |request: axum::extract::Request, next: axum::middleware::Next| {\n            crate::conv_runtime::front(HOSTS, ROUTES, request, next)\n        },\n    ))\n}\n");
    if conflict {
        text.push_str(&format!(
            "\nasync fn {CONFLICT}() -> crate::conv_runtime::AppResult<axum::response::Response> {{\n    Err(crate::conv_runtime::AppError::not_converted(\"BE-X009\"))\n}}\n"
        ));
    }
    let mut parts = vec![Part::fixed(text)];
    for part in handlers.into_values() {
        parts.push(Part::fixed("\n"));
        parts.push(part);
    }
    Outcome {
        value: OutputFile {
            path: "src/conv_routes.rs".into(),
            parts,
        },
        diagnostics,
    }
}
