//! Routes of controller actions and of minimal API mappings, with the guards
//! that are declared and a mark for those whose checks are not known.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::graph::{Builder, Certainty, EdgeKind, Guard, Node as GraphNode, NodeKind, Route};
use conv_core::model::{Symbol, SymbolKind};

use super::super::mapped::{self, Mapped};
use super::declare::World;
use super::{LANGUAGE, function_id, source, walk};
use crate::csharp::actions;
use crate::csharp::rules::addresses;
use crate::csharp::rules::types::attribute_list;

/// What the start-up code adds to every route and cannot be read from them.
#[derive(Default)]
struct Global {
    /// Steps before every route: none of them is a check on a route.
    steps: BTreeSet<&'static str>,
    /// A mediator behaviour names `[Authorize]`.
    behaviour: bool,
    prefix_may_change: bool,
}

fn global(world: &World<'_, '_>) -> Global {
    let mut found = Global::default();
    for file in &world.files {
        let Some(&(parsed, tree)) = world.parsed.get(file.path.as_str()) else {
            continue;
        };
        let text = parsed.text.as_str();
        if ![
            "Filters",
            "Conventions",
            "Policy",
            "Middleware",
            "Authorization",
        ]
        .iter()
        .any(|w| text.contains(w))
        {
            continue;
        }
        for node in walk(tree.root_node()) {
            match node.kind() {
                "invocation_expression" => {
                    let called = node.child_by_field_name("function");
                    let called = called.map_or("", |f| source(f, text));
                    // Only the end: a chain has all before it in its text.
                    let tail = called.rsplit('.').take(2).collect::<Vec<_>>();
                    let last = tail
                        .first()
                        .map_or("", |l| l.split('<').next().unwrap_or(l));
                    match (tail.get(1).copied(), last) {
                        (Some("Filters"), "Add" | "AddService") => {
                            found.steps.insert("global filter");
                        }
                        (Some("Conventions"), "Add") => found.prefix_may_change = true,
                        (_, "UseMiddleware") => {
                            found.steps.insert("middleware");
                        }
                        _ => {}
                    }
                }
                "assignment_expression" => {
                    let left = node.child_by_field_name("left");
                    let left = left.map_or("", |l| source(l, text));
                    if left.ends_with("FallbackPolicy") {
                        found.steps.insert("fallback policy");
                    }
                }
                _ => {}
            }
        }
    }
    let behaviour = world.all_types().any(|(_, ty)| {
        ty.bases.iter().any(|b| b.name == "IPipelineBehavior")
            && world
                .parsed
                .get(ty.path)
                .is_some_and(|(source, _)| source.text.contains("Authorize"))
    });
    found.behaviour = behaviour;
    found
}

#[allow(clippy::too_many_arguments)]
fn add(
    graph: &mut Builder,
    seen: &mut Seen,
    method: &str,
    path: &str,
    guards: &[Guard],
    handler: &str,
    changed: bool,
    not_known: &str,
) {
    let mut node = GraphNode::new(
        seen.id(&format!("{method} {path}")),
        NodeKind::Route,
        format!("{method} {path}"),
        LANGUAGE,
    );
    node.route = Some(Route {
        framework: "aspnetcore".into(),
        method: method.into(),
        path: path.into(),
        guards: guards.to_vec(),
    });
    if !not_known.is_empty() {
        node = node.fact("not_known", not_known);
    }
    if changed {
        node = node.fact("prefix", "a convention at start-up may change the path");
    }
    let id = graph.node(node);
    graph.edge(&id, handler, EdgeKind::Handles, Certainty::Exact, None);
}

pub(super) fn read(world: &World<'_, '_>, graph: &mut Builder) {
    let mut global = global(world);
    let sources: Vec<(&str, &str)> = world
        .files
        .iter()
        .filter_map(|f| world.parsed.get(f.path.as_str()))
        .map(|(source, _)| (source.path.as_str(), source.text.as_str()))
        .collect();
    let mapped = mapped::read(&sources);
    if mapped.unfollowed {
        global
            .steps
            .insert("authorization in code that was not followed");
    }
    let mediator = global.behaviour.then(|| Mediator::read(world));
    let steps = Vec::from_iter(global.steps.iter().copied()).join(", ");
    let mut seen = Seen::default();
    // The same list as the report of `convert`.
    for action in actions::list(world.files.iter().copied()) {
        let symbols: Vec<&Symbol> = world
            .all_types()
            .find(|(_, ty)| ty.symbol.is_some_and(|s| s.id == action.class.id))
            .map(|(&id, _)| world.with_bases(id))
            .unwrap_or_default()
            .iter()
            .filter_map(|t| t.symbol)
            .collect();
        let symbols = if symbols.is_empty() {
            vec![action.class]
        } else {
            symbols
        };
        let anonymous = symbols.iter().copied().chain([action.method]).any(|s| {
            attribute_list(&s.attributes)
                .iter()
                .any(|(n, _)| n == "AllowAnonymous")
        });
        let group = mapped.controllers.iter().filter(|_| !anonymous).cloned();
        let mut guards = declared(&symbols, action.method)
            .into_iter()
            .chain(group)
            .collect::<Vec<_>>();
        let span = &action.method.span;
        let text = mediator
            .as_ref()
            .and_then(|_| world.text(action.file, (span.start_byte, span.end_byte)));
        let not_known = checked(&steps, mediator.as_ref(), text, &mut guards);
        let verb = format!("{:?}", action.verb).to_uppercase();
        for path in addresses(&action.template) {
            add(
                graph,
                &mut seen,
                &verb,
                &path,
                &guards,
                &function_id(&action.method.id),
                global.prefix_may_change,
                &not_known,
            );
        }
    }
    minimal(world, graph, &mut seen, &mapped, &steps, mediator.as_ref());
}

/// What the mediator behaviour can refuse, and who else sends.
struct Mediator<'a> {
    /// Project types by name: whether one carries `[Authorize]`.
    types: BTreeMap<&'a str, bool>,
    /// Methods of the project whose body sends a request.
    senders: BTreeSet<&'a str>,
}

const SENDS: &[&str] = &[".Send(", ".CreateStream("];

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word that ends `text`.
fn last_word(text: &str) -> &str {
    let text = text.trim_end();
    &text[text.trim_end_matches(word).len()..]
}

fn first_word(text: &str) -> &str {
    let text = text.trim_start();
    &text[..text.len() - text.trim_start_matches(word).len()]
}

impl<'a> Mediator<'a> {
    fn read(world: &World<'a, '_>) -> Self {
        let mut types = BTreeMap::new();
        let mut senders = BTreeSet::new();
        for file in &world.files {
            for symbol in &file.symbols {
                let span = (symbol.span.start_byte, symbol.span.end_byte);
                let marked = attribute_list(&symbol.attributes)
                    .iter()
                    .any(|(n, _)| n == "Authorize");
                if matches!(symbol.kind, SymbolKind::Class | SymbolKind::Record) {
                    *types.entry(symbol.name.as_str()).or_default() |= marked;
                } else if symbol.kind == SymbolKind::Method
                    && world
                        .text(&file.path, span)
                        .is_some_and(|t| SENDS.iter().any(|s| t.contains(s)))
                {
                    senders.insert(symbol.name.as_str());
                }
            }
        }
        Self { types, senders }
    }

    /// The type of what is sent by `argument` in the handler `text`.
    fn sent<'t>(&self, text: &'t str, argument: &'t str) -> Option<&'t str> {
        let named = |t: &&str| self.types.contains_key(*t);
        if let Some(made) = argument.trim_start().strip_prefix("new ") {
            return Some(first_word(made)).filter(named);
        }
        let name = first_word(argument);
        if name.is_empty() {
            return None;
        }
        text.match_indices(name)
            .filter(|(at, _)| {
                !text[..*at].ends_with(word) && !text[at + name.len()..].starts_with(word)
            })
            .find_map(|(at, _)| {
                let after = text[at + name.len()..].trim_start();
                let made = after
                    .strip_prefix('=')
                    .and_then(|a| a.trim_start().strip_prefix("new "));
                made.map(first_word)
                    .filter(named)
                    .or_else(|| Some(last_word(&text[..at])).filter(named))
            })
    }

    /// Adds the checks of what the handler sends; `false` if that is not known.
    fn checks(&self, text: &str, guards: &mut Vec<Guard>) -> bool {
        let mut known = true;
        let mut sends = false;
        for call in SENDS {
            for (at, _) in text.match_indices(call) {
                sends = true;
                match self.sent(text, &text[at + call.len()..]) {
                    Some(name) if self.types[name] => guards.push(Guard {
                        name: format!("[Authorize] on {name}, checked by a mediator behaviour"),
                        known: true,
                    }),
                    Some(_) => {}
                    None => known = false,
                }
            }
        }
        // It hands the sender on, or calls code that sends.
        let handed = !sends && ["ISender", "IMediator"].iter().any(|t| text.contains(t));
        let through = self
            .senders
            .iter()
            .any(|name| *name != "Send" && text.contains(&format!(".{name}(")));
        known && !handed && !through
    }
}

/// Why it is not known whether the route is checked by more than `guards`;
/// empty if nothing is left untold.
fn checked(
    steps: &str,
    mediator: Option<&Mediator<'_>>,
    text: Option<&str>,
    guards: &mut Vec<Guard>,
) -> String {
    let mut why = Vec::new();
    if !steps.is_empty() {
        why.push(format!(
            "{steps}: runs before it, and what it refuses was not read"
        ));
    }
    if let Some(mediator) = mediator
        && !text.is_some_and(|text| mediator.checks(text, guards))
    {
        why.push("what it sends to the mediator was not read".to_owned());
    }
    why.join("; ")
}

/// `[Authorize]` of the class and the action; `[AllowAnonymous]` removes them.
fn declared(classes: &[&Symbol], action: &Symbol) -> Vec<Guard> {
    let mut guards = Vec::new();
    for symbol in classes.iter().copied().chain([action]) {
        for (name, arguments) in attribute_list(&symbol.attributes) {
            if name == "AllowAnonymous" {
                return Vec::new();
            }
            if name == "Authorize" {
                // The names of the settings given, not their values.
                let set: Vec<&str> = arguments.iter().filter_map(|a| a.name.as_deref()).collect();
                let name = if set.is_empty() {
                    "Authorize".to_owned()
                } else {
                    format!("Authorize({})", set.join(", "))
                };
                guards.push(Guard { name, known: true });
            }
        }
    }
    guards
}

/// The routes of the mappings and the route sets the framework adds.
/// Routes already drawn, by name: the same verb and address twice is two routes.
#[derive(Default)]
struct Seen(BTreeMap<String, usize>);

impl Seen {
    fn id(&mut self, name: &str) -> String {
        let n = self.0.entry(name.to_owned()).or_default();
        *n += 1;
        match *n {
            1 => format!("route:{name}"),
            n => format!("route:{name} #{n}"),
        }
    }
}

fn minimal(
    world: &World<'_, '_>,
    graph: &mut Builder,
    seen: &mut Seen,
    mapped: &Mapped,
    steps: &str,
    mediator: Option<&Mediator<'_>>,
) {
    let symbol = |path: &str, found: &dyn Fn(&Symbol) -> bool| {
        let file = world.files.iter().find(|f| f.path == path)?;
        file.symbols.iter().find(|s| found(s))
    };
    for route in &mapped.routes {
        let name = format!("{} {}", route.verb, route.path);
        let id = match route.unknown {
            None => seen.id(&name),
            Some(_) => seen.id(&format!("{name} ({}:{})", route.file, route.line)),
        };
        let mut node = GraphNode::new(id, NodeKind::Route, name.clone(), LANGUAGE)
            .at(&route.file, route.line)
            .fact("handler", &route.handler);
        let mut guards = route.guards.clone();
        let at = match &route.handler_at {
            Some((file, start)) => symbol(file, &|s| {
                s.span.start_byte == *start
                    && matches!(s.kind, SymbolKind::Method | SymbolKind::Function)
            })
            .map(|s| (file.as_str(), (s.span.start_byte, s.span.end_byte))),
            // A lambda is in the mapping; a named handler that is not found is
            // not read.
            None => route
                .handler
                .contains("=>")
                .then_some((route.file.as_str(), route.call))
                .or_else(|| route.lambda.then_some((route.file.as_str(), route.call))),
        };
        let text = at.and_then(|(file, span)| world.text(file, span));
        let not_known = checked(steps, mediator, text, &mut guards);
        node.route = Some(Route {
            framework: "aspnetcore".into(),
            method: route.verb.clone(),
            path: route.path.clone(),
            guards,
        });
        if !not_known.is_empty() {
            node = node.fact("not_known", not_known);
        }
        if route.conditional {
            node = node.fact("conditional", "only in some builds or cases");
        }
        if let Some(why) = &route.unknown {
            node = node.fact("unread", why);
            let told = GraphNode::new(
                format!("unread:{}:{}:{name}", route.file, route.line),
                NodeKind::Unknown,
                format!("route {name}"),
                LANGUAGE,
            )
            .at(&route.file, route.line)
            .fact("reason", format!("this route could not be read: {why}"));
            graph.node(told);
        }
        let id = graph.node(node);
        let handler = match &route.handler_at {
            Some((file, start)) => symbol(file, &|s| {
                s.span.start_byte == *start
                    && matches!(s.kind, SymbolKind::Method | SymbolKind::Function)
            }),
            None => symbol(&route.file, &|s| {
                s.kind == SymbolKind::Endpoint && (s.span.start_byte, s.span.end_byte) == route.call
            }),
        };
        if let Some(handler) = handler {
            graph.edge(
                &id,
                &function_id(&handler.id),
                EdgeKind::Handles,
                Certainty::Exact,
                None,
            );
        }
    }
    for added in &mapped.framework {
        let node = GraphNode::new(
            format!("unread:{}:{}:{}", added.file, added.line, added.what),
            NodeKind::Unknown,
            format!("{} at {}", added.what, added.path),
            LANGUAGE,
        )
        .at(&added.file, added.line)
        .fact(
            "reason",
            "routes added by the framework: found, not converted",
        );
        graph.node(node);
    }
}
