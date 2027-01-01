//! The routes of the app, decided once: what is closed in the code written is
//! what the report says is closed. A route object counts only when every part
//! of it is read; a spread or anything unknown closes the page.

use std::collections::{BTreeMap, BTreeSet};

use oxc_ast::AstKind;
use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_span::{GetSpan, Span};

use crate::source::{Sources, key, prop, text_of, type_name};

const KNOWN: [&str; 14] = [
    "path",
    "pathMatch",
    "component",
    "loadComponent",
    "children",
    "loadChildren",
    "redirectTo",
    "canActivate",
    "canActivateChild",
    "canMatch",
    "canLoad",
    "data",
    "resolve",
    "providers",
];
const GUARDS: [&str; 5] = [
    "canActivate",
    "canActivateChild",
    "canMatch",
    "canLoad",
    "canDeactivate",
];
/// What makes an object with a `path` a route.
const ROUTE: [&str; 5] = [
    "component",
    "loadComponent",
    "loadChildren",
    "children",
    "redirectTo",
];

pub(crate) struct Found {
    pub file: usize,
    pub at: u32,
    pub path: String,
    /// Why the page is closed.
    pub closed: Option<String>,
    pub guarded: bool,
}

#[derive(Default)]
pub(crate) struct Table {
    pub found: Vec<Found>,
    /// Text to put in place of what is closed, by file.
    pub edits: BTreeMap<usize, Vec<(Span, String)>>,
}

fn guards(o: &ObjectExpression<'_>) -> bool {
    GUARDS.iter().any(|k| prop(o, k).is_some())
}

fn route_like(o: &ObjectExpression<'_>) -> bool {
    prop(o, "path").is_some() && (ROUTE.iter().any(|k| prop(o, k).is_some()) || guards(o))
}

/// The array an expression stands for, with its file.
fn array<'a>(
    src: &Sources<'a>,
    file: usize,
    e: &'a Expression<'a>,
) -> Option<(usize, &'a ArrayExpression<'a>)> {
    match e.get_inner_expression() {
        Expression::ArrayExpression(a) => Some((file, a)),
        Expression::Identifier(i) => {
            let (at, value) = src.value(file, &i.name)?;
            match value.get_inner_expression() {
                Expression::ArrayExpression(a) => Some((at, a)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Why a route object is not all read.
fn unread<'a>(src: &Sources<'a>, file: usize, o: &'a ObjectExpression<'a>) -> Option<String> {
    for p in &o.properties {
        let ObjectPropertyKind::ObjectProperty(p) = p else {
            return Some("a spread brings in parts that are not read".into());
        };
        let Some(name) = key(&p.key) else {
            return Some("a key made at run time".into());
        };
        if !KNOWN.contains(&name.as_str()) && name != "title" {
            return Some(format!("\"{name}\" of the route is not supported"));
        }
        let value = p.value.get_inner_expression();
        if GUARDS.contains(&name.as_str())
            && !matches!(value, Expression::ArrayExpression(a)
                if !a.elements.iter().any(|e| matches!(e, ArrayExpressionElement::SpreadElement(_))))
        {
            return Some(format!("the list of \"{name}\" is not written out"));
        }
        if name == "children" && array(src, file, &p.value).is_none() {
            return Some("its child routes are not written out".into());
        }
        if name == "resolve"
            && !matches!(value, Expression::ObjectExpression(r)
                if r.properties.iter().all(|p| matches!(p, ObjectPropertyKind::ObjectProperty(_))))
        {
            return Some("its resolvers are not written out".into());
        }
    }
    prop(o, "path")
        .and_then(text_of)
        .is_none()
        .then(|| "its path is not written out".into())
}

/// Whether a value of the route is more than names, literals and functions:
/// `guards[0]`, `pages.home`, `role('admin')`. `children` are read one by one.
fn loads_eagerly(o: &ObjectExpression<'_>) -> bool {
    struct Runs(bool);
    impl<'a> Visit<'a> for Runs {
        fn visit_expression(&mut self, e: &Expression<'a>) {
            // A function runs later, not while the file loads.
            if !matches!(
                e,
                Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
            ) {
                walk::walk_expression(self, e);
            }
        }
        fn enter_node(&mut self, kind: AstKind<'a>) {
            self.0 |= matches!(
                kind,
                AstKind::StaticMemberExpression(_)
                    | AstKind::ComputedMemberExpression(_)
                    | AstKind::PrivateFieldExpression(_)
                    | AstKind::CallExpression(_)
                    | AstKind::NewExpression(_)
                    | AstKind::TaggedTemplateExpression(_)
            );
        }
    }
    o.properties.iter().any(|p| match p {
        ObjectPropertyKind::ObjectProperty(p) if key(&p.key).as_deref() != Some("children") => {
            let mut runs = Runs(false);
            runs.visit_expression(&p.value);
            runs.0
        }
        _ => false,
    })
}

/// Arrays that hold routes, and route values that are not arrays at all.
struct Arrays<'a> {
    file: usize,
    arrays: Vec<(usize, &'a ArrayExpression<'a>)>,
    objects: Vec<(usize, &'a ObjectExpression<'a>)>,
    /// (file, what stands where a list of routes should)
    opaque: Vec<(usize, Span)>,
    /// Names handed to the router, resolved afterwards.
    named: Vec<(usize, &'a Expression<'a>)>,
}

impl<'a> Visit<'a> for Arrays<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        match kind {
            AstKind::VariableDeclarator(d) => {
                let typed = d.type_annotation.as_ref().is_some_and(|t| {
                    matches!(type_name(&t.type_annotation), Some("Routes" | "Route"))
                        && matches!(&t.type_annotation, TSType::TSArrayType(_))
                        || type_name(&t.type_annotation) == Some("Routes")
                });
                if typed && let Some(init) = &d.init {
                    match init.get_inner_expression() {
                        Expression::ArrayExpression(a) => self.arrays.push((self.file, a)),
                        Expression::Identifier(_) => self.named.push((self.file, init)),
                        _ => self.opaque.push((self.file, init.span())),
                    }
                }
            }
            AstKind::ArrayExpression(a) => {
                let routes = a.elements.iter().any(|e| {
                    matches!(e.as_expression(), Some(Expression::ObjectExpression(o)) if route_like(o))
                });
                if routes {
                    self.arrays.push((self.file, a));
                }
            }
            AstKind::ObjectExpression(o) if route_like(o) => self.objects.push((self.file, o)),
            AstKind::CallExpression(c) => {
                if let Expression::Identifier(i) = &c.callee
                    && i.name == "provideRouter"
                    && let Some(first) = c.arguments.first().and_then(Argument::as_expression)
                {
                    match first.get_inner_expression() {
                        Expression::ArrayExpression(a) => self.arrays.push((self.file, a)),
                        Expression::Identifier(_) => self.named.push((self.file, first)),
                        _ => self.opaque.push((self.file, first.span())),
                    }
                }
            }
            _ => {}
        }
    }
}

/// The files a `loadChildren` names.
struct Lazy<'a>(Vec<&'a str>);

impl<'a> Visit<'a> for Lazy<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        if let AstKind::ImportExpression(i) = kind
            && let Expression::StringLiteral(s) = &i.source
            && let Some(from) = s.value.as_str()
        {
            self.0.push(from);
        }
    }
}

fn marker(path: &str, full: bool, why: &str) -> String {
    let quoted = |t: &str| serde_json::to_string(t).unwrap_or_default();
    let full = if full { ", pathMatch: 'full'" } else { "" };
    format!(
        "{{ path: {}{full}, ɵclosed: {} }}",
        quoted(path),
        quoted(why)
    )
}

struct Walk<'a, 'b> {
    src: &'b Sources<'a>,
    table: Table,
    seen: BTreeSet<(usize, u32)>,
    /// Files loaded below a guard.
    below: BTreeSet<usize>,
}

impl<'a> Walk<'a, '_> {
    fn close(&mut self, file: usize, span: Span, path: &str, full: bool, why: &str) {
        self.table
            .edits
            .entry(file)
            .or_default()
            .push((span, marker(path, full, why)));
        self.table.found.push(Found {
            file,
            at: span.start,
            path: path.to_owned(),
            closed: Some(why.to_owned()),
            guarded: false,
        });
    }

    /// A part that runs while the file loads may fail there, for example a
    /// stubbed list read by index: then only this route is closed.
    fn contain(&mut self, file: usize, span: Span, path: &str, full: bool) {
        let closed = marker(path, full, "a part of the route could not be read");
        let edits = self.table.edits.entry(file).or_default();
        edits.push((
            Span::new(span.start, span.start),
            "(() => { try { return ".into(),
        ));
        edits.push((
            Span::new(span.end, span.end),
            format!("; }} catch {{ return {closed}; }} }})()"),
        ));
    }

    fn object(&mut self, file: usize, o: &'a ObjectExpression<'a>, guarded: bool) {
        if !self.seen.insert((file, o.span.start)) {
            return;
        }
        let path = prop(o, "path").and_then(text_of);
        if let Some(why) = unread(self.src, file, o) {
            let full = prop(o, "pathMatch").and_then(text_of).as_deref() == Some("full");
            self.close(file, o.span, path.as_deref().unwrap_or("**"), full, &why);
            return;
        }
        let guarded = guarded || guards(o);
        if loads_eagerly(o) {
            self.contain(
                file,
                o.span,
                path.as_deref().unwrap_or("**"),
                prop(o, "pathMatch").and_then(text_of).as_deref() == Some("full"),
            );
        }
        if ["component", "loadComponent", "redirectTo"]
            .iter()
            .any(|k| prop(o, k).is_some())
        {
            self.table.found.push(Found {
                file,
                at: o.span.start,
                path: path.unwrap_or_default(),
                closed: None,
                guarded: guarded || self.below.contains(&file),
            });
        }
        if let Some((at, a)) = prop(o, "children").and_then(|c| array(self.src, file, c)) {
            self.array(at, a, guarded);
        }
        if (guarded || self.below.contains(&file))
            && let Some(load) = prop(o, "loadChildren")
        {
            let mut lazy = Lazy(Vec::new());
            lazy.visit_expression(load);
            for from in lazy.0 {
                self.below.extend(self.src.module(file, from));
            }
        }
    }

    fn array(&mut self, file: usize, a: &'a ArrayExpression<'a>, guarded: bool) {
        for element in &a.elements {
            let unknown = "what stands here in the list of routes is not read";
            match element {
                ArrayExpressionElement::Elision(_) => {}
                ArrayExpressionElement::SpreadElement(s) => {
                    match array(self.src, file, &s.argument) {
                        Some((at, inner)) => self.array(at, inner, guarded),
                        None => self.close(file, s.span, "**", false, unknown),
                    }
                }
                other => match other.as_expression().map(Expression::get_inner_expression) {
                    Some(Expression::ObjectExpression(o)) => self.object(file, o, guarded),
                    Some(Expression::Identifier(i)) => {
                        match self
                            .src
                            .value(file, &i.name)
                            .map(|(at, v)| (at, v.get_inner_expression()))
                        {
                            Some((at, Expression::ObjectExpression(o))) => {
                                self.object(at, o, guarded);
                            }
                            _ => self.close(file, i.span, "**", false, unknown),
                        }
                    }
                    Some(e) => self.close(file, e.span(), "**", false, unknown),
                    None => {}
                },
            }
        }
    }
}

pub(crate) fn read<'a>(src: &Sources<'a>) -> Table {
    let mut all = Arrays {
        file: 0,
        arrays: Vec::new(),
        objects: Vec::new(),
        opaque: Vec::new(),
        named: Vec::new(),
    };
    for (file, f) in src.files.iter().enumerate() {
        all.file = file;
        for s in f.statements {
            all.visit_statement(s);
        }
    }
    for (file, e) in std::mem::take(&mut all.named) {
        match array(src, file, e) {
            Some(found) => all.arrays.push(found),
            None => all.opaque.push((file, e.span())),
        }
    }
    let mut below = BTreeSet::new();
    // Again until no more files are found below a guard.
    loop {
        let mut walk = Walk {
            src,
            table: Table::default(),
            seen: BTreeSet::new(),
            below: below.clone(),
        };
        // Outer lists first, so that a child is read under the guards above it.
        let inner: BTreeSet<(usize, u32)> = all
            .objects
            .iter()
            .filter_map(|(file, o)| prop(o, "children").and_then(|c| array(src, *file, c)))
            .map(|(file, a)| (file, a.span.start))
            .collect();
        for &(file, a) in &all.arrays {
            if !inner.contains(&(file, a.span.start)) {
                walk.array(file, a, false);
            }
        }
        for &(file, o) in &all.objects {
            walk.object(file, o, false);
        }
        for &(file, span) in &all.opaque {
            let why = "the list of routes is made at run time";
            walk.table
                .edits
                .entry(file)
                .or_default()
                .push((span, format!("[{}]", marker("**", false, why))));
            walk.table.found.push(Found {
                file,
                at: span.start,
                path: "**".into(),
                closed: Some(why.into()),
                guarded: false,
            });
        }
        if walk.below == below {
            return walk.table;
        }
        below = walk.below;
    }
}
