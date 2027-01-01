//! The graph of an Angular app. A link is `Exact` only if the code names both
//! ends; a choice made at run time is `Inferred` or `Unknown` with its reason.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use conv_core::graph::{Builder, Certainty, EdgeKind, Graph, Guard, Node, NodeKind, Route};
use conv_core::model::Project;
use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use serde_json::Value;

use crate::detect::{self, App};
use crate::helper;
use crate::source::{Found, Item, Sources, key, prop, text_of, type_name};

pub(crate) const LANGUAGE: &str = "typescript";
/// Deepest nesting of routes and import arrays that is followed.
const DEPTH: usize = 20;
const VERBS: [&str; 7] = ["get", "post", "put", "delete", "patch", "head", "options"];
/// Guard lists of a route; all but the last also hold for the routes below.
const GUARDS: [&str; 5] = [
    "canActivate",
    "canActivateChild",
    "canMatch",
    "canLoad",
    "canDeactivate",
];
const STATE: [&str; 6] = [
    "@ngrx/",
    "@ngxs/",
    "@datorama/akita",
    "@ngneat/elf",
    "@rx-angular/state",
    "@tanstack/angular-query",
];

pub struct Analysis {
    pub app: App,
    pub graph: Graph,
    /// What the compiler read of each component, with the node trees.
    pub templates: Vec<helper::Template>,
    /// Why no template was read.
    pub no_templates: Option<String>,
    /// What was asked of the template helper.
    pub(crate) request: helper::Request,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Component,
    Directive,
    Pipe,
    Injectable,
    Module,
}

impl Kind {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Component" => Self::Component,
            "Directive" => Self::Directive,
            "Pipe" => Self::Pipe,
            "Injectable" => Self::Injectable,
            "NgModule" => Self::Module,
            _ => return None,
        })
    }
    fn word(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Directive => "directive",
            Self::Pipe => "pipe",
            Self::Injectable => "service",
            Self::Module => "module",
        }
    }
}

#[derive(Clone, Copy)]
struct Decl<'a> {
    kind: Kind,
    file: usize,
    name: &'a str,
    class: &'a Class<'a>,
    meta: Option<&'a ObjectExpression<'a>>,
}

impl<'a> Decl<'a> {
    fn text(&self, name: &str) -> Option<String> {
        text_of(prop(self.meta?, name)?)
    }
}

/// Every node below a point, as long-lived references.
#[derive(Default)]
struct All<'a> {
    calls: Vec<&'a CallExpression<'a>>,
    imports: Vec<&'a ImportExpression<'a>>,
    members: Vec<&'a StaticMemberExpression<'a>>,
    objects: Vec<&'a ObjectExpression<'a>>,
}

impl<'a> Visit<'a> for All<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        match kind {
            AstKind::CallExpression(c) => self.calls.push(c),
            AstKind::ImportExpression(i) => self.imports.push(i),
            AstKind::StaticMemberExpression(m) => self.members.push(m),
            AstKind::ObjectExpression(o) => self.objects.push(o),
            _ => {}
        }
    }
}

fn below<'a>(e: &Expression<'a>) -> All<'a> {
    let mut all = All::default();
    all.visit_expression(e);
    all
}

fn identifier<'a>(e: &Expression<'a>) -> Option<&'a str> {
    match e.get_inner_expression() {
        Expression::Identifier(i) => Some(i.name.as_str()),
        _ => None,
    }
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn type_id(path: &str, name: &str) -> String {
    format!("t:{path}#{name}")
}

struct Reader<'a> {
    src: Sources<'a>,
    b: Builder,
    decls: BTreeMap<(usize, &'a str), Decl<'a>>,
    /// Address prefixes that interceptors put before every request.
    bases: BTreeSet<String>,
    /// HTTP calls by node id and path, to be given the full address at the end.
    sent: Vec<(String, String)>,
    /// Functions already drawn.
    functions: BTreeSet<String>,
    /// Route arrays already walked.
    walked: BTreeSet<usize>,
}

impl<'a> Reader<'a> {
    fn path(&self, file: usize) -> &'a str {
        self.src.files[file].path
    }

    fn line(&self, file: usize, at: u32) -> u32 {
        self.src.files[file].line(at)
    }

    fn id_of(&self, decl: &Decl<'a>) -> String {
        type_id(self.path(decl.file), decl.name)
    }

    /// True if the file imports the name from an Angular package.
    fn angular(&self, file: usize, name: &str) -> bool {
        self.src.files[file]
            .imported_from(name)
            .is_some_and(|from| from.starts_with("@angular/"))
    }

    fn decl(&self, file: usize, name: &str) -> Option<Decl<'a>> {
        match self.src.resolve(file, name) {
            Found::Own(at, name) => self.decls.get(&(at, name)).copied(),
            _ => None,
        }
    }

    fn declare(&mut self) {
        for (file, f) in self.src.files.iter().enumerate() {
            for (&name, item) in &f.items {
                let Item::Class(class) = *item else { continue };
                let found = class.decorators.iter().find_map(|d| {
                    let Expression::CallExpression(call) = &d.expression else {
                        return None;
                    };
                    let kind = identifier(&call.callee)?;
                    let meta = match call.arguments.first().and_then(Argument::as_expression) {
                        Some(Expression::ObjectExpression(o)) => Some(&**o),
                        _ => None,
                    };
                    Some((Kind::of(kind).filter(|_| self.angular(file, kind))?, meta))
                });
                if let Some((kind, meta)) = found {
                    let decl = Decl {
                        kind,
                        file,
                        name,
                        class,
                        meta,
                    };
                    self.decls.insert((file, name), decl);
                }
            }
        }
    }

    fn unknown(&mut self, from: &str, what: &str, reason: &str) {
        let id = format!("u:{from}:{what}");
        let node = Node::new(&id, NodeKind::Unknown, what, LANGUAGE).fact("reason", reason);
        let id = self.b.node(node);
        self.b
            .edge(from, &id, EdgeKind::Uses, Certainty::Unknown, Some(reason));
    }

    /// The service or token `name` given to `consumer`.
    fn inject(&mut self, file: usize, consumer: &str, name: &str) {
        let id = match self.src.resolve(file, name) {
            Found::Own(at, name) => match self.decls.get(&(at, name)) {
                Some(d) => self.id_of(d),
                None => {
                    let path = self.path(at);
                    let id = type_id(path, name);
                    let node =
                        Node::new(&id, NodeKind::Provider, name, LANGUAGE).inside(folder_of(path));
                    self.b.node(node)
                }
            },
            Found::Package(from, name) => {
                let id = format!("provider:{from}#{name}");
                let node = Node::new(&id, NodeKind::Provider, name, LANGUAGE)
                    .inside(from.clone())
                    .fact("from", from);
                self.b.node(node)
            }
            Found::Lost => {
                self.unknown(consumer, name, "what is injected could not be found");
                return;
            }
        };
        self.b.edge(
            &id,
            consumer,
            EdgeKind::InjectedInto,
            Certainty::Exact,
            None,
        );
    }

    /// `inject(X)` calls among `calls`.
    fn injected(&mut self, file: usize, consumer: &str, calls: &[&'a CallExpression<'a>]) {
        for call in calls {
            if identifier(&call.callee) != Some("inject") || !self.angular(file, "inject") {
                continue;
            }
            if let Some(token) = call.arguments.first().and_then(Argument::as_expression) {
                match identifier(token) {
                    Some(name) => self.inject(file, consumer, name),
                    None => self.unknown(consumer, "inject(...)", "the token is not a plain name"),
                }
            }
        }
    }

    fn is_client(&self, file: usize, name: &str) -> bool {
        name == "HttpClient"
            && self.src.files[file].imported_from(name) == Some("@angular/common/http")
    }

    fn injects_client(&self, file: usize, e: &Expression<'a>) -> bool {
        let Expression::CallExpression(c) = e.get_inner_expression() else {
            return false;
        };
        identifier(&c.callee) == Some("inject")
            && c.arguments
                .first()
                .and_then(Argument::as_expression)
                .and_then(identifier)
                .is_some_and(|n| self.is_client(file, n))
    }

    /// Names that hold the HTTP client: `this.x` of a class.
    fn clients(&self, file: usize, class: &'a Class<'a>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let typed = |t: &'a TSTypeAnnotation<'a>| {
            type_name(&t.type_annotation).is_some_and(|n| self.is_client(file, n))
        };
        for element in &class.body.body {
            match element {
                ClassElement::PropertyDefinition(p) => {
                    let client = p.type_annotation.as_deref().is_some_and(typed)
                        || p.value
                            .as_ref()
                            .is_some_and(|v| self.injects_client(file, v));
                    if let (true, Some(name)) = (client, key(&p.key)) {
                        out.insert(format!("this.{name}"));
                    }
                }
                ClassElement::MethodDefinition(m) if m.kind.is_constructor() => {
                    for p in &m.value.params.items {
                        if let BindingPattern::BindingIdentifier(id) = &p.pattern
                            && p.type_annotation.as_deref().is_some_and(typed)
                        {
                            out.insert(format!("this.{}", id.name));
                            out.insert(id.name.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The HTTP calls among `all`, made by the function `owner`.
    fn requests(
        &mut self,
        file: usize,
        class: Option<&'a Class<'a>>,
        owner: &str,
        clients: &BTreeSet<String>,
        all: &All<'a>,
    ) {
        for call in &all.calls {
            let Expression::StaticMemberExpression(member) = &call.callee else {
                continue;
            };
            let verb = member.property.name.as_str();
            if !VERBS.contains(&verb) && verb != "request" {
                continue;
            }
            let receiver = match member.object.get_inner_expression() {
                Expression::Identifier(i) => Some(i.name.to_string()),
                Expression::StaticMemberExpression(m)
                    if matches!(m.object, Expression::ThisExpression(_)) =>
                {
                    Some(format!("this.{}", m.property.name))
                }
                _ => None,
            };
            let known = receiver.is_some_and(|r| clients.contains(&r))
                || self.injects_client(file, &member.object);
            if !known {
                continue;
            }
            let mut arguments = call.arguments.iter().map(Argument::as_expression);
            let method = match verb {
                "request" => arguments.next().flatten().and_then(text_of),
                verb => Some(verb.to_owned()),
            };
            let method = method.map_or_else(|| "?".into(), |m| m.to_ascii_uppercase());
            let texts = match arguments.next().flatten() {
                Some(e) => self.src.texts(file, class, e, 0),
                None => vec!["{}".into()],
            };
            let line = self.line(file, call.span.start);
            let choices = texts.len() > 1;
            for text in texts {
                let path = text.split('?').next().unwrap_or_default().to_owned();
                // A part not known is only a parameter if it is a whole segment.
                let whole = path.split('/').all(|s| s == "{}" || !s.contains("{}"));
                let (certainty, reason) = if path.starts_with("{}") {
                    (
                        Certainty::Unknown,
                        Some("the start of the address is made at run time"),
                    )
                } else if !whole {
                    (
                        Certainty::Unknown,
                        Some("a part of the address is made at run time"),
                    )
                } else if choices {
                    (Certainty::Inferred, Some("one of the choices in the code"))
                } else {
                    (Certainty::Exact, None)
                };
                let id = format!("http:{method} {path}@{}:{line}", self.path(file));
                let name = format!("{method} {path}");
                let node = Node::new(&id, NodeKind::HttpCall, name, LANGUAGE)
                    .at(self.path(file), line)
                    .inside(folder_of(self.path(file)))
                    .fact("method", method.clone())
                    .fact("path", path.clone());
                let id = self.b.node(node);
                self.b
                    .edge(owner, &id, EdgeKind::CallsRoute, certainty, reason);
                self.sent.push((id, path));
            }
        }
    }

    fn function_node(&mut self, file: usize, name: &str, at: u32) -> String {
        let path = self.path(file);
        let node = Node::new(
            format!("f:{path}#{name}"),
            NodeKind::Function,
            name,
            LANGUAGE,
        )
        .at(path, self.line(file, at))
        .inside(folder_of(path));
        self.b.node(node)
    }

    /// Fields, injected services and HTTP calls of one decorated class.
    fn class(&mut self, decl: Decl<'a>) {
        let id = self.id_of(&decl);
        let (file, class) = (decl.file, decl.class);
        let path = self.path(file);
        let kind = match decl.kind {
            Kind::Module => NodeKind::Module,
            Kind::Injectable => NodeKind::Provider,
            _ => NodeKind::Type,
        };
        let mut node = Node::new(&id, kind, decl.name, LANGUAGE)
            .at(path, self.line(file, class.span.start))
            .inside(folder_of(path))
            .fact("angular", decl.kind.word());
        if let Some(selector) = decl.text("selector") {
            node = node.fact("selector", selector);
        }
        if let Some(name) = decl.text("name").filter(|_| decl.kind == Kind::Pipe) {
            node = node.fact("pipe", name);
        }
        let (inputs, outputs) = bindings(class);
        if !inputs.is_empty() {
            node = node.fact("inputs", inputs.join(","));
        }
        if !outputs.is_empty() {
            node = node.fact("outputs", outputs.join(","));
        }
        self.b.node(node);

        let clients = self.clients(file, class);
        for element in &class.body.body {
            let mut all = All::default();
            match element {
                ClassElement::PropertyDefinition(p) => {
                    if let Some(value) = &p.value {
                        all.visit_expression(value);
                    }
                    self.injected(file, &id, &all.calls);
                    self.requests(file, Some(class), &id, &clients, &all);
                }
                ClassElement::MethodDefinition(m) => {
                    if m.kind.is_constructor() {
                        for p in &m.value.params.items {
                            let token = p.decorators.iter().find_map(|d| match &d.expression {
                                Expression::CallExpression(c)
                                    if identifier(&c.callee) == Some("Inject") =>
                                {
                                    c.arguments.first().and_then(Argument::as_expression)
                                }
                                _ => None,
                            });
                            let name = token.and_then(identifier).or_else(|| {
                                type_name(&p.type_annotation.as_deref()?.type_annotation)
                            });
                            match name {
                                Some(name) => self.inject(file, &id, name),
                                None => self.unknown(
                                    &id,
                                    "constructor parameter",
                                    "what is injected has no plain type",
                                ),
                            }
                        }
                    }
                    let Some(body) = &m.value.body else { continue };
                    all.visit_function_body(body);
                    self.injected(file, &id, &all.calls);
                    let name = key(&m.key).unwrap_or_else(|| "(computed)".into());
                    let owner = format!("f:{path}#{}.{name}", decl.name);
                    let before = self.sent.len();
                    self.requests(file, Some(class), &owner, &clients, &all);
                    if self.sent.len() > before {
                        let name = format!("{}.{name}", decl.name);
                        let owner = self.function_node(file, &name, m.span.start);
                        // The edges were added first; a node may come after its edges.
                        self.b
                            .edge(&id, &owner, EdgeKind::Contains, Certainty::Exact, None);
                    }
                }
                _ => {}
            }
        }
    }

    /// A guard, resolver or interceptor function and what it injects and sends.
    fn function(&mut self, file: usize, name: &str, value: &Expression<'a>) -> String {
        let id = self.function_node(file, name, value.span().start);
        if self.functions.insert(id.clone()) {
            let all = below(value);
            self.injected(file, &id, &all.calls);
            let mut clients = BTreeSet::new();
            clients.insert("http".to_owned());
            self.requests(file, None, &id, &clients, &all);
        }
        id
    }

    /// What a name used as guard, resolver or interceptor stands for.
    fn handler(&mut self, file: usize, name: &str) -> Option<String> {
        let Found::Own(at, name) = self.src.resolve(file, name) else {
            return None;
        };
        if let Some(d) = self.decls.get(&(at, name)) {
            return Some(self.id_of(d));
        }
        match self.src.item(at, name)? {
            Item::Value(v) => Some(self.function(at, name, v)),
            Item::Function(f) => {
                let id = self.function_node(at, name, f.span.start);
                if self.functions.insert(id.clone())
                    && let Some(body) = &f.body
                {
                    let mut all = All::default();
                    all.visit_function_body(body);
                    self.injected(at, &id, &all.calls);
                }
                Some(id)
            }
            Item::Class(c) => Some(type_id(self.path(at), c.id.as_ref()?.name.as_str())),
        }
    }

    /// The class or value that `() => import('x').then(m => m.Y)` loads.
    fn lazy(&self, file: usize, e: &Expression<'a>) -> Option<(usize, String)> {
        let all = below(e);
        let import = all.imports.first()?;
        let target = self.src.module(file, &text_of(&import.source)?)?;
        let name = all
            .calls
            .iter()
            .find(|c| {
                matches!(&c.callee, Expression::StaticMemberExpression(m) if m.property.name == "then")
            })
            .and_then(|c| c.arguments.first()?.as_expression())
            .and_then(|a| below(a).members.first().map(|m| m.property.name.to_string()));
        Some((target, name.unwrap_or_else(|| "default".into())))
    }

    /// The array an expression stands for, with the file it is written in.
    fn array(
        &self,
        file: usize,
        e: &'a Expression<'a>,
    ) -> Option<(usize, &'a ArrayExpression<'a>)> {
        match e.get_inner_expression() {
            Expression::ArrayExpression(a) => Some((file, a)),
            Expression::Identifier(i) => {
                let (at, v) = self.src.value(file, &i.name)?;
                match v.get_inner_expression() {
                    Expression::ArrayExpression(a) => Some((at, a)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Guards of one route object, and the ids of the functions behind them.
    fn guards(
        &mut self,
        file: usize,
        route: &'a ObjectExpression<'a>,
        keys: &[&str],
    ) -> Vec<(Guard, Option<String>)> {
        let mut out = Vec::new();
        for name in keys {
            let Some(value) = prop(route, name) else {
                continue;
            };
            let Some((at, list)) = self.array(file, value) else {
                let guard = Guard {
                    name: (*name).to_owned(),
                    known: false,
                };
                out.push((guard, None));
                continue;
            };
            for element in &list.elements {
                let Some(e) = element.as_expression() else {
                    continue;
                };
                let (name, target) = match e.get_inner_expression() {
                    Expression::Identifier(i) => (i.name.to_string(), self.handler(at, &i.name)),
                    f @ (Expression::ArrowFunctionExpression(_)
                    | Expression::FunctionExpression(_)) => {
                        let label = format!("guard@{}", self.line(at, f.span().start));
                        ("inline".to_owned(), Some(self.function(at, &label, f)))
                    }
                    Expression::CallExpression(c) => {
                        let called = identifier(&c.callee).unwrap_or("call");
                        (format!("{called}(...)"), None)
                    }
                    _ => ("?".to_owned(), None),
                };
                let known = target.is_some();
                out.push((Guard { name, known }, target));
            }
        }
        out
    }

    fn routes(
        &mut self,
        file: usize,
        list: &'a ArrayExpression<'a>,
        prefix: &str,
        above: &[(Guard, Option<String>)],
        depth: usize,
    ) {
        let here = std::ptr::from_ref(list) as usize;
        if depth > DEPTH {
            return;
        }
        self.walked.insert(here);
        for element in &list.elements {
            if let ArrayExpressionElement::SpreadElement(s) = element {
                match self.array(file, &s.argument) {
                    Some((at, a)) => self.routes(at, a, prefix, above, depth + 1),
                    None => self.lost_routes(file, s.span.start, "a spread could not be followed"),
                }
                continue;
            }
            let Some(e) = element.as_expression() else {
                continue;
            };
            let entry = match e.get_inner_expression() {
                Expression::ObjectExpression(o) => Some((file, &**o)),
                Expression::Identifier(i) => self.src.value(file, &i.name).and_then(|(at, v)| {
                    match v.get_inner_expression() {
                        Expression::ObjectExpression(o) => Some((at, &**o)),
                        _ => None,
                    }
                }),
                _ => None,
            };
            match entry {
                Some((at, o)) => self.route(at, o, prefix, above, depth),
                None => self.lost_routes(file, e.span().start, "a route is made at run time"),
            }
        }
    }

    fn lost_routes(&mut self, file: usize, at: u32, reason: &str) {
        let path = self.path(file);
        let line = self.line(file, at);
        let node = Node::new(
            format!("u:route:{path}:{line}"),
            NodeKind::Unknown,
            "routes",
            LANGUAGE,
        )
        .at(path, line)
        .fact("reason", reason);
        self.b.node(node);
    }

    fn route(
        &mut self,
        file: usize,
        o: &'a ObjectExpression<'a>,
        prefix: &str,
        above: &[(Guard, Option<String>)],
        depth: usize,
    ) {
        let written = prop(o, "path").map(|p| self.src.texts(file, None, p, 0));
        let segment = match written.as_deref() {
            None => String::new(),
            Some([one]) if !one.contains("{}") => one.clone(),
            Some(_) => {
                self.lost_routes(
                    file,
                    o.span.start,
                    "the path of a route is made at run time",
                );
                "{?}".into()
            }
        };
        let full = match (prefix.trim_end_matches('/'), segment.as_str()) {
            ("", "") => "/".to_owned(),
            (p, "") => p.to_owned(),
            (p, s) => format!("{p}/{s}"),
        };
        let mut guards = above.to_vec();
        guards.extend(self.guards(file, o, &GUARDS[..4]));
        let own = self.guards(file, o, &GUARDS[4..]);

        let component = if let Some(e) = prop(o, "component") {
            Some(identifier(e).and_then(|n| self.decl(file, n)))
        } else {
            prop(o, "loadComponent").map(|e| {
                let (target, name) = self.lazy(file, e)?;
                match self.src.exported(target, &name, 0) {
                    Found::Own(at, name) => self.decls.get(&(at, name)).copied(),
                    _ => None,
                }
            })
        };
        let redirect = prop(o, "redirectTo").and_then(text_of);
        if component.is_some() || redirect.is_some() {
            let handler = component.flatten().map(|d| (self.id_of(&d), d.name));
            let name = handler.as_ref().map_or("", |h| h.1);
            let id = format!("route:{full}#{name}");
            let mut node = Node::new(&id, NodeKind::Route, &full, LANGUAGE)
                .at(self.path(file), self.line(file, o.span.start))
                .inside(folder_of(self.path(file)));
            node.route = Some(Route {
                framework: "angular".into(),
                method: "PAGE".into(),
                path: full.clone(),
                guards: guards.iter().chain(&own).map(|g| g.0.clone()).collect(),
            });
            if let Some(to) = &redirect {
                node = node.fact("redirect", to.clone());
            }
            if let Some(Expression::ObjectExpression(r)) = prop(o, "resolve") {
                for p in &r.properties {
                    if let ObjectPropertyKind::ObjectProperty(p) = p
                        && let Some(n) = identifier(&p.value)
                        && let Some(target) = self.handler(file, n)
                    {
                        self.b
                            .edge(&id, &target, EdgeKind::Uses, Certainty::Exact, None);
                    }
                }
            }
            self.b.node(node);
            for (_, target) in guards.iter().chain(&own) {
                if let Some(target) = target {
                    self.b
                        .edge(&id, target, EdgeKind::Uses, Certainty::Exact, None);
                }
            }
            match handler {
                Some((target, _)) => {
                    self.b
                        .edge(&target, &id, EdgeKind::Contains, Certainty::Exact, None);
                    self.b
                        .edge(&id, &target, EdgeKind::Handles, Certainty::Exact, None);
                }
                None if redirect.is_none() => {
                    self.unknown(&id, "component", "the component could not be followed");
                }
                None => {}
            }
        }
        if let Some(children) = prop(o, "children") {
            match self.array(file, children) {
                Some((at, a)) => self.routes(at, a, &full, &guards, depth + 1),
                None => self.lost_routes(file, o.span.start, "child routes are made at run time"),
            }
        }
        if let Some(load) = prop(o, "loadChildren")
            && !self.lazy_routes(file, load, &full, &guards, depth)
        {
            self.lost_routes(file, o.span.start, "lazy routes could not be followed");
        }
    }

    fn lazy_routes(
        &mut self,
        file: usize,
        load: &'a Expression<'a>,
        prefix: &str,
        above: &[(Guard, Option<String>)],
        depth: usize,
    ) -> bool {
        let Some((target, name)) = self.lazy(file, load) else {
            return false;
        };
        if let Found::Own(at, name) = self.src.exported(target, &name, 0) {
            match self.src.item(at, name) {
                Some(Item::Value(v)) => {
                    if let Some((at, a)) = self.array(at, v) {
                        self.routes(at, a, prefix, above, depth + 1);
                        return true;
                    }
                }
                Some(Item::Class(_)) => {
                    let module = self.decls.get(&(at, name)).copied();
                    let Some(imports) = module.and_then(|m| prop(m.meta?, "imports")) else {
                        return false;
                    };
                    // `RouterModule.forChild` of the module or of its routing module.
                    let mut files = vec![at];
                    if let Some((_, list)) = self.array(at, imports) {
                        for n in list
                            .elements
                            .iter()
                            .filter_map(|e| identifier(e.as_expression()?))
                        {
                            if let Some(d) = self.decl(at, n) {
                                files.push(d.file);
                            }
                        }
                    }
                    let mut found = false;
                    for at in files {
                        for (at, a) in self.router_arrays(at, "forChild") {
                            self.routes(at, a, prefix, above, depth + 1);
                            found = true;
                        }
                    }
                    return found;
                }
                _ => {}
            }
            return false;
        }
        match self.src.files[target].default_value {
            Some(v) if name == "default" => match self.array(target, v) {
                Some((at, a)) => {
                    self.routes(at, a, prefix, above, depth + 1);
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// Every call of a file, wherever it stands.
    fn calls(&self, file: usize) -> All<'a> {
        let mut all = All::default();
        for statement in self.src.files[file].statements {
            all.visit_statement(statement);
        }
        all
    }

    /// Arrays given to `provideRouter`, `forRoot` or `forChild` in a file.
    fn router_arrays(&self, file: usize, how: &str) -> Vec<(usize, &'a ArrayExpression<'a>)> {
        let calls = self.calls(file).calls;
        let wanted = calls.iter().filter(|c| match &c.callee {
            Expression::Identifier(i) => i.name == how,
            Expression::StaticMemberExpression(m) => {
                m.property.name == how && identifier(&m.object) == Some("RouterModule")
            }
            _ => false,
        });
        wanted
            .filter_map(|c| {
                let first: &'a Expression<'a> = c.arguments.first()?.as_expression()?;
                self.array(file, first)
            })
            .collect()
    }

    /// Routes, then interceptors.
    fn router(&mut self) {
        let files = 0..self.src.files.len();
        for how in ["provideRouter", "forRoot", "forChild"] {
            for file in files.clone() {
                for (at, a) in self.router_arrays(file, how) {
                    if !self.walked.contains(&(std::ptr::from_ref(a) as usize)) {
                        self.routes(at, a, "/", &[], 0);
                    }
                }
            }
        }
        for file in files.clone() {
            let f = &self.src.files[file];
            let typed: Vec<&str> = f
                .types
                .iter()
                .filter(|(_, t)| matches!(**t, "Routes" | "Route"))
                .map(|(name, _)| *name)
                .collect();
            for name in typed {
                let Some(Item::Value(v)) = self.src.item(file, name) else {
                    continue;
                };
                if let Expression::ArrayExpression(a) = v.get_inner_expression()
                    && !self.walked.contains(&(std::ptr::from_ref(&**a) as usize))
                {
                    let reason = "a list of routes is not reached from the router setup";
                    self.lost_routes(file, v.span().start, reason);
                }
            }
        }
        for file in files {
            let all = self.calls(file);
            for call in &all.calls {
                if identifier(&call.callee) != Some("withInterceptors") {
                    continue;
                }
                let Some((at, list)) = call
                    .arguments
                    .first()
                    .and_then(Argument::as_expression)
                    .and_then(|e| self.array(file, e))
                else {
                    continue;
                };
                for (order, element) in list.elements.iter().enumerate() {
                    let name = element.as_expression().and_then(identifier);
                    match name.and_then(|n| Some((n, self.handler(at, n)?))) {
                        Some((name, id)) => {
                            if let Some(node) = self.b.get_mut(&id) {
                                node.facts.insert("interceptor".into(), order.to_string());
                            }
                            self.base(at, name);
                        }
                        None => self.lost_routes(at, 0, "an interceptor could not be followed"),
                    }
                }
            }
            for object in &all.objects {
                if prop(object, "provide").and_then(identifier) == Some("HTTP_INTERCEPTORS")
                    && let Some(d) = prop(object, "useClass")
                        .and_then(identifier)
                        .and_then(|n| self.decl(file, n))
                {
                    let id = self.id_of(&d);
                    if let Some(node) = self.b.get_mut(&id) {
                        node.facts.insert("interceptor".into(), "class".into());
                    }
                }
            }
        }
    }

    /// An interceptor that does `req.clone({ url: `base${req.url}` })`.
    fn base(&mut self, file: usize, name: &str) {
        let Some((at, value)) = self.src.value(file, name) else {
            return;
        };
        for object in below(value).objects {
            let Some(url) = prop(object, "url") else {
                continue;
            };
            for text in self.src.texts(at, None, url, 0) {
                if let Some(base) = text.strip_suffix("{}")
                    && !base.is_empty()
                    && !base.contains("{}")
                {
                    self.bases.insert(base.trim_end_matches('/').to_owned());
                }
            }
        }
    }

    /// The full address of each call with a path, when exactly one base is known.
    fn join(&mut self) {
        let one = match self.bases.len() {
            1 => self.bases.first().cloned(),
            _ => None,
        };
        for (id, path) in &self.sent {
            let Some(node) = self.b.get_mut(id) else {
                continue;
            };
            let url = if path.contains("://") {
                Some(path.clone())
            } else {
                one.as_ref()
                    .filter(|_| path.starts_with('/'))
                    .map(|base| format!("{base}{path}"))
            };
            match url {
                Some(url) => node.facts.insert("url".into(), url),
                None => node.facts.insert(
                    "url_unknown".into(),
                    "no single API address is known".into(),
                ),
            };
        }
    }

    /// The declarations an `imports` or `exports` list brings, and what
    /// comes from packages.
    fn expand(
        &self,
        file: usize,
        e: &'a Expression<'a>,
        ids: &mut BTreeSet<String>,
        external: &mut BTreeSet<String>,
        depth: usize,
    ) {
        if depth > DEPTH {
            return;
        }
        match e.get_inner_expression() {
            Expression::ArrayExpression(a) => {
                for element in &a.elements {
                    let e = match element {
                        ArrayExpressionElement::SpreadElement(s) => Some(&s.argument),
                        other => other.as_expression(),
                    };
                    if let Some(e) = e {
                        self.expand(file, e, ids, external, depth + 1);
                    }
                }
            }
            Expression::Identifier(i) => match self.src.resolve(file, &i.name) {
                Found::Own(at, name) => {
                    match (self.decls.get(&(at, name)), self.src.item(at, name)) {
                        (Some(d), _) if d.kind == Kind::Module => {
                            if let Some(exports) = d.meta.and_then(|m| prop(m, "exports")) {
                                self.expand(at, exports, ids, external, depth + 1);
                            }
                        }
                        (Some(d), _) => {
                            ids.insert(self.id_of(d));
                        }
                        (None, Some(Item::Value(v))) => {
                            self.expand(at, v, ids, external, depth + 1)
                        }
                        _ => {
                            external.insert(i.name.to_string());
                        }
                    }
                }
                Found::Package(..) | Found::Lost => {
                    external.insert(i.name.to_string());
                }
            },
            _ => {
                external.insert("a call or expression".into());
            }
        }
    }

    /// What the template of a component may use.
    fn scope(&self, decl: &Decl<'a>, standalone: bool) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut ids, mut external) = (BTreeSet::new(), BTreeSet::new());
        ids.insert(self.id_of(decl));
        if standalone {
            if let Some(imports) = decl.meta.and_then(|m| prop(m, "imports")) {
                self.expand(decl.file, imports, &mut ids, &mut external, 0);
            }
            return (ids, external);
        }
        let modules = self.decls.values().filter(|d| d.kind == Kind::Module);
        for module in modules {
            let Some(meta) = module.meta else { continue };
            let mut declared = BTreeSet::new();
            let mut other = BTreeSet::new();
            if let Some(list) = prop(meta, "declarations") {
                self.expand(module.file, list, &mut declared, &mut other, 0);
            }
            if declared.contains(&self.id_of(decl)) {
                ids.extend(declared);
                if let Some(imports) = prop(meta, "imports") {
                    self.expand(module.file, imports, &mut ids, &mut external, 0);
                }
            }
        }
        (ids, external)
    }

    /// Declarations of each NgModule, and the question for the template helper.
    fn request(&mut self, project: &Project, app: &App) -> helper::Request {
        let decls: Vec<Decl<'a>> = self.decls.values().copied().collect();
        let mut request = helper::Request {
            root: project.root.clone(),
            compiler: if app.major() >= 22 { 22 } else { 21 },
            declarations: Vec::new(),
            components: Vec::new(),
            emit: false,
        };
        for decl in &decls {
            let id = self.id_of(decl);
            if decl.kind == Kind::Module {
                let (mut ids, mut other) = (BTreeSet::new(), BTreeSet::new());
                if let Some(list) = decl.meta.and_then(|m| prop(m, "declarations")) {
                    self.expand(decl.file, list, &mut ids, &mut other, 0);
                }
                for to in ids {
                    self.b
                        .edge(&id, &to, EdgeKind::Contains, Certainty::Exact, None);
                }
            }
            if !matches!(decl.kind, Kind::Component | Kind::Directive | Kind::Pipe) {
                continue;
            }
            let (inputs, outputs) = bindings(decl.class);
            request.declarations.push(helper::Declaration {
                id: id.clone(),
                name: decl.name.to_owned(),
                component: decl.kind == Kind::Component,
                selector: decl.text("selector"),
                pipe: decl.text("name").filter(|_| decl.kind == Kind::Pipe),
                export_as: decl.text("exportAs"),
                inputs,
                outputs,
                stubbed: false,
                alias: decl.name.to_owned(),
            });
            let written = decl.meta.and_then(|m| prop(m, "standalone"));
            let standalone = match written {
                Some(Expression::BooleanLiteral(b)) => b.value,
                _ => app.major() >= 19,
            };
            if let Some(node) = self.b.get_mut(&id) {
                node.facts
                    .insert("standalone".into(), standalone.to_string());
            }
            if decl.kind != Kind::Component {
                continue;
            }
            let (scope, external) = self.scope(decl, standalone);
            if let Some(node) = self.b.get_mut(&id)
                && !external.is_empty()
            {
                let list: Vec<String> = external.into_iter().collect();
                node.facts.insert("from_packages".into(), list.join(","));
            }
            let template = decl.text("template");
            let template_path = decl.text("templateUrl").map(|url| {
                let folder = folder_of(self.path(decl.file));
                let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
                for part in url.split('/') {
                    match part {
                        "." | "" => {}
                        ".." => {
                            parts.pop();
                        }
                        part => parts.push(part),
                    }
                }
                parts.join("/")
            });
            if template.is_none() && template_path.is_none() {
                self.unknown(&id, "template", "the template is not written as plain text");
                continue;
            }
            request.components.push(helper::Component {
                id,
                template,
                template_path,
                scope: scope.into_iter().collect(),
                scoped: false,
            });
        }
        request
    }

    /// Adds what the compiler read to the graph.
    fn templates(&mut self, templates: &[helper::Template]) {
        for t in templates {
            for used in t.uses.iter().filter(|u| **u != t.id) {
                self.b
                    .edge(&t.id, used, EdgeKind::Uses, Certainty::Exact, None);
            }
            for e in &t.errors {
                let what = format!("template, line {}", e.line);
                self.unknown(&t.id, &what, &format!("template error: {}", e.message));
            }
            for l in &t.listed {
                let what = format!("{}, line {}", l.kind, l.line);
                self.unknown(&t.id, &what, "a template node of a kind that is not read");
            }
            if let Some(node) = self.b.get_mut(&t.id) {
                let read = t.total - t.listed.len();
                node.facts
                    .insert("template_nodes".into(), t.total.to_string());
                node.facts.insert("template_read".into(), read.to_string());
                if !t.pipes.is_empty() {
                    node.facts.insert("other_pipes".into(), t.pipes.join(","));
                }
            }
        }
    }

    fn packages(&mut self, project: &Project, app: &App) {
        let path = format!("{}package.json", app.folder);
        let Some(json) =
            detect::file(project, &path).and_then(|f| serde_json::from_str::<Value>(&f.text).ok())
        else {
            return;
        };
        for (name, asked) in json["dependencies"].as_object().into_iter().flatten() {
            let mut node = Node::new(format!("pkg:{name}"), NodeKind::Package, name, LANGUAGE)
                .fact("version", asked.as_str().unwrap_or_default());
            if STATE.iter().any(|s| name.starts_with(s)) {
                node = node.fact("state", "state library");
            }
            self.b.node(node);
        }
    }
}

/// Names a template can set and listen to.
fn bindings(class: &Class<'_>) -> (Vec<String>, Vec<String>) {
    let (mut inputs, mut outputs) = (Vec::new(), Vec::new());
    for element in &class.body.body {
        let (name, decorators, value) = match element {
            ClassElement::PropertyDefinition(p) => (key(&p.key), &p.decorators, p.value.as_ref()),
            ClassElement::MethodDefinition(m) => (key(&m.key), &m.decorators, None),
            _ => continue,
        };
        let Some(name) = name else { continue };
        for d in decorators {
            let (kind, alias) = match &d.expression {
                Expression::CallExpression(c) => (
                    identifier(&c.callee),
                    c.arguments
                        .first()
                        .and_then(Argument::as_expression)
                        .and_then(text_of),
                ),
                other => (identifier(other), None),
            };
            match kind {
                Some("Input") => inputs.push(alias.unwrap_or_else(|| name.clone())),
                Some("Output") => outputs.push(alias.unwrap_or_else(|| name.clone())),
                _ => {}
            }
        }
        if let Some(Expression::CallExpression(c)) = value {
            let callee = match &c.callee {
                Expression::Identifier(i) => Some(i.name.as_str()),
                Expression::StaticMemberExpression(m) => identifier(&m.object),
                _ => None,
            };
            let name = c
                .arguments
                .iter()
                .filter_map(Argument::as_expression)
                .find_map(|a| match a.get_inner_expression() {
                    Expression::ObjectExpression(o) => prop(o, "alias").and_then(text_of),
                    _ => None,
                })
                .unwrap_or(name);
            match callee {
                Some("input") => inputs.push(name),
                Some("output") => outputs.push(name),
                Some("model") => {
                    outputs.push(format!("{name}Change"));
                    inputs.push(name);
                }
                _ => {}
            }
        }
    }
    (inputs, outputs)
}

/// The graph of the Angular app of the project, or `None` if there is none.
/// `node` is the program that runs the template helper; without it the graph
/// has no template links and says why.
pub fn analyze(project: &Project, node: &Path) -> Option<Analysis> {
    let app = detect::detect(project)?;
    let (own, _) = crate::sources(project, &app);
    let texts: Vec<(&str, &str)> = own
        .iter()
        .filter_map(|p| detect::file(project, p))
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    let allocator = Allocator::default();
    let mut r = Reader {
        src: Sources::parse(&allocator, &texts),
        b: Builder::default(),
        decls: BTreeMap::new(),
        bases: BTreeSet::new(),
        sent: Vec::new(),
        functions: BTreeSet::new(),
        walked: BTreeSet::new(),
    };
    let broken: Vec<&str> = r
        .src
        .files
        .iter()
        .filter(|f| f.broken)
        .map(|f| f.path)
        .collect();
    for path in broken {
        let node = Node::new(format!("u:file:{path}"), NodeKind::Unknown, path, LANGUAGE)
            .fact("reason", "the file has errors and may be read in part only");
        r.b.node(node);
    }
    r.declare();
    for decl in r.decls.values().copied().collect::<Vec<_>>() {
        r.class(decl);
    }
    r.router();
    r.join();
    r.packages(project, &app);
    let request = r.request(project, &app);
    let answer = if app.major() < 21 {
        Err(format!(
            "templates of Angular {} are not read: upgrade a copy to 21 or later with Angular's own migrations first",
            app.version
        ))
    } else {
        helper::read_templates(node, &request)
    };
    let (templates, no_templates) = match answer {
        Ok(reply) => (reply.components, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    r.templates(&templates);
    if let Some(why) = &no_templates {
        let node = Node::new("u:templates", NodeKind::Unknown, "all templates", LANGUAGE)
            .fact("reason", why.clone());
        r.b.node(node);
    }
    Some(Analysis {
        app,
        graph: r.b.finish(),
        templates,
        no_templates,
        request,
    })
}
