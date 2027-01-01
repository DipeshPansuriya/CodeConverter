//! Which engine holds each table (PLAN-V2 section 4.2). Read from the calls
//! that pick a driver, never from a connection string. What no call says is
//! `unknown`; where the source can run on two engines, both are listed.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::graph::Builder;
use conv_core::model::{FileIndex, SymbolId, SymbolKind};
use tree_sitter::{Node, Parser};

use super::code::{arguments, bare, called, simple, type_arguments};
use super::declare::World;
use super::{source, walk, written};
use crate::csharp::mapped;
use crate::csharp::rules::types::is_type;
use crate::csharp::syntax::string_value;

/// Call that configures a database context, its engine and family.
const ENGINES: &[(&str, &str, &str)] = &[
    ("UseSqlServer", "sqlserver", "relational"),
    ("UseSqlite", "sqlite", "relational"),
    ("UseNpgsql", "postgresql", "relational"),
    ("UseMySql", "mysql", "relational"),
    ("UseMySQL", "mysql", "relational"),
    ("UseOracle", "oracle", "relational"),
    ("UseCosmos", "cosmosdb", "document"),
    ("UseMongoDB", "mongodb", "document"),
    ("UseInMemoryDatabase", "inmemory", "memory"),
];
const CACHES: &[(&str, &str)] = &[
    ("AddStackExchangeRedisCache", "redis"),
    ("AddDistributedSqlServerCache", "sqlserver"),
    ("AddDistributedMemoryCache", "memory"),
];
const UNKNOWN: &str = "unknown";

type Engines = BTreeSet<(&'static str, &'static str)>;
/// Item type and collection names of a member of a class.
type Members<'a> = BTreeMap<(&'a SymbolId, String), (String, BTreeSet<Option<String>>)>;

/// The class declaration around a node, as a type of the project.
fn around<'a>(world: &World<'a, '_>, file: &'a FileIndex, node: Node<'_>) -> Option<&'a SymbolId> {
    file.symbols
        .iter()
        .filter(|s| is_type(s.kind) && s.kind != SymbolKind::Enum)
        .filter(|s| s.span.start_byte <= node.start_byte() && node.end_byte() <= s.span.end_byte)
        .min_by_key(|s| s.span.end_byte - s.span.start_byte)
        .map(|s| world.key(&s.id))
}

/// Before the bodies: members that hold a MongoDB collection, and what the
/// distributed cache runs on.
pub(super) fn bind(world: &mut World<'_, '_>) {
    let mut members: Members<'_> = BTreeMap::new();
    let mut caches = BTreeSet::new();
    for file in world.files.clone() {
        let Some(&(parsed, tree)) = world.parsed.get(file.path.as_str()) else {
            continue;
        };
        let text = parsed.text.as_str();
        if !(text.contains("GetCollection") || text.contains("Cache")) {
            continue;
        }
        for node in walk(tree.root_node()) {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some((_, name)) = called(node) else {
                continue;
            };
            let method = bare(name, text);
            if let Some((_, engine)) = CACHES.iter().find(|(call, _)| *call == method) {
                caches.insert(*engine);
            }
            if method != "GetCollection" {
                continue;
            }
            let (Some(item), Some(owner)) = (
                type_arguments(name).first().copied(),
                around(world, file, node),
            ) else {
                continue;
            };
            let collection = arguments(node).first().and_then(|a| string_value(*a, text));
            if let Some(member) = assigned(node, text) {
                let entry = members.entry((owner, member)).or_default();
                entry.0 = source(item, text).to_owned();
                entry.1.insert(collection);
            }
        }
    }
    for ((owner, member), (item, names)) in members {
        let scope = world.ty(owner).and_then(|t| t.symbol);
        let mut args = vec![written(world.names, &item, scope, 0)];
        // Two names for one member: which one is used is not known.
        if names.len() == 1 {
            args.extend(names.into_iter().flatten().map(|n| simple(&n, Vec::new())));
        }
        world.set_value(owner, member, simple("IMongoCollection", args));
    }
    world.cache = if caches.is_empty() {
        UNKNOWN.to_owned()
    } else {
        caches.into_iter().collect::<Vec<_>>().join(",")
    };
}

/// The field or property that takes the value of this expression.
fn assigned(node: Node<'_>, text: &str) -> Option<String> {
    let parent = node.parent()?;
    match parent.kind() {
        "assignment_expression" => {
            let left = source(parent.child_by_field_name("left")?, text);
            let name = left.strip_prefix("this.").unwrap_or(left);
            (!name.contains('.')).then(|| name.to_owned())
        }
        "variable_declarator" => Some(source(parent.child_by_field_name("name")?, text).to_owned()),
        "arrow_expression_clause" => {
            let property = parent.parent()?;
            (property.kind() == "property_declaration")
                .then(|| property.child_by_field_name("name"))
                .flatten()
                .map(|n| source(n, text).to_owned())
        }
        _ => None,
    }
}

/// The database contexts one engine call is for: the type argument of the
/// registration or options builder around it, or the context it stands in.
fn contexts<'a>(
    world: &World<'a, '_>,
    file: &'a FileIndex,
    call: Node<'_>,
    text: &str,
) -> BTreeSet<&'a SymbolId> {
    let scope = file.symbols.iter().find(|s| is_type(s.kind));
    let mut names = Vec::new();
    let generic = |node: Node<'_>, names: &mut Vec<String>| {
        if node.kind() != "generic_name" {
            return;
        }
        let name = bare(node, text);
        if name.starts_with("AddDbContext") || name == "DbContextOptionsBuilder" {
            names.extend(
                type_arguments(node)
                    .iter()
                    .map(|t| source(*t, text).to_owned()),
            );
        }
    };
    // `new DbContextOptionsBuilder<T>().UseX()` has it inside the chain.
    if let Some(function) = call.child_by_field_name("function") {
        for node in walk(function) {
            generic(node, &mut names);
        }
    }
    let mut at = call.parent();
    while let Some(node) = at {
        if node.kind() == "invocation_expression"
            && let Some((_, name)) = called(node)
        {
            generic(name, &mut names);
        }
        if node.kind() == "class_declaration" {
            break;
        }
        at = node.parent();
    }
    let mut found: BTreeSet<&SymbolId> = names
        .iter()
        .filter_map(|n| written(world.names, n, scope, 0).decl)
        .map(|d| world.key(&d.id))
        .filter(|id| world.is_context(id))
        .collect();
    if found.is_empty() {
        found.extend(around(world, file, call).filter(|id| world.is_context(id)));
    }
    found
}

/// Puts `store` and `family` on every table of a database context.
pub(super) fn engines<'a>(world: &World<'a, '_>, graph: &mut Builder) {
    let mut tied: BTreeMap<&SymbolId, Engines> = BTreeMap::new();
    let mut untied = Engines::new();
    for &file in &world.files {
        let Some(&(parsed, tree)) = world.parsed.get(file.path.as_str()) else {
            continue;
        };
        if !parsed.text.contains(".Use") {
            continue;
        }
        // Every branch of an `#if` is an engine the source can use.
        let (every, optional) = mapped::unconditional(&parsed.text);
        let again = (!optional.is_empty()).then(|| {
            let mut parser = Parser::new();
            parser
                .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
                .ok()?;
            parser.parse(&every, None)
        });
        let again = again.flatten();
        let (tree, text) = match &again {
            Some(tree) => (tree, every.as_str()),
            None => (tree, parsed.text.as_str()),
        };
        for node in walk(tree.root_node()) {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some((_, name)) = called(node) else {
                continue;
            };
            let method = bare(name, text);
            let Some(&(_, engine, family)) = ENGINES.iter().find(|e| e.0 == method) else {
                continue;
            };
            let found = contexts(world, file, node, text);
            if found.is_empty() {
                untied.insert((engine, family));
            }
            for context in found {
                tied.entry(context).or_default().insert((engine, family));
            }
        }
    }
    // The sets of a context are also the sets of those derived from it.
    let mut tables: BTreeMap<String, Engines> = BTreeMap::new();
    let mut roots = BTreeSet::new();
    let ids: Vec<&SymbolId> = world.all_types().map(|(&id, _)| id).collect();
    for id in ids {
        if !world.is_context(id) {
            continue;
        }
        let engines = tied.get(id).cloned().unwrap_or_default();
        for ty in world.with_bases(id) {
            for set in ty.values.values().filter(|v| v.name == "DbSet") {
                let entity = set.args.first().and_then(|a| a.decl);
                let Some(table) = entity.and_then(|e| world.tables.get(world.key(&e.id))) else {
                    continue;
                };
                tables.entry(table.clone()).or_default().extend(&engines);
                if let Some(symbol) = ty.symbol {
                    roots.insert(world.key(&symbol.id));
                }
            }
        }
    }
    // An engine that names no context belongs to the only one there is.
    if roots.len() == 1 {
        for engines in tables.values_mut() {
            engines.extend(&untied);
        }
    }
    for table in world.tables.values() {
        let engines = tables.get(table).cloned().unwrap_or_default();
        let joined = |values: BTreeSet<&str>| {
            if values.is_empty() {
                UNKNOWN.to_owned()
            } else {
                values.into_iter().collect::<Vec<_>>().join(",")
            }
        };
        if let Some(node) = graph.get_mut(&format!("table:{table}")) {
            let store = joined(engines.iter().map(|e| e.0).collect());
            let family = joined(engines.iter().map(|e| e.1).collect());
            node.facts.insert("store".into(), store);
            node.facts.insert("family".into(), family);
        }
    }
}
