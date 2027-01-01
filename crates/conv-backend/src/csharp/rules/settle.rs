//! Which open routes run converted code. A route with no guard whose handler,
//! controller or action is a stub or a stand-in answers 501: it is listed
//! apart. Where this cannot be told, the route stays in the open list, so that
//! the list is complete for every route that may run converted code.
//!
//! A route that stays open and can still reach something not converted says so
//! in `reach`: what is a stub and what calls what is read by
//! [`crate::rustgen::reach`], as for the functions.

use std::collections::BTreeMap;

use conv_core::model::{OutputFile, Part, Plan, Reach, RouteAccess, Symbol, SymbolKind};
use conv_core::report::{TOKEN_CHECKED, UNCONVERTED};

use crate::rustgen::Layout;
use crate::rustgen::reach::Calls;

const ROUTES: &str = "src/conv_routes.rs";

/// The route file, by the handlers its parts write.
struct Written<'a> {
    handlers: BTreeMap<&'a str, &'a Part>,
    /// Whether a stand-in took a handler out.
    stand_in: bool,
}

impl<'a> Written<'a> {
    fn of(parts: &[&'a Part]) -> Self {
        let mut handlers = BTreeMap::new();
        for part in parts {
            for after in part.text.split("async fn ").skip(1) {
                if let Some((name, _)) = after.split_once('(') {
                    handlers.entry(name).or_insert(*part);
                }
            }
        }
        let gone = |p: &&Part| p.stub.as_ref() == Some(&p.text) && p.item.is_some();
        Self {
            handlers,
            stand_in: parts.iter().any(gone),
        }
    }
}

/// Takes the routes that run nothing of the source out of the open ones. It
/// never opens one.
pub(in crate::csharp) fn settle_routes(
    plan: &Plan,
    files: &[OutputFile],
    kept: &[String],
    routes: &mut [RouteAccess],
) {
    let layout = Layout::new(plan);
    let calls = Calls::of(files, kept);
    let parts: Vec<&Part> = files
        .iter()
        .find(|f| f.path == ROUTES)
        .map(|f| f.parts.iter().collect())
        .unwrap_or_default();
    // Read once: a search for each route takes half a minute at 16,000 routes.
    let written = Written::of(&parts);
    let mut declared: BTreeMap<(&str, u32), Vec<&Symbol>> = BTreeMap::new();
    for file in &plan.files {
        for symbol in file.symbols.iter().filter(|s| s.kind == SymbolKind::Method) {
            let at = (file.path.as_str(), symbol.span.start_line);
            declared.entry(at).or_default().push(symbol);
        }
    }
    for route in routes.iter_mut().filter(|r| r.open) {
        let actions = declared
            .get(&(route.file.as_str(), route.line))
            .cloned()
            .unwrap_or_default();
        let stubbed = !actions.is_empty()
            && actions
                .iter()
                .all(|action| !runs(&layout, &written, &calls, kept, action));
        if stubbed {
            route.open = false;
            // Not "no guard found" for one that does check a token.
            route.why = if route.why == TOKEN_CHECKED {
                "a token is checked and the code behind it is not converted (BE-X013)".into()
            } else {
                UNCONVERTED.into()
            };
        } else {
            route.reach = behind(&layout, &calls, &actions);
        }
    }
}

/// What the handlers of an open route can run into.
fn behind(layout: &Layout, calls: &Calls, actions: &[&Symbol]) -> Option<Reach> {
    let mut all = Reach::default();
    // Nothing to follow: it is not said to work.
    let lost = || "its handler".to_owned();
    if actions.is_empty() {
        all.unknown.push(lost());
    }
    for action in actions {
        let handler = layout.handler_name(&action.id);
        let node = handler.and_then(|h| calls.free("conv_routes", h));
        match node {
            Some(node) => {
                let found = calls.reach(node).unwrap_or_default();
                all.stops.extend(found.stops);
                all.more += found.more;
                all.unknown.extend(found.unknown);
            }
            None => all.unknown.push(lost()),
        }
    }
    all.unknown.dedup();
    (!all.stops.is_empty() || !all.unknown.is_empty()).then_some(all)
}

/// Whether a request to the handler of `action` may run code made from it.
fn runs(
    layout: &Layout,
    routes: &Written<'_>,
    calls: &Calls,
    kept: &[String],
    action: &Symbol,
) -> bool {
    let (Some(handler), Some(placed)) =
        (layout.handler_name(&action.id), layout.placed(&action.id))
    else {
        return true;
    };
    // What is the user's is not looked into.
    if kept.iter().any(|k| k == ROUTES || *k == placed.output_path) {
        return true;
    }
    let Some(written) = routes.handlers.get(handler) else {
        // No handler by this name: a stand-in took it out, or nothing is told.
        return !routes.stand_in;
    };
    // A controller's action, or a method a mapping names.
    let called = ["controller.", "::"].map(|on| format!("{on}{}(", placed.name));
    if !called.iter().any(|c| written.text.contains(c)) {
        return false;
    }
    let stub = |node: Option<usize>| node.is_some_and(|n| calls.is_stub(n));
    // A controller that cannot be made answers before the action runs.
    !stub(calls.of_symbol(&action.id)) && !stub(calls.sibling(&action.id, "conv_new"))
}
