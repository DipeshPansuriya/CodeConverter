//! The web routes of the actions of controllers: the one list that `analyze`
//! draws and `convert` reports, so the two count the same.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{FileIndex, Symbol, SymbolId, SymbolKind};

use super::rules::types::{attribute_names, has};
use super::rules::{AROUND, join, prefix, template};
use crate::rustgen::Verb;

const VERBS: &[(&str, Verb)] = &[
    ("HttpGet", Verb::Get),
    ("HttpPost", Verb::Post),
    ("HttpPut", Verb::Put),
    ("HttpDelete", Verb::Delete),
    ("HttpPatch", Verb::Patch),
    ("HttpHead", Verb::Head),
    ("HttpOptions", Verb::Options),
];

/// One verb on one address of one action of a controller that can be made.
pub(super) struct Action<'a> {
    pub(super) class: &'a Symbol,
    pub(super) method: &'a Symbol,
    /// The file of the method, which may be in a base of the class.
    pub(super) file: &'a str,
    pub(super) verb: Verb,
    /// As written, with `[controller]` and `[action]` replaced and no leading `/`.
    pub(super) template: String,
}

fn last(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name).trim()
}

/// The class and its bases in the project, the class first.
fn chain<'a>(classes: &Classes<'a>, class: &'a Symbol) -> Vec<&'a Symbol> {
    let mut found = vec![class];
    let mut at = 0;
    while at < found.len() && found.len() < 16 {
        for base in &found[at].bases {
            if let Some([(_, one)]) = classes.get(last(base)).map(Vec::as_slice)
                && !found.iter().any(|f| f.id == one.id)
            {
                found.push(one);
            }
        }
        at += 1;
    }
    found
}

/// Classes of the project by short name, each with its file.
type Classes<'a> = BTreeMap<&'a str, Vec<(&'a str, &'a Symbol)>>;

fn classes<'a>(files: &[&'a FileIndex]) -> Classes<'a> {
    let mut classes = Classes::new();
    for file in files {
        for symbol in &file.symbols {
            if symbol.kind == SymbolKind::Class {
                let same = classes.entry(&symbol.name).or_default();
                same.push((&file.path, symbol));
            }
        }
    }
    classes
}

/// The declarations of one class: its parts if it is `partial`.
fn parts<'a>(classes: &Classes<'a>, class: &'a Symbol) -> Vec<&'a Symbol> {
    if !has(class, "partial") || class.parent.is_some() {
        return vec![class];
    }
    let same = classes.get(class.name.as_str()).into_iter().flatten();
    same.map(|&(_, s)| s)
        .filter(|s| s.parent.is_none() && s.namespace == class.namespace && has(s, "partial"))
        .collect()
}

fn attributed(symbol: &Symbol, name: &str) -> bool {
    attribute_names(&symbol.attributes)
        .iter()
        .any(|a| a == name)
}

/// Whether the class or anything that may be a base of it has the attribute:
/// every class of a base's name counts, since which one is meant is not sure.
fn inherits(classes: &Classes<'_>, parts: &[&Symbol], name: &str) -> bool {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut open: Vec<&Symbol> = parts.to_vec();
    while let Some(symbol) = open.pop() {
        if attributed(symbol, name) {
            return true;
        }
        for base in &symbol.bases {
            if let Some((short, found)) = classes.get_key_value(last(base))
                && seen.insert(short)
            {
                open.extend(found.iter().map(|&(_, s)| s));
            }
        }
    }
    false
}

/// Whether the class reads as a controller: by name, attribute or base.
fn controller(classes: &Classes<'_>, parts: &[&Symbol]) -> bool {
    let based = |s: &&Symbol| {
        let mut bases = s.bases.iter().map(|b| last(b));
        bases.any(|b| b == "Controller" || b == "ControllerBase")
    };
    parts.iter().any(|s| s.name.ends_with("Controller"))
        || inherits(classes, parts, "ApiController")
        || parts.iter().any(|s| chain(classes, s).iter().any(based))
}

/// Why ASP.NET does not take the class as a controller: it takes a public, top
/// level class that is not abstract, generic or marked `[NonController]`.
fn not_discovered(classes: &Classes<'_>, parts: &[&Symbol]) -> Option<&'static str> {
    let any = |modifier: &str| parts.iter().any(|s| has(s, modifier));
    if parts.iter().any(|s| s.parent.is_some()) {
        Some("it is nested in another type")
    } else if !any("public") {
        Some("it is not public")
    } else if any("static") {
        Some("it is static")
    } else if any("abstract") {
        Some("it is abstract")
    } else if parts.iter().any(|s| !s.type_params.is_empty()) {
        Some("it is generic")
    } else if inherits(classes, parts, "NonController") {
        Some("it or a base of it has [NonController]")
    } else {
        None
    }
}

/// A class that reads as a controller and that ASP.NET does not serve.
pub(super) struct Hidden<'a> {
    pub(super) class: &'a Symbol,
    pub(super) file: &'a str,
    pub(super) why: &'static str,
}

/// Each such class once; an abstract base of other classes is not one of them,
/// as its actions are served through those.
pub(super) fn hidden<'a>(files: impl IntoIterator<Item = &'a FileIndex>) -> Vec<Hidden<'a>> {
    let files: Vec<&FileIndex> = files.into_iter().collect();
    let classes = classes(&files);
    let bases: BTreeSet<&str> = classes
        .values()
        .flatten()
        .flat_map(|(_, s)| s.bases.iter().map(|b| last(b)))
        .collect();
    let mut seen: BTreeSet<(&str, &str, Option<&SymbolId>)> = BTreeSet::new();
    let mut found = Vec::new();
    for &(file, class) in classes.values().flatten() {
        let key = (&*class.namespace, &*class.name, class.parent.as_ref());
        let parts = parts(&classes, class);
        if !seen.insert(key) || !controller(&classes, &parts) {
            continue;
        }
        let base = bases.contains(class.name.as_str());
        match not_discovered(&classes, &parts) {
            Some("it is abstract") if base => {}
            Some(why) => found.push(Hidden { class, file, why }),
            None => {}
        }
    }
    found
}

/// Whether ASP.NET leaves the method out: not public, static, generic, a method
/// of `object` overridden, or the `Dispose` of `IDisposable`.
fn no_action(chain: &[&Symbol], method: &Symbol) -> bool {
    let params: Vec<&str> = method.params.iter().map(|p| p.type_name.as_str()).collect();
    let of_object = has(method, "override")
        && match (method.name.as_str(), params.as_slice()) {
            ("ToString" | "GetHashCode", []) => true,
            ("Equals", [one]) => {
                matches!(last(one.trim_end_matches('?')), "object" | "Object")
            }
            _ => false,
        };
    // Any base but `ControllerBase` may be or bring `IDisposable`.
    let dispose = method.name == "Dispose"
        && params.is_empty()
        && chain
            .iter()
            .any(|s| s.bases.iter().any(|b| last(b) != "ControllerBase"));
    !has(method, "public")
        || has(method, "static")
        || !method.type_params.is_empty()
        || of_object
        || dispose
}

fn signature(method: &Symbol) -> (&str, Vec<&str>) {
    let params = method.params.iter().map(|p| p.type_name.as_str());
    (method.name.as_str(), params.collect())
}

fn routed(method: &Symbol) -> bool {
    let names = attribute_names(&method.attributes);
    names
        .iter()
        .any(|a| a == "Route" || a == "AcceptVerbs" || VERBS.iter().any(|v| v.0 == a))
}

/// Each verb of a method with the template written for it.
fn verbs(method: &Symbol) -> Vec<(Verb, Option<String>)> {
    let mut actions: Vec<(Verb, Option<String>)> = Vec::new();
    for (attribute, verb) in VERBS {
        actions.extend(
            template(&method.attributes, attribute)
                .into_iter()
                .map(|t| (*verb, t)),
        );
    }
    let own: Vec<Option<String>> = template(&method.attributes, "Route");
    // ASP.NET then has both kinds of route, with other verbs each.
    let mixed = !own.is_empty() && actions.iter().any(|(_, t)| t.is_some());
    if actions.is_empty() {
        actions.extend(own.iter().map(|t| (Verb::Any, t.clone())));
    } else {
        // A verb without a template takes every `[Route]` of the action.
        actions = actions
            .into_iter()
            .flat_map(|(verb, t)| match t {
                None if !own.is_empty() => own.iter().map(|o| (verb, o.clone())).collect(),
                Some(t) if mixed => std::iter::once(Some(t))
                    .chain(own.iter().cloned())
                    .map(|t| (verb, t))
                    .collect(),
                t => vec![(verb, t)],
            })
            .collect();
    }
    if actions.is_empty() {
        actions.push((Verb::Any, None));
    }
    actions
}

pub(super) fn list<'a>(files: impl IntoIterator<Item = &'a FileIndex>) -> Vec<Action<'a>> {
    let files: Vec<&FileIndex> = files.into_iter().collect();
    let classes = classes(&files);
    // A convention of the program that stands before every controller route.
    let around = files.iter().find_map(|f| f.settings.get(AROUND));
    let start = around.and_then(|text| prefix(text));
    let mut members: BTreeMap<&str, Vec<(&str, &Symbol)>> = BTreeMap::new();
    for file in &files {
        for symbol in &file.symbols {
            if let (SymbolKind::Method, Some(parent)) = (symbol.kind, &symbol.parent) {
                members
                    .entry(&parent.0)
                    .or_default()
                    .push((&file.path, symbol));
            }
        }
    }
    let mut found = Vec::new();
    for &(_, class) in classes.values().flatten() {
        let whole = parts(&classes, class);
        if !controller(&classes, &whole) || not_discovered(&classes, &whole).is_some() {
            continue;
        }
        let chain = chain(&classes, class);
        // `[NonAction]` is inherited, so it counts on every declaration.
        let not_actions: BTreeSet<(&str, Vec<&str>)> = chain
            .iter()
            .flat_map(|part| members.get(part.id.0.as_str()).into_iter().flatten())
            .filter(|(_, m)| attributed(m, "NonAction"))
            .map(|(_, m)| signature(m))
            .collect();
        let mut prefixes: Vec<String> = chain
            .iter()
            .map(|s| template(&s.attributes, "Route"))
            .find(|found| !found.is_empty())
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        if let Some(start) = &start {
            if prefixes.is_empty() {
                prefixes.push(start.clone());
            } else {
                for own in &mut prefixes {
                    *own = join(start, own);
                }
            }
        }
        let short = class.name.strip_suffix("Controller").unwrap_or(&class.name);
        let mut seen: BTreeSet<(&str, Vec<&str>)> = BTreeSet::new();
        let mut written: BTreeSet<(&str, String, String)> = BTreeSet::new();
        for part in &chain {
            for &(file, method) in members.get(part.id.0.as_str()).into_iter().flatten() {
                conv_core::stop::point();
                let signature = signature(method);
                if no_action(&chain, method) || not_actions.contains(&signature) {
                    continue;
                }
                // An override with no route of its own keeps that of its base.
                if seen.contains(&signature) || (has(method, "override") && !routed(method)) {
                    continue;
                }
                seen.insert(signature);
                for (verb, action) in verbs(method) {
                    let mut templates: Vec<String> = prefixes
                        .iter()
                        .map(|p| join(p, action.as_deref().unwrap_or("")))
                        .collect();
                    // Without a route of its own the action is not reachable.
                    if templates.is_empty() {
                        templates.extend(action.iter().map(|a| join("", a)));
                    }
                    for template in templates {
                        let template = template
                            .replace("[controller]", short)
                            .replace("[action]", &method.name)
                            .trim_matches('/')
                            .to_owned();
                        let key = (method.id.0.as_str(), format!("{verb:?}"), template.clone());
                        if written.insert(key) {
                            found.push(Action {
                                class,
                                method,
                                file,
                                verb,
                                template,
                            });
                        }
                    }
                }
            }
        }
    }
    found
}
