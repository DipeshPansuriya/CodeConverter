//! The FastAPI reader of the project graph: files, functions, apps and
//! routers, routes, dependencies and calls. A link is exact (declared),
//! inferred (with its reason) or unknown; what can be two things is not picked.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::graph::{Builder, Certainty, EdgeKind, Graph, Guard, Node, NodeKind, Route};
use conv_core::model::{Outcome, Project, SourceFile};
use tree_sitter::Node as Syntax;

use super::data::Data;
use super::detect;
use super::index::{self, Index, LANGUAGE, Value, arguments, bare, children, own};

/// Most ways one router can be reached.
const CHAINS: usize = 64;
const VERBS: [&str; 8] = [
    "get", "put", "post", "delete", "patch", "options", "head", "trace",
];

/// The graph of the Python sources of the folder.
pub fn analyze(project: &Project) -> Outcome<Graph> {
    let (paths, _) = detect::sources(project);
    let wanted: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    let mut files: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| wanted.contains(f.path.as_str()))
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let parsed = index::parse(&files);
    let index = Index::new(&parsed);
    let mut reader = Reader::new(&index);
    reader.declare();
    let data = Data::read(project, &index, &mut reader.graph);
    reader.web();
    reader.bodies(&data);
    data.finish(project, &index, &mut reader.graph);
    Outcome {
        value: reader.graph.finish(),
        diagnostics: Vec::new(),
    }
}

pub(super) fn line(node: Syntax<'_>) -> u32 {
    u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX)
}

/// A node for what could not be told, with the reason.
pub(super) fn unknown(
    graph: &mut Builder,
    from: Option<&str>,
    name: &str,
    reason: &str,
    at: (&str, u32),
) {
    let name: String = name.chars().take(80).collect();
    let id = graph.node(
        Node::new(
            format!("u:{}:{}:{name}", at.0, at.1),
            NodeKind::Unknown,
            name,
            LANGUAGE,
        )
        .at(at.0, at.1)
        .fact("reason", reason),
    );
    if let Some(from) = from {
        graph.edge(from, &id, EdgeKind::Calls, Certainty::Unknown, Some(reason));
    }
}

/// What a `Depends` names.
#[derive(Clone)]
enum Needed {
    Function(usize),
    /// Something installed, by its short name.
    External(String),
    /// Not resolved: what is written, why, and where.
    Unknown(String, &'static str, usize, u32),
}

#[derive(Clone, Default)]
struct Router {
    app: bool,
    prefix: String,
    changeable: bool,
    needs: Vec<Needed>,
}

type Key = (usize, usize);

struct Include {
    parent: Option<Key>,
    child: Key,
    prefix: String,
    changeable: bool,
    conditional: bool,
    needs: Vec<Needed>,
}

#[derive(Clone, Default)]
struct Chain {
    prefix: String,
    changeable: bool,
    conditional: bool,
    needs: Vec<Needed>,
}

struct Registration<'a> {
    router: Key,
    method: String,
    path: Option<String>,
    changeable: bool,
    conditional: bool,
    handler: Option<usize>,
    needs: Vec<Needed>,
    scope: usize,
    at: Syntax<'a>,
}

/// One registered route with every chain resolved, for the converter.
pub(super) struct Found<'a> {
    pub method: String,
    pub path: String,
    /// A setting may change the path, or it is registered only in some cases.
    pub varies: bool,
    /// It is registered only in some cases.
    pub conditional: bool,
    pub handler: Option<usize>,
    /// Dependencies put on it by routers, includes and the registration.
    pub listed: usize,
    pub scope: usize,
    /// The decorator or the call that registers it.
    pub at: Syntax<'a>,
}

/// Every route of the project, for the converter.
pub(super) fn route_table<'a>(index: &Index<'a>) -> Vec<Found<'a>> {
    let mut reader = Reader::new(index);
    reader.declare();
    reader.web();
    reader.found
}

pub(super) struct Reader<'i, 'a> {
    found: Vec<Found<'a>>,
    index: &'i Index<'a>,
    graph: Builder,
    /// Node id of each function.
    ids: Vec<String>,
}

impl<'i, 'a> Reader<'i, 'a> {
    fn new(index: &'i Index<'a>) -> Self {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let ids = index
            .functions
            .iter()
            .map(|f| {
                let id = format!("f:{}.{}", index.modules[f.module].name, f.qualified);
                let n = seen.entry(id.clone()).or_default();
                *n += 1;
                if *n == 1 { id } else { format!("{id}#{n}") }
            })
            .collect();
        Self {
            found: Vec::new(),
            index,
            graph: Builder::default(),
            ids,
        }
    }

    fn path(&self, module: usize) -> &'a str {
        &self.index.modules[module].file.path
    }

    fn scope_path(&self, scope: usize) -> &'a str {
        self.path(self.index.scopes[scope].module)
    }

    fn declare(&mut self) {
        let index = self.index;
        for module in &index.modules {
            let path = &module.file.path;
            let name = path.rsplit('/').next().unwrap_or(path);
            let file = self.graph.node(
                Node::new(format!("file:{path}"), NodeKind::File, name, LANGUAGE).at(path, 1),
            );
            let space = self.graph.node(Node::new(
                format!("ns:{}", module.name),
                NodeKind::Module,
                module.name.clone(),
                LANGUAGE,
            ));
            self.graph
                .edge(&space, &file, EdgeKind::Contains, Certainty::Exact, None);
            if module.root.has_error() {
                unknown(
                    &mut self.graph,
                    None,
                    &format!("syntax in {path}"),
                    "syntax errors: parts of this file are not read",
                    (path, 1),
                );
            }
        }
        // Imports between modules of the project.
        for module in &index.modules {
            for node in own(module.root) {
                if !matches!(node.kind(), "import_statement" | "import_from_statement") {
                    continue;
                }
                let names: Vec<Syntax<'a>> = node
                    .children_by_field_name("name", &mut node.walk())
                    .collect();
                for name in names {
                    let name = name.child_by_field_name("alias").unwrap_or(name);
                    let bound = index.source(module.scope, name);
                    let bound = bound.split('.').next().unwrap_or(bound);
                    let target = match index.lookup(module.scope, bound, 1) {
                        Value::Module(m) => m,
                        Value::Function(f) => index.functions[f].module,
                        Value::Class(c) => index.classes[c].module,
                        _ => continue,
                    };
                    let from = format!("file:{}", module.file.path);
                    let to = format!("ns:{}", index.modules[target].name);
                    self.graph
                        .edge(&from, &to, EdgeKind::Imports, Certainty::Exact, None);
                }
            }
        }
        for class in &index.classes {
            let module = &index.modules[class.module];
            let mut node = Node::new(
                format!("t:{}.{}", module.name, class.qualified),
                NodeKind::Type,
                class.name,
                LANGUAGE,
            )
            .at(&module.file.path, class.line)
            .inside(&module.name);
            let lineage = class.bases.iter().map(|b| {
                let text = index.source(class.outer, *b);
                text.split('[').next().unwrap_or(text).to_owned()
            });
            let bases: Vec<String> = lineage.collect();
            if !bases.is_empty() {
                node = node.fact("bases", bases.join(", "));
            }
            let at = index.classes.iter().position(|c| std::ptr::eq(c, class));
            if let Some(at) = at {
                if index.inherits(at, &["BaseSettings"]) {
                    node = node.fact("model", "settings");
                } else if index.inherits(at, &["BaseModel", "SQLModel"]) {
                    node = node.fact("model", "pydantic");
                }
            }
            let id = self.graph.node(node);
            self.graph.edge(
                &format!("ns:{}", module.name),
                &id,
                EdgeKind::Contains,
                Certainty::Exact,
                None,
            );
        }
        for (at, f) in index.functions.iter().enumerate() {
            let module = &index.modules[f.module];
            let statements = own(f.body)
                .iter()
                .filter(|n| n.kind().ends_with("_statement"))
                .count();
            let mut node = Node::new(&self.ids[at], NodeKind::Function, &f.qualified, LANGUAGE)
                .at(&module.file.path, f.line)
                .inside(&module.name)
                .fact("statements", statements.to_string());
            if f.asynchronous {
                node = node.fact("async", "yes");
            }
            if own(f.body).iter().any(|n| n.kind() == "yield") {
                node = node.fact("yields", "yes");
            }
            self.graph.node(node);
        }
    }

    /// The call behind `Depends(...)` or `Security(...)`.
    fn depends(&self, scope: usize, node: Syntax<'a>) -> bool {
        let node = bare(node);
        node.kind() == "call"
            && node.child_by_field_name("function").is_some_and(|f| {
                matches!(self.index.eval(scope, f, 1), Value::External(d)
                    if d.starts_with("fastapi.")
                        && matches!(d.rsplit('.').next(), Some("Depends" | "Security")))
            })
    }

    /// What one `Depends` call asks for; `of` is the annotated type beside it.
    fn needed(&self, scope: usize, call: Syntax<'a>, of: Option<(usize, Syntax<'a>)>) -> Needed {
        let index = self.index;
        let call = bare(call);
        let (plain, named) = arguments(call, index.text(index.scopes[scope].module));
        let written = plain.first().or_else(|| named.get("dependency")).copied();
        let value = match (written, of) {
            (Some(written), _) => index.eval(scope, written, 1),
            (None, Some((scope, annotation))) => match index.typed(scope, annotation, 1) {
                Value::Instance(c, _) => Value::Class(c),
                other => other,
            },
            (None, None) => Value::Unknown,
        };
        let text = written
            .or(of.map(|o| o.1))
            .map_or("Depends()", |w| index.source(scope, w));
        let not =
            |why| Needed::Unknown(text.to_owned(), why, index.scopes[scope].module, line(call));
        let short = |d: &str| Needed::External(d.rsplit('.').next().unwrap_or(d).to_owned());
        match value {
            Value::Function(f) => Needed::Function(f),
            Value::Class(c) => index.method(c, "__init__").map_or_else(
                || Needed::External(index.classes[c].name.to_owned()),
                Needed::Function,
            ),
            Value::Instance(c, _) => index.method(c, "__call__").map_or_else(
                || not("the dependency object has no __call__ in this project"),
                Needed::Function,
            ),
            Value::Made(d) | Value::External(d) if !d.starts_with("builtins.") => short(&d),
            _ => not("the dependency is chosen at run time and cannot be told apart"),
        }
    }

    /// The dependencies the parameters of a function declare.
    fn of_parameters(&self, function: usize) -> Vec<Needed> {
        let index = self.index;
        let f = &index.functions[function];
        let mut found = Vec::new();
        for p in &f.parameters {
            let annotated = p.annotation.and_then(|a| index.annotated(f.outer, a));
            if let Some(default) = p.default
                && self.depends(f.outer, default)
            {
                let of = match &annotated {
                    Some((scope, args)) => args.first().map(|a| (*scope, *a)),
                    None => p.annotation.map(|a| (f.outer, a)),
                };
                found.push(self.needed(f.outer, default, of));
            } else if let Some((scope, args)) = annotated {
                for extra in args.iter().skip(1) {
                    if self.depends(scope, *extra) {
                        found.push(self.needed(scope, *extra, args.first().map(|a| (scope, *a))));
                    }
                }
            }
        }
        found
    }

    /// `dependencies=[Depends(a), ...]`.
    fn listed(&self, scope: usize, list: Option<&Syntax<'a>>) -> Vec<Needed> {
        let Some(list) = list else { return Vec::new() };
        let index = self.index;
        let (scope, list) = index.alias(scope, *list).unwrap_or((scope, *list));
        if !matches!(list.kind(), "list" | "tuple") {
            return vec![Needed::Unknown(
                index.source(scope, list).to_owned(),
                "the list of dependencies is made at run time",
                index.scopes[scope].module,
                line(list),
            )];
        }
        children(list)
            .into_iter()
            .filter(|c| self.depends(scope, *c))
            .map(|c| self.needed(scope, c, None))
            .collect()
    }

    /// The provider node and the call that FastAPI makes before `from`.
    fn link(&mut self, from: &str, needed: &Needed) {
        match needed {
            Needed::Function(f) => {
                let to = self.ids[*f].clone();
                self.graph
                    .edge(from, &to, EdgeKind::Calls, Certainty::Exact, None);
                let name = self.index.functions[*f].qualified.clone();
                let provider = self.provider(&format!("dep:{to}"), &name, "for each request");
                self.graph.edge(
                    &provider,
                    &to,
                    EdgeKind::ImplementedBy,
                    Certainty::Exact,
                    None,
                );
                self.graph.edge(
                    &provider,
                    from,
                    EdgeKind::InjectedInto,
                    Certainty::Exact,
                    None,
                );
            }
            Needed::External(name) => {
                let provider = self.provider(&format!("dep:{name}"), name, "for each request");
                self.graph.edge(
                    &provider,
                    from,
                    EdgeKind::InjectedInto,
                    Certainty::Exact,
                    None,
                );
            }
            Needed::Unknown(text, why, module, at) => {
                let path = self.path(*module);
                unknown(&mut self.graph, Some(from), text, why, (path, *at));
            }
        }
    }

    fn provider(&mut self, id: &str, name: &str, lifetime: &str) -> String {
        self.graph
            .node(Node::new(id, NodeKind::Provider, name, LANGUAGE).fact("lifetime", lifetime))
    }

    /// A dependency that can turn a request away.
    fn rejects(&self, function: usize) -> bool {
        let index = self.index;
        let f = &index.functions[function];
        let body = index.source(f.scope, f.body);
        body.contains("HTTPException")
            && ["401", "403", "UNAUTHORIZED", "FORBIDDEN"]
                .iter()
                .any(|s| body.contains(s))
    }

    /// What is checked on a route: the listed dependencies, and those of the
    /// chain that can turn a request away.
    fn guards(&self, handler: Option<usize>, listed: &[Needed]) -> Vec<Guard> {
        let mut guards: BTreeMap<String, bool> = BTreeMap::new();
        let mut work: Vec<(Needed, bool)> = listed.iter().map(|n| (n.clone(), true)).collect();
        if let Some(handler) = handler {
            work.extend(self.of_parameters(handler).into_iter().map(|n| (n, false)));
        }
        let mut seen = BTreeSet::new();
        while let Some((needed, direct)) = work.pop() {
            match needed {
                Needed::Function(f) => {
                    if direct || self.rejects(f) {
                        guards.insert(self.index.functions[f].qualified.clone(), true);
                    }
                    if seen.insert(f) {
                        work.extend(self.of_parameters(f).into_iter().map(|n| (n, false)));
                    }
                }
                Needed::External(name) => {
                    if direct || name.contains("OAuth") || name.contains("HTTP") {
                        guards.insert(name, true);
                    }
                }
                Needed::Unknown(text, ..) => {
                    guards.insert(format!("not read: {text}"), false);
                }
            }
        }
        guards
            .into_iter()
            .map(|(name, known)| Guard { name, known })
            .collect()
    }

    /// The prefix written at `prefix=`; `{?}` for one that cannot be told.
    fn prefix(&self, scope: usize, written: Option<&Syntax<'a>>) -> (String, bool) {
        match written {
            None => (String::new(), false),
            Some(node) => self
                .index
                .string(scope, *node, 1)
                .unwrap_or_else(|| ("{?}".into(), false)),
        }
    }

    /// Apps, routers, includes, routes, middleware, handlers, start-up.
    fn web(&mut self) {
        let index = self.index;
        for (at, _) in index.functions.iter().enumerate() {
            let id = self.ids[at].clone();
            for needed in self.of_parameters(at) {
                self.link(&id, &needed);
            }
        }
        let mut routers: BTreeMap<Key, Router> = BTreeMap::new();
        for (key, (app, call, scope)) in &index.routers {
            let (_, named) = arguments(*call, index.text(key.0));
            let (prefix, changeable) = self.prefix(*scope, named.get("prefix"));
            routers.insert(
                *key,
                Router {
                    app: *app,
                    prefix,
                    changeable,
                    needs: self.listed(*scope, named.get("dependencies")),
                },
            );
            if let Some(hook) = named.get("lifespan") {
                self.job("start-up", *scope, *hook);
            }
            for (event, keyword) in [("start-up", "on_startup"), ("shutdown", "on_shutdown")] {
                for hook in named.get(keyword).map(|l| children(*l)).unwrap_or_default() {
                    self.job(event, *scope, hook);
                }
            }
        }
        let mut includes = Vec::new();
        let mut registered = Vec::new();
        for (module, m) in index.modules.iter().enumerate() {
            let mut work = vec![m.root];
            while let Some(node) = work.pop() {
                conv_core::stop::point();
                work.extend(children(node).into_iter().rev());
                if node.kind() == "decorated_definition" {
                    self.decorated(module, node, &mut registered);
                } else if node.kind() == "call" {
                    self.registering(module, node, &mut includes, &mut registered);
                }
            }
        }
        self.routes(&routers, &includes, registered);
    }

    /// The scope a node of a module stands in.
    fn scope_of(&self, module: usize, node: Syntax<'_>) -> usize {
        let mut at = node.parent();
        while let Some(parent) = at {
            if parent.kind() == "function_definition"
                && let Some(body) = parent.child_by_field_name("body")
                && body.start_byte() <= node.start_byte()
                && let Some(f) = self
                    .index
                    .functions
                    .iter()
                    .find(|f| f.module == module && f.body.id() == body.id())
            {
                return f.scope;
            }
            at = parent.parent();
        }
        self.index.modules[module].scope
    }

    fn decorated(
        &mut self,
        module: usize,
        node: Syntax<'a>,
        registered: &mut Vec<Registration<'a>>,
    ) {
        let index = self.index;
        let Some(body) = node
            .child_by_field_name("definition")
            .and_then(|d| d.child_by_field_name("body"))
        else {
            return;
        };
        let Some(handler) = index
            .functions
            .iter()
            .position(|f| f.module == module && f.body.id() == body.id())
        else {
            return;
        };
        let scope = index.functions[handler].outer;
        for decorator in index.functions[handler].decorators.clone() {
            if decorator.kind() != "call" {
                continue;
            }
            let Some(function) = decorator.child_by_field_name("function") else {
                continue;
            };
            let (Some(object), Some(name)) = (
                function.child_by_field_name("object"),
                function.child_by_field_name("attribute"),
            ) else {
                continue;
            };
            let Value::Router(m, start) = index.eval(scope, object, 1) else {
                continue;
            };
            let name = index.source(scope, name);
            let (plain, named) = arguments(decorator, index.text(module));
            let first = plain.first().or_else(|| named.get("path")).copied();
            match name {
                "middleware" => {
                    let provider = self.provider(
                        &format!("mw:{}", self.ids[handler]),
                        &format!("middleware: {}", index.functions[handler].name),
                        "every request",
                    );
                    let to = self.ids[handler].clone();
                    self.graph.edge(
                        &provider,
                        &to,
                        EdgeKind::ImplementedBy,
                        Certainty::Exact,
                        None,
                    );
                }
                "exception_handler" => {
                    let what = first.map_or("?", |n| index.source(scope, n));
                    self.error_handler(what, Some(handler));
                }
                "on_event" => {
                    let event = first.map_or("", |n| index.source(scope, n));
                    let event = if event.contains("shutdown") {
                        "shutdown"
                    } else {
                        "start-up"
                    };
                    self.job_of(event, handler);
                }
                _ => {
                    let methods = match name {
                        "api_route" => self.methods(scope, named.get("methods")),
                        "websocket" => vec!["WEBSOCKET".into()],
                        verb if VERBS.contains(&verb) => vec![verb.to_ascii_uppercase()],
                        _ => continue,
                    };
                    let path = first.and_then(|p| index.string(scope, p, 1));
                    for method in methods {
                        registered.push(Registration {
                            router: (m, start),
                            method,
                            changeable: path.as_ref().is_some_and(|p| p.1),
                            path: path.as_ref().map(|p| p.0.clone()),
                            conditional: conditional(node),
                            handler: Some(handler),
                            needs: self.listed(scope, named.get("dependencies")),
                            scope,
                            at: decorator,
                        });
                    }
                }
            }
        }
    }

    fn methods(&self, scope: usize, list: Option<&Syntax<'a>>) -> Vec<String> {
        let Some(list) = list else {
            return vec!["GET".into()];
        };
        let found: Vec<String> = children(*list)
            .into_iter()
            .filter_map(|c| self.index.string(scope, c, 1))
            .map(|(s, _)| s.to_ascii_uppercase())
            .collect();
        if found.is_empty() {
            vec!["{?}".into()]
        } else {
            found
        }
    }

    /// `include_router`, `mount`, `add_api_route` and the other `add_` calls.
    fn registering(
        &mut self,
        module: usize,
        call: Syntax<'a>,
        includes: &mut Vec<Include>,
        registered: &mut Vec<Registration<'a>>,
    ) {
        let index = self.index;
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        let (Some(object), Some(name)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return;
        };
        let text = index.text(module);
        let name = text.get(name.byte_range()).unwrap_or("");
        if !matches!(
            name,
            "include_router"
                | "mount"
                | "add_api_route"
                | "add_middleware"
                | "add_exception_handler"
                | "add_event_handler"
        ) {
            return;
        }
        let scope = self.scope_of(module, call);
        let target = index.eval(scope, object, 1);
        let router = match target {
            Value::Router(m, start) => Some((m, start)),
            _ => None,
        };
        let framework = router.is_some()
            || matches!(&target, Value::Made(d) | Value::External(d) if d.contains("fastapi"));
        let (plain, named) = arguments(call, text);
        let at = (self.path(module), line(call));
        match name {
            "include_router" | "mount" => {
                let child = if name == "mount" {
                    plain.get(1)
                } else {
                    plain.first().or_else(|| named.get("router"))
                };
                let Some(child) = child else { return };
                let value = index.eval(scope, *child, 1);
                let Value::Router(m, start) = value else {
                    if name == "include_router" && (framework || target == Value::Unknown) {
                        unknown(
                            &mut self.graph,
                            None,
                            index.source(scope, *child),
                            "a router chosen at run time is included: its routes are not placed",
                            at,
                        );
                    }
                    return;
                };
                let prefix = if name == "mount" {
                    plain.first()
                } else {
                    named.get("prefix")
                };
                let (prefix, changeable) = self.prefix(scope, prefix);
                includes.push(Include {
                    parent: router,
                    child: (m, start),
                    prefix,
                    changeable,
                    conditional: conditional(call),
                    needs: self.listed(scope, named.get("dependencies")),
                });
            }
            "add_api_route" => {
                let Some(router) = router else { return };
                let handler = plain
                    .get(1)
                    .or_else(|| named.get("endpoint"))
                    .map(|h| index.eval(scope, *h, 1));
                let handler = match handler {
                    Some(Value::Function(f)) => Some(f),
                    _ => None,
                };
                let path = plain
                    .first()
                    .or_else(|| named.get("path"))
                    .and_then(|p| index.string(scope, *p, 1));
                for method in self.methods(scope, named.get("methods")) {
                    registered.push(Registration {
                        router,
                        method,
                        changeable: path.as_ref().is_some_and(|p| p.1),
                        path: path.as_ref().map(|p| p.0.clone()),
                        conditional: conditional(call),
                        handler,
                        needs: self.listed(scope, named.get("dependencies")),
                        scope,
                        at: call,
                    });
                }
            }
            "add_middleware" if framework => {
                let Some(what) = plain.first() else { return };
                let written = index.source(scope, *what);
                let provider = self.provider(
                    &format!("mw:{written}"),
                    &format!("middleware: {written}"),
                    "every request",
                );
                if let Value::Class(c) = index.eval(scope, *what, 1)
                    && let Some(f) = index
                        .method(c, "dispatch")
                        .or_else(|| index.method(c, "__call__"))
                {
                    let to = self.ids[f].clone();
                    self.graph.edge(
                        &provider,
                        &to,
                        EdgeKind::ImplementedBy,
                        Certainty::Exact,
                        None,
                    );
                }
            }
            "add_exception_handler" if framework => {
                let what = plain.first().map_or("?", |n| index.source(scope, *n));
                let handler = match plain.get(1).map(|h| index.eval(scope, *h, 1)) {
                    Some(Value::Function(f)) => Some(f),
                    _ => None,
                };
                self.error_handler(what, handler);
            }
            "add_event_handler" if framework => {
                let event = plain.first().map_or("", |n| index.source(scope, *n));
                let event = if event.contains("shutdown") {
                    "shutdown"
                } else {
                    "start-up"
                };
                if let Some(hook) = plain.get(1) {
                    self.job(event, scope, *hook);
                }
            }
            _ => {}
        }
    }

    fn error_handler(&mut self, what: &str, handler: Option<usize>) {
        let provider = self.provider(
            &format!("err:{what}"),
            &format!("error handler: {what}"),
            "when raised",
        );
        if let Some(f) = handler {
            let to = self.ids[f].clone();
            self.graph.edge(
                &provider,
                &to,
                EdgeKind::ImplementedBy,
                Certainty::Exact,
                None,
            );
        }
    }

    fn job(&mut self, event: &str, scope: usize, hook: Syntax<'a>) {
        match self.index.eval(scope, hook, 1) {
            Value::Function(f) => self.job_of(event, f),
            _ => {
                let at = (self.scope_path(scope), line(hook));
                unknown(
                    &mut self.graph,
                    None,
                    self.index.source(scope, hook),
                    "a start-up or shutdown hook that could not be followed",
                    at,
                );
            }
        }
    }

    fn job_of(&mut self, event: &str, function: usize) {
        let to = self.ids[function].clone();
        let name = self.index.functions[function].name;
        let job = self.graph.node(Node::new(
            format!("job:{event}:{to}"),
            NodeKind::Job,
            format!("{event}: {name}"),
            LANGUAGE,
        ));
        self.graph
            .edge(&job, &to, EdgeKind::Uses, Certainty::Exact, None);
    }

    /// Every way the routes of a router are reached.
    fn chains(
        &self,
        key: Key,
        routers: &BTreeMap<Key, Router>,
        includes: &[Include],
        above: &mut Vec<Key>,
    ) -> Vec<Chain> {
        let Some(router) = routers.get(&key) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        above.push(key);
        for include in includes.iter().filter(|i| i.child == key) {
            let parents = match include.parent {
                Some(p) if !above.contains(&p) => self.chains(p, routers, includes, above),
                _ => vec![Chain {
                    prefix: "{?}".into(),
                    ..Chain::default()
                }],
            };
            for mut chain in parents {
                if found.len() >= CHAINS {
                    break;
                }
                chain.prefix.push_str(&include.prefix);
                chain.changeable |= include.changeable;
                chain.conditional |= include.conditional;
                chain.needs.extend(include.needs.iter().cloned());
                found.push(chain);
            }
        }
        above.pop();
        if found.is_empty() {
            found.push(Chain {
                prefix: if router.app { "" } else { "{?}" }.into(),
                ..Chain::default()
            });
        }
        for chain in &mut found {
            chain.prefix.push_str(&router.prefix);
            chain.changeable |= router.changeable;
            chain.needs.extend(router.needs.iter().cloned());
        }
        found
    }

    fn routes(
        &mut self,
        routers: &BTreeMap<Key, Router>,
        includes: &[Include],
        registered: Vec<Registration<'a>>,
    ) {
        for r in registered {
            let file = self.scope_path(r.scope);
            let at = line(r.at);
            for chain in self.chains(r.router, routers, includes, &mut Vec::new()) {
                let mut path = chain.prefix.clone();
                path.push_str(r.path.as_deref().unwrap_or("{?}"));
                if path.is_empty() {
                    path.push('/');
                }
                let mut needs = chain.needs.clone();
                needs.extend(r.needs.iter().cloned());
                self.found.push(Found {
                    method: r.method.clone(),
                    path: path.clone(),
                    varies: chain.changeable || r.changeable || chain.conditional || r.conditional,
                    conditional: chain.conditional || r.conditional,
                    handler: r.handler,
                    listed: needs.len(),
                    scope: r.scope,
                    at: r.at,
                });
                let name = format!("{} {path}", r.method);
                let mut id = format!("route:{name}");
                if self.graph.has(&id) {
                    id = format!("{id} ({file}:{at})");
                }
                let mut node = Node::new(id, NodeKind::Route, name.clone(), LANGUAGE).at(file, at);
                node.route = Some(Route {
                    framework: "fastapi".into(),
                    method: r.method.clone(),
                    path: path.clone(),
                    guards: self.guards(r.handler, &needs),
                });
                if chain.changeable || r.changeable {
                    node = node.fact("prefix", "a setting may change the path");
                }
                if chain.conditional || r.conditional {
                    node = node.fact("conditional", "only in some cases");
                }
                if path.contains("{?}") {
                    let why = "a part of the path is not known from the source, or its router \
                               is not included in an app that was read";
                    node = node.fact("unread", why);
                    unknown(&mut self.graph, None, &name, why, (file, at));
                }
                let id = self.graph.node(node);
                match r.handler {
                    Some(f) => {
                        let to = self.ids[f].clone();
                        self.graph
                            .edge(&id, &to, EdgeKind::Handles, Certainty::Exact, None);
                        for needed in &needs {
                            self.link(&to, needed);
                        }
                    }
                    None => unknown(
                        &mut self.graph,
                        None,
                        &name,
                        "the handler of this route could not be followed",
                        (file, at),
                    ),
                }
            }
        }
    }

    /// The calls and data accesses of every function and of module code.
    fn bodies(&mut self, data: &Data) {
        let index = self.index;
        for (at, f) in index.functions.iter().enumerate() {
            let from = self.ids[at].clone();
            for node in own(f.body) {
                self.statement(data, &from, f.scope, Some(at), node);
            }
        }
        for module in &index.modules {
            let from = format!("f:{}.<module>", module.name);
            let nodes = own(module.root);
            // Made only for module code that does something in the project.
            let mut top = Reader {
                found: Vec::new(),
                index,
                graph: Builder::default(),
                ids: self.ids.clone(),
            };
            let start = Node::new(&from, NodeKind::Function, "<module>", LANGUAGE)
                .at(&module.file.path, 1)
                .inside(&module.name)
                .fact("symbol", "top-level");
            top.graph.node(start.clone());
            for (to, f) in self.ids.iter().zip(&index.functions) {
                top.graph
                    .node(Node::new(to, NodeKind::Function, &f.qualified, LANGUAGE));
            }
            for node in &nodes {
                top.statement(data, &from, module.scope, None, *node);
            }
            let made = top.graph.finish();
            for edge in made.edges.iter().filter(|e| e.from == from) {
                if edge.kind != EdgeKind::Calls {
                    continue;
                }
                self.graph.node(start.clone());
                if let Some(node) = made.node(&edge.to)
                    && node.kind == NodeKind::Unknown
                {
                    self.graph.node(node.clone());
                }
                self.graph.edge(
                    &edge.from,
                    &edge.to,
                    edge.kind,
                    edge.certainty,
                    edge.reason.as_deref(),
                );
            }
            // Settings read by module code belong to the module.
            for node in &nodes {
                data.environment(index, module.scope, *node, None, &mut self.graph);
            }
        }
    }

    fn statement(
        &mut self,
        data: &Data,
        from: &str,
        scope: usize,
        function: Option<usize>,
        node: Syntax<'a>,
    ) {
        let index = self.index;
        if function.is_some() {
            data.environment(index, scope, node, Some(from), &mut self.graph);
        }
        if node.kind() != "call" {
            return;
        }
        let Some(callee) = node.child_by_field_name("function") else {
            return;
        };
        let module = index.scopes[scope].module;
        let at = (self.path(module), line(node));
        let attribute = callee.child_by_field_name("attribute");
        let object = callee.child_by_field_name("object");
        // `super().name(...)`
        if let (Some(object), Some(name)) = (object, attribute)
            && object.kind() == "call"
            && object
                .child_by_field_name("function")
                .is_some_and(|f| index.source(scope, f) == "super")
        {
            let name = index.source(scope, name);
            let found = function
                .and_then(|f| index.functions[f].class)
                .and_then(|c| {
                    index
                        .lineage(c)
                        .into_iter()
                        .skip(1)
                        .find_map(|b| index.classes[b].methods.get(name).copied())
                });
            if let Some(f) = found {
                let to = self.ids[f].clone();
                self.graph
                    .edge(from, &to, EdgeKind::Calls, Certainty::Exact, None);
            }
            return;
        }
        let value = index.eval(scope, callee, 1);
        data.operation(index, from, scope, node, &value, &mut self.graph);
        let written = index.source(scope, callee);
        if let (Some(object), Some(name)) = (object, attribute)
            && index.source(scope, name) == "add_task"
            && matches!(index.eval(scope, object, 1), Value::External(d) | Value::Made(d)
                if d.ends_with("BackgroundTasks"))
        {
            self.background(from, scope, node, at);
            return;
        }
        match value {
            Value::Function(f) => {
                let receiver = object.map(|o| index.eval(scope, o, 1));
                let (certainty, reason) = match receiver {
                    Some(Value::Instance(c, false)) => (
                        Certainty::Inferred,
                        Some(format!(
                            "the object is taken to be a {}, from a return type",
                            index.classes[c].name
                        )),
                    ),
                    Some(Value::Instance(c, true))
                        if index.overridden(c, index.functions[f].name) =>
                    {
                        (
                            Certainty::Inferred,
                            Some("a subclass has a method of the same name".into()),
                        )
                    }
                    _ => (Certainty::Exact, None),
                };
                let to = self.ids[f].clone();
                self.graph
                    .edge(from, &to, EdgeKind::Calls, certainty, reason.as_deref());
            }
            Value::Class(c) => {
                if let Some(f) = index.method(c, "__init__") {
                    let to = self.ids[f].clone();
                    self.graph
                        .edge(from, &to, EdgeKind::Calls, Certainty::Exact, None);
                }
            }
            Value::Unknown => {
                let why = match (object, attribute) {
                    (Some(_), Some(name)) => {
                        let name = index.source(scope, name);
                        let ours = !name.starts_with("__")
                            && index.classes.iter().any(|c| c.methods.contains_key(name));
                        ours.then_some("the type of the object is not known")
                    }
                    _ => Some("the function called is chosen at run time"),
                };
                if let Some(why) = why {
                    unknown(&mut self.graph, Some(from), written, why, at);
                }
            }
            _ => {}
        }
    }

    fn background(&mut self, from: &str, scope: usize, call: Syntax<'a>, at: (&str, u32)) {
        let index = self.index;
        let (plain, _) = arguments(call, index.text(index.scopes[scope].module));
        let Some(task) = plain.first() else { return };
        let Value::Function(f) = index.eval(scope, *task, 1) else {
            unknown(
                &mut self.graph,
                Some(from),
                index.source(scope, *task),
                "a background task that could not be followed",
                at,
            );
            return;
        };
        let to = self.ids[f].clone();
        let name = index.functions[f].name;
        let job = self.graph.node(Node::new(
            format!("job:background:{to}"),
            NodeKind::Job,
            format!("background task: {name}"),
            LANGUAGE,
        ));
        self.graph
            .edge(&job, &to, EdgeKind::Uses, Certainty::Exact, None);
        self.graph.edge(
            from,
            &to,
            EdgeKind::Calls,
            Certainty::Inferred,
            Some("run in the background after the response"),
        );
    }
}

/// Inside `if`, a loop or `try` before the function or file it stands in.
fn conditional(node: Syntax<'_>) -> bool {
    let mut at = node.parent();
    while let Some(parent) = at {
        match parent.kind() {
            "function_definition" | "module" => return false,
            "if_statement" | "for_statement" | "while_statement" | "try_statement" => return true,
            _ => at = parent.parent(),
        }
    }
    false
}
