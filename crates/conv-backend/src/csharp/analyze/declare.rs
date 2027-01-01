//! First pass: nodes for files, types and functions, and what the second pass
//! needs to type a name: members, base types, extension methods, registrations,
//! request handlers and database sets.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::graph::{Builder, Certainty, EdgeKind, Node as GraphNode, NodeKind};
use conv_core::model::{FileIndex, SourceFile, Symbol, SymbolId, SymbolKind};
use tree_sitter::{Node, Tree};

use crate::csharp::index::NO_BODY;

use super::{
    LANGUAGE, Names, Parsed, Ty, by_path, children, function_id, indexed, source, type_id, walk,
    written,
};

/// Base classes and interfaces followed, so that a cycle of them ends.
const BASES: usize = 32;

#[derive(Default)]
pub(super) struct Type<'a> {
    pub(super) symbol: Option<&'a Symbol>,
    pub(super) path: &'a str,
    /// Fields, properties and primary constructor parameters.
    pub(super) values: BTreeMap<String, Ty<'a>>,
    pub(super) methods: BTreeMap<&'a str, Vec<&'a Symbol>>,
    pub(super) constructors: Vec<&'a Symbol>,
    /// Constructor parameters, primary and written.
    takes: Vec<Ty<'a>>,
    pub(super) bases: Vec<Ty<'a>>,
    record: bool,
}

pub(super) struct Extension<'a> {
    pub(super) method: &'a Symbol,
    pub(super) this: Ty<'a>,
}

pub(super) struct World<'a, 'n> {
    pub(super) names: &'n Names<'a>,
    pub(super) files: Vec<&'a FileIndex>,
    pub(super) parsed: Parsed<'n>,
    /// By symbol id; the parts of a partial type share the first part's entry.
    types: BTreeMap<&'a SymbolId, Type<'a>>,
    part_of: BTreeMap<&'a SymbolId, &'a SymbolId>,
    /// Types that name a type as a base.
    derived: BTreeMap<&'a SymbolId, BTreeSet<&'a SymbolId>>,
    /// Service type to the classes registered for it.
    pub(super) registered: BTreeMap<&'a SymbolId, BTreeSet<&'a SymbolId>>,
    /// Request type to the types that handle it.
    pub(super) handlers: BTreeMap<&'a SymbolId, BTreeSet<&'a SymbolId>>,
    pub(super) extensions: BTreeMap<&'a str, Vec<Extension<'a>>>,
    /// Entity type to its table.
    pub(super) tables: BTreeMap<&'a SymbolId, String>,
    /// What the distributed cache runs on.
    pub(super) cache: String,
}

impl<'a> World<'a, '_> {
    /// The source text of a span of a file that was read.
    pub(super) fn text(&self, path: &str, (start, end): (usize, usize)) -> Option<&str> {
        self.parsed
            .get(path)
            .and_then(|(file, _)| file.text.get(start..end))
    }

    pub(super) fn key(&self, id: &'a SymbolId) -> &'a SymbolId {
        self.part_of.get(id).copied().unwrap_or(id)
    }

    pub(super) fn ty(&self, id: &SymbolId) -> Option<&Type<'a>> {
        let id = self.part_of.get(id).copied().unwrap_or(id);
        self.types.get(id)
    }

    pub(super) fn set_value(&mut self, id: &'a SymbolId, name: String, ty: Ty<'a>) {
        let id = self.key(id);
        if let Some(found) = self.types.get_mut(id) {
            found.values.insert(name, ty);
        }
    }

    /// The type and the project types it derives from, nearest first.
    pub(super) fn with_bases(&self, id: &'a SymbolId) -> Vec<&Type<'a>> {
        let mut seen = vec![self.key(id)];
        let mut at = 0;
        while at < seen.len() && seen.len() < BASES {
            let bases = self.types.get(seen[at]).map_or(&[][..], |t| &t.bases);
            for base in bases.iter().filter_map(|b| b.decl) {
                let base = self.key(&base.id);
                if !seen.contains(&base) {
                    seen.push(base);
                }
            }
            at += 1;
        }
        seen.iter().filter_map(|id| self.types.get(id)).collect()
    }

    /// Whether it, or a type it derives from, has a base of this name.
    pub(super) fn has_base(&self, id: &'a SymbolId, matches: impl Fn(&str) -> bool) -> bool {
        self.with_bases(id)
            .iter()
            .any(|t| t.bases.iter().any(|b| matches(&b.name)))
    }

    pub(super) fn is_context(&self, id: &'a SymbolId) -> bool {
        self.has_base(id, |b| b.ends_with("DbContext"))
    }

    /// Every project type below this one.
    pub(super) fn below(&self, id: &'a SymbolId) -> Vec<&'a SymbolId> {
        let mut seen = BTreeSet::new();
        let mut work = vec![self.key(id)];
        while let Some(at) = work.pop() {
            for &child in self.derived.get(at).into_iter().flatten() {
                if seen.insert(child) {
                    work.push(child);
                }
            }
        }
        seen.into_iter().collect()
    }

    pub(super) fn all_types(&self) -> impl Iterator<Item = (&&'a SymbolId, &Type<'a>)> {
        self.types.iter()
    }
}

fn container(symbol: &Symbol) -> String {
    symbol.namespace.clone()
}

fn short(symbol: &Symbol) -> String {
    let id = &symbol.id.0;
    let name = id.split_once('#').map_or(symbol.name.as_str(), |(_, n)| n);
    name.rsplit_once('~').map_or(name, |(n, _)| n).to_owned()
}

/// The number of statements below a declaration; an expression body is one.
fn statements(node: Node<'_>) -> usize {
    let count = walk(node)
        .into_iter()
        .filter(|n| n.kind().ends_with("_statement") && n.kind() != "global_statement")
        .count();
    let arrow = children(node)
        .iter()
        .any(|c| c.kind() == "arrow_expression_clause");
    count + usize::from(arrow)
}

/// The declaration nodes of one file by the byte they start at and end at.
pub(super) fn by_span(tree: &Tree) -> BTreeMap<(usize, usize), Node<'_>> {
    let mut found = BTreeMap::new();
    for node in walk(tree.root_node()) {
        if node.is_named() {
            // The outermost node of a span is the declaration.
            found
                .entry((node.start_byte(), node.end_byte()))
                .or_insert(node);
        }
    }
    found
}

pub(super) fn parameters<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let list = node.child_by_field_name("parameters").or_else(|| {
        children(node)
            .into_iter()
            .find(|c| c.kind() == "parameter_list")
    });
    list.map_or_else(Vec::new, |l| {
        children(l)
            .into_iter()
            .filter(|c| c.kind() == "parameter")
            .collect()
    })
}

pub(super) fn declare<'a, 'n>(
    names: &'n Names<'a>,
    files: &'a [FileIndex],
    parsed: &'n [(&'n SourceFile, Tree)],
    graph: &mut Builder,
) -> World<'a, 'n> {
    let parsed = by_path(parsed);
    let mut world = World {
        names,
        files: indexed(files, &parsed),
        parsed,
        types: BTreeMap::new(),
        part_of: BTreeMap::new(),
        derived: BTreeMap::new(),
        registered: BTreeMap::new(),
        handlers: BTreeMap::new(),
        extensions: BTreeMap::new(),
        tables: BTreeMap::new(),
        cache: String::new(),
    };
    let mut partial: BTreeMap<(String, String), &SymbolId> = BTreeMap::new();
    let namespaces: BTreeSet<&str> = world
        .files
        .iter()
        .flat_map(|f| f.symbols.iter().map(|s| s.namespace.as_str()))
        .filter(|n| !n.is_empty())
        .collect();
    for namespace in &namespaces {
        let id = format!("ns:{namespace}");
        graph.node(GraphNode::new(id, NodeKind::Module, *namespace, LANGUAGE));
    }
    for file in world.files.clone() {
        let Some(&(_, tree)) = world.parsed.get(file.path.as_str()) else {
            continue;
        };
        let spans = by_span(tree);
        let id = format!("file:{}", file.path);
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        let node = GraphNode::new(id.clone(), NodeKind::File, name, LANGUAGE).at(&file.path, 1);
        graph.node(node);
        if tree.root_node().has_error() {
            let unknown = graph.node(
                GraphNode::new(format!("u:{id}"), NodeKind::Unknown, "syntax", LANGUAGE)
                    .fact("reason", "syntax errors: parts of this file are not read"),
            );
            let why = Some("syntax errors");
            graph.edge(&id, &unknown, EdgeKind::Contains, Certainty::Unknown, why);
        }
        for import in &file.imports {
            let name = import.strip_prefix("global ").unwrap_or(import);
            if namespaces.contains(name) {
                let to = format!("ns:{name}");
                graph.edge(&id, &to, EdgeKind::Imports, Certainty::Exact, None);
            }
        }
        for symbol in &file.symbols {
            let declared = spans
                .get(&(symbol.span.start_byte, symbol.span.end_byte))
                .copied();
            if crate::csharp::rules::types::is_type(symbol.kind) {
                let full = (symbol.namespace.clone(), short(symbol));
                let first = if symbol.modifiers.iter().any(|m| m == "partial") {
                    *partial.entry(full).or_insert(&symbol.id)
                } else {
                    &symbol.id
                };
                if first != &symbol.id {
                    world.part_of.insert(&symbol.id, first);
                } else {
                    let node =
                        GraphNode::new(type_id(first), NodeKind::Type, short(symbol), LANGUAGE)
                            .inside(container(symbol))
                            .at(&file.path, symbol.span.start_line);
                    let node = graph.node(node);
                    graph.edge(&id, &node, EdgeKind::Contains, Certainty::Exact, None);
                    if !symbol.namespace.is_empty() {
                        let ns = format!("ns:{}", symbol.namespace);
                        graph.edge(&ns, &node, EdgeKind::Contains, Certainty::Exact, None);
                    }
                }
                add_type(&mut world, file, symbol, first, declared);
            }
        }
        for symbol in &file.symbols {
            let kind = match symbol.kind {
                SymbolKind::Method => "method",
                SymbolKind::Constructor => "constructor",
                SymbolKind::Function => "function",
                SymbolKind::Accessor => "accessor",
                SymbolKind::Endpoint => "endpoint",
                _ => "",
            };
            let declared = spans
                .get(&(symbol.span.start_byte, symbol.span.end_byte))
                .copied();
            let parent = symbol.parent.as_ref().map(|p| world.key(p));
            if let Some(parent) = parent
                && let Some(ty) = world.types.get_mut(parent)
            {
                match symbol.kind {
                    SymbolKind::Method => {
                        ty.methods.entry(&symbol.name).or_default().push(symbol);
                    }
                    SymbolKind::Constructor if !symbol.modifiers.iter().any(|m| m == "static") => {
                        ty.constructors.push(symbol);
                        for param in &symbol.params {
                            let t = written(names, &param.type_name, Some(symbol), 0);
                            ty.takes.push(t);
                        }
                    }
                    SymbolKind::Field | SymbolKind::Property => {
                        if let Some(written_type) = &symbol.type_name {
                            let t = written(names, written_type, Some(symbol), 0);
                            ty.values.insert(symbol.name.clone(), t);
                        }
                    }
                    _ => {}
                }
            }
            if kind.is_empty() {
                continue;
            }
            let count = declared.map_or(0, statements);
            let mut node = GraphNode::new(
                function_id(&symbol.id),
                NodeKind::Function,
                short(symbol),
                LANGUAGE,
            )
            .inside(container(symbol))
            .at(&file.path, symbol.span.start_line)
            .fact("symbol", kind)
            .fact("statements", count.to_string());
            if symbol.modifiers.iter().any(|m| m == NO_BODY) {
                node = node.fact("declaration", "no body");
            }
            if let Some(written_type) = &symbol.type_name {
                node.type_ref = Some(conv_core::graph::TypeRef {
                    name: written_type.clone(),
                    source: conv_core::graph::TypeSource::Declared,
                });
            }
            let node = graph.node(node);
            let owner = parent.map_or_else(|| id.clone(), type_id);
            graph.edge(&owner, &node, EdgeKind::Contains, Certainty::Exact, None);
            if symbol.kind == SymbolKind::Method
                && let Some(declared) = declared
                && let Some(first) = parameters(declared).first()
                && children(*first)
                    .iter()
                    .any(|c| c.kind() == "modifier" && source_of(&world, file, *c) == "this")
                && let Some(param) = symbol.params.first()
            {
                let this = written(names, &param.type_name, Some(symbol), 0);
                world
                    .extensions
                    .entry(&symbol.name)
                    .or_default()
                    .push(Extension {
                        method: symbol,
                        this,
                    });
            }
        }
    }
    relate(&mut world, graph);
    world
}

fn source_of<'p>(world: &World<'_, 'p>, file: &FileIndex, node: Node<'_>) -> &'p str {
    let parsed = world.parsed.get(file.path.as_str());
    parsed.map_or("", |&(f, _)| source(node, &f.text))
}

fn add_type<'a>(
    world: &mut World<'a, '_>,
    file: &'a FileIndex,
    symbol: &'a Symbol,
    first: &'a SymbolId,
    declared: Option<Node<'_>>,
) {
    let names = world.names;
    let primary: Vec<(String, String)> = declared.map_or_else(Vec::new, |node| {
        parameters(node)
            .into_iter()
            .map(|p| {
                let field = |name| {
                    p.child_by_field_name(name)
                        .map_or("", |n| source_of(world, file, n))
                        .to_owned()
                };
                (field("name"), field("type"))
            })
            .collect()
    });
    let ty = world.types.entry(first).or_default();
    if ty.symbol.is_none() {
        ty.symbol = Some(symbol);
        ty.path = &file.path;
    }
    ty.record |= symbol.kind == SymbolKind::Record;
    for base in &symbol.bases {
        // `Base(arguments)` of a primary constructor names `Base`.
        let base = match base.split_once('(') {
            Some((name, _)) => name,
            None => base,
        };
        ty.bases.push(written(names, base, Some(symbol), 0));
    }
    for (name, type_name) in primary {
        let t = written(names, &type_name, Some(symbol), 0);
        ty.takes.push(t.clone());
        ty.values.insert(name, t);
    }
}

/// Base types, request handlers, database sets and registrations.
fn relate(world: &mut World<'_, '_>, graph: &mut Builder) {
    let ids: Vec<_> = world.types.keys().copied().collect();
    for &id in &ids {
        let bases = world.types[id].bases.clone();
        for base in bases {
            if let Some(decl) = base.decl {
                let decl = world.key(&decl.id);
                if decl != id {
                    world.derived.entry(decl).or_default().insert(id);
                }
            } else if matches!(
                base.name.as_str(),
                "IRequestHandler" | "INotificationHandler" | "IStreamRequestHandler"
            ) && let Some(request) = base.args.first().and_then(|a| a.decl)
            {
                let request = world.key(&request.id);
                world.handlers.entry(request).or_default().insert(id);
            }
        }
    }
    for &id in &ids {
        if !world.is_context(id) {
            continue;
        }
        let sets: Vec<_> = world.types[id]
            .values
            .iter()
            .filter(|(_, t)| t.name == "DbSet")
            .filter_map(|(name, t)| Some((name.clone(), t.args.first()?.decl?)))
            .collect();
        for (name, entity) in sets {
            let entity = world.key(&entity.id);
            world.tables.entry(entity).or_insert(name);
        }
    }
    declare_tables(world, graph);
}

/// `[Table("x")]` and `Entity<T>()...ToTable("x")` name a table; without them
/// the set's name is taken, as Entity Framework does.
fn declare_tables(world: &mut World<'_, '_>, graph: &mut Builder) {
    let literal = |text: &str| {
        let inner = text.split_once('"')?.1;
        Some(inner.split_once('"')?.0.to_owned())
    };
    let mut named = BTreeMap::new();
    for (&id, ty) in &world.types {
        let attributes = ty.symbol.map_or(&[][..], |s| &s.attributes);
        let table = crate::csharp::rules::types::attribute_list(attributes)
            .into_iter()
            .find(|(name, _)| name == "Table")
            .and_then(|(_, arguments)| arguments.into_iter().next()?.value);
        if let Some(table) = table {
            named.insert(id, table);
        }
    }
    for file in &world.files {
        let Some(&(text, tree)) = world.parsed.get(file.path.as_str()) else {
            continue;
        };
        if !text.text.contains("ToTable") {
            continue;
        }
        for node in walk(tree.root_node()) {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some(called) = node.child_by_field_name("function") else {
                continue;
            };
            let name = called.child_by_field_name("name");
            if name.is_none_or(|n| source(n, &text.text) != "ToTable") {
                continue;
            }
            // The nearest `Entity<T>` in the chain or around it.
            let mut at = Some(node);
            let entity = loop {
                let Some(node) = at else { break None };
                let start = source(node, &text.text);
                if let Some((_, rest)) = start.split_once("Entity<")
                    && let Some((entity, _)) = rest.split_once('>')
                {
                    break Some(entity.to_owned());
                }
                at = node.parent();
            };
            let value = node
                .child_by_field_name("arguments")
                .and_then(|a| literal(source(a, &text.text)));
            let scope = file.symbols.first();
            if let (Some(entity), Some(table)) = (entity, value)
                && let Some(decl) = written(world.names, &entity, scope, 0).decl
            {
                named.insert(world.key(&decl.id), table);
            }
        }
    }
    for (id, table) in named.iter().map(|(&id, t)| (id, t.clone())) {
        world.tables.insert(id, table);
    }
    for (&id, table) in &world.tables {
        let Some(symbol) = world.types.get(id).and_then(|t| t.symbol) else {
            continue;
        };
        let path = world.types[id].path;
        let entity = graph.node(
            GraphNode::new(
                format!("e:{}", id.0),
                NodeKind::Entity,
                short(symbol),
                LANGUAGE,
            )
            .inside(container(symbol))
            .at(path, symbol.span.start_line),
        );
        let table_id = graph.node(GraphNode::new(
            format!("table:{table}"),
            NodeKind::Table,
            table.as_str(),
            LANGUAGE,
        ));
        let (certainty, why) = if named.contains_key(id) {
            (Certainty::Exact, None)
        } else {
            (Certainty::Inferred, Some("table named after its set"))
        };
        graph.edge(&entity, &table_id, EdgeKind::MapsTo, certainty, why);
        let ty = type_id(id);
        graph.edge(&ty, &entity, EdgeKind::MapsTo, Certainty::Exact, None);
    }
}

/// Providers, their implementations and who takes them in a constructor. Runs
/// after the registrations of the second pass are known.
pub(super) fn injections(world: &World<'_, '_>, graph: &mut Builder) {
    for (&id, ty) in world.all_types() {
        // A record's parameters are data, not services.
        if ty.record {
            continue;
        }
        for taken in ty.takes.iter().filter_map(|t| t.decl) {
            let service = world.key(&taken.id);
            let registered = world.registered.contains_key(service);
            let interface = taken.kind == SymbolKind::Interface;
            if !(registered || interface || world.is_context(service)) {
                continue;
            }
            let provider = provider(world, graph, service);
            let certainty = if registered {
                Certainty::Exact
            } else {
                Certainty::Inferred
            };
            let why = (!registered).then_some("no registration found for it");
            graph.edge(
                &provider,
                &type_id(id),
                EdgeKind::InjectedInto,
                certainty,
                why,
            );
        }
    }
}

/// The node of a service type of the project, with its implementations.
pub(super) fn provider<'a>(
    world: &World<'a, '_>,
    graph: &mut Builder,
    service: &'a SymbolId,
) -> String {
    let id = format!("p:{}", service.0);
    if graph.has(&id) {
        return id;
    }
    let Some(symbol) = world.ty(service).and_then(|t| t.symbol) else {
        return id;
    };
    graph.node(
        GraphNode::new(id.clone(), NodeKind::Provider, short(symbol), LANGUAGE)
            .inside(container(symbol)),
    );
    match world.registered.get(service) {
        Some(classes) => {
            for class in classes {
                let to = type_id(class);
                graph.edge(&id, &to, EdgeKind::ImplementedBy, Certainty::Exact, None);
            }
        }
        None => {
            let why = Some("the class derives from it; no registration found");
            for class in world.below(service) {
                let to = type_id(class);
                graph.edge(&id, &to, EdgeKind::ImplementedBy, Certainty::Inferred, why);
            }
        }
    }
    id
}
