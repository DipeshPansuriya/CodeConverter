//! Changes that would be lost (rule 2.8, W005; GAPS C2, C11). C# hands out a
//! stored object itself; the written function returns a copy of it, so a
//! caller that changes the result changes nothing. Nothing is redesigned here:
//! the functions are named, and such a caller is not converted.
//!
//! Read over the whole project, with the call graph of `analyze` to find the
//! callers. Where the graph does not tell which function a call reaches, or
//! what a caller does with the result cannot be followed, that is said.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use conv_core::graph::{Certainty, EdgeKind};
use conv_core::model::{Plan, Project, Symbol, SymbolId, SymbolKind};
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser, Tree};

use super::body::{MUTATORS, children, walk};
use crate::csharp::{analyze, index, syntax};

/// The setting that holds the table, in one file of the project.
pub(in crate::csharp) const COPIES: &str = "copies";

/// A function that returns a copy of a stored object.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Returned {
    /// `Type.Name`.
    pub(super) name: String,
    /// Callers that change what they get.
    pub(super) changes: BTreeSet<String>,
    /// Callers of which it cannot be told.
    pub(super) unclear: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Copies {
    pub(in crate::csharp) returned: BTreeMap<SymbolId, Returned>,
    /// Per caller: the functions whose result it changes.
    pub(super) changers: BTreeMap<SymbolId, BTreeSet<String>>,
    /// Per caller: every one of them that it calls.
    pub(super) calls: BTreeMap<SymbolId, BTreeSet<String>>,
}

impl Copies {
    pub(super) fn read(plan: &Plan) -> Self {
        let mut kept = plan.files.iter().filter_map(|f| f.settings.get(COPIES));
        kept.next()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default()
    }

    pub(super) fn changes(&self, caller: &SymbolId) -> bool {
        self.changers.contains_key(caller)
    }
}

/// Calls on a stored list or query whose result is still the stored objects.
const HANDS_ON: &[&str] = &[
    "AsEnumerable",
    "AsQueryable",
    "Cast",
    "Distinct",
    "ElementAt",
    "Find",
    "FindAsync",
    "First",
    "FirstAsync",
    "FirstOrDefault",
    "FirstOrDefaultAsync",
    "GetValueOrDefault",
    "Include",
    "Last",
    "LastOrDefault",
    "Max",
    "MaxBy",
    "Min",
    "MinBy",
    "OfType",
    "OrderBy",
    "OrderByDescending",
    "Reverse",
    "Single",
    "SingleAsync",
    "SingleOrDefault",
    "SingleOrDefaultAsync",
    "Skip",
    "Take",
    "ThenBy",
    "ThenInclude",
    "ToArray",
    "ToArrayAsync",
    "ToList",
    "ToListAsync",
    "Where",
];
/// Calls on a result that change nothing and hand nothing of it on.
const READS: &[&str] = &[
    "All",
    "Any",
    "Contains",
    "Count",
    "Equals",
    "GetHashCode",
    "Sum",
    "ToString",
];
/// Return types that are copied in C# too, or are no object of the project.
const VALUES: &[&str] = &[
    "ActionResult",
    "DateOnly",
    "DateTime",
    "DateTimeOffset",
    "Decimal",
    "Double",
    "Guid",
    "IActionResult",
    "IResult",
    "Int32",
    "Int64",
    "String",
    "Task",
    "TimeOnly",
    "TimeSpan",
    "ValueTask",
    "bool",
    "byte",
    "char",
    "decimal",
    "double",
    "float",
    "int",
    "long",
    "object",
    "short",
    "string",
    "uint",
    "ulong",
    "void",
];
/// A field of one of these has no method of the project.
const COLLECTIONS: &[&str] = &[
    "Dictionary",
    "HashSet",
    "ICollection",
    "IDictionary",
    "IEnumerable",
    "IList",
    "IReadOnlyList",
    "List",
    "Queue",
    "Stack",
];

struct Function<'s, 't> {
    symbol: &'s Symbol,
    node: Node<'t>,
    text: &'s str,
    /// Fields and properties of its class, with the written type.
    fields: BTreeMap<&'s str, &'s str>,
    class: &'s str,
    /// The node each node of the function is in, by its id: `Node::parent`
    /// starts from the root, which a long chain cannot afford.
    parents: HashMap<usize, Node<'t>>,
}

fn parents(node: Node<'_>) -> HashMap<usize, Node<'_>> {
    let mut found = HashMap::new();
    for parent in walk(node) {
        found.extend(children(parent).into_iter().map(|c| (c.id(), parent)));
    }
    found
}

fn text<'s>(source: &'s str, node: Node<'_>) -> &'s str {
    source.get(node.byte_range()).unwrap_or("")
}

fn head(written: &str) -> &str {
    let written = written.trim().trim_end_matches('?');
    written.split('<').next().unwrap_or(written)
}

/// The name of the method a call names, and what it is called on.
fn called<'t>(source: &str, call: Node<'t>) -> Option<(Option<Node<'t>>, String)> {
    let function = call.child_by_field_name("function")?;
    let (on, name) = match function.kind() {
        "member_access_expression" => (
            function.child_by_field_name("expression"),
            function.child_by_field_name("name")?,
        ),
        _ => (None, function),
    };
    let name = text(source, name);
    Some((on, name.split('<').next().unwrap_or(name).to_owned()))
}

impl<'s, 't> Function<'s, 't> {
    /// Whether the expression is a stored object, or one of its parts.
    fn stored(&self, node: Node<'t>, locals: &BTreeSet<&str>, found: &Returns<'_>) -> bool {
        let again = |n: Option<Node<'t>>| n.is_some_and(|n| self.stored(n, locals, found));
        match node.kind() {
            "identifier" => {
                let name = text(self.text, node);
                locals.contains(name) || self.fields.contains_key(name)
            }
            "member_access_expression" => {
                let inner = node.child_by_field_name("expression");
                if inner.is_some_and(|i| text(self.text, i) == "this") {
                    let name = node.child_by_field_name("name");
                    return name.is_some_and(|n| self.fields.contains_key(text(self.text, n)));
                }
                again(inner)
            }
            "element_access_expression" => again(node.child_by_field_name("expression")),
            "conditional_access_expression" => again(node.child_by_field_name("condition")),
            "invocation_expression" => {
                let Some((on, name)) = called(self.text, node) else {
                    return false;
                };
                found.reaches(self, on, &name) || (HANDS_ON.contains(&name.as_str()) && again(on))
            }
            "await_expression" | "parenthesized_expression" | "postfix_unary_expression" => {
                again(node.named_child(0))
            }
            "conditional_expression" => {
                again(node.child_by_field_name("consequence"))
                    || again(node.child_by_field_name("alternative"))
            }
            "binary_expression" if syntax::operator_token(node) == "??" => {
                again(node.child_by_field_name("left")) || again(node.child_by_field_name("right"))
            }
            _ => false,
        }
    }

    /// The local names that hold a stored object, or one that was stored.
    fn aliases(&self, found: &Returns<'_>) -> BTreeSet<&'s str> {
        let mut locals: BTreeSet<&'s str> = BTreeSet::new();
        loop {
            let before = locals.len();
            for node in walk(self.node) {
                match node.kind() {
                    "variable_declarator" => {
                        let value = children(node).into_iter().nth(1);
                        if let Some(name) = node.child_by_field_name("name")
                            && value.is_some_and(|v| self.stored(v, &locals, found))
                        {
                            locals.insert(text(self.text, name));
                        }
                    }
                    "foreach_statement" => {
                        let right = node.child_by_field_name("right");
                        if let Some(left) = node.child_by_field_name("left")
                            && right.is_some_and(|r| self.stored(r, &locals, found))
                        {
                            locals.insert(text(self.text, left));
                        }
                    }
                    "assignment_expression" => {
                        let (Some(left), Some(right)) = (
                            node.child_by_field_name("left"),
                            node.child_by_field_name("right"),
                        ) else {
                            continue;
                        };
                        // `x = stored;` and `stored[k] = x;`
                        if left.kind() == "identifier" && self.stored(right, &locals, found) {
                            locals.insert(text(self.text, left));
                        }
                        if right.kind() == "identifier" && self.stored(left, &locals, found) {
                            locals.insert(text(self.text, right));
                        }
                    }
                    // `stored.Add(x);` and `stored.TryGetValue(k, out var x)`.
                    "invocation_expression" => {
                        let Some((Some(on), name)) = called(self.text, node) else {
                            continue;
                        };
                        if !self.stored(on, &locals, found) {
                            continue;
                        }
                        let keeps = matches!(name.as_str(), "Add" | "TryAdd" | "Push" | "Enqueue");
                        let gives = name.starts_with("Try");
                        let arguments = node.child_by_field_name("arguments");
                        for argument in arguments.map(children).unwrap_or_default() {
                            let out = argument
                                .children(&mut argument.walk())
                                .any(|c| text(self.text, c) == "out");
                            let Some(value) = argument.named_child(0) else {
                                continue;
                            };
                            if out && gives {
                                let name = value.child_by_field_name("name").unwrap_or(value);
                                locals.insert(text(self.text, name));
                            } else if keeps && value.kind() == "identifier" {
                                locals.insert(text(self.text, value));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if locals.len() == before {
                return locals;
            }
        }
    }

    /// What this function hands back.
    fn answers(&self) -> Vec<Node<'t>> {
        let body = self.node.child_by_field_name("body").unwrap_or(self.node);
        if body.kind() == "arrow_expression_clause" {
            return body.named_child(0).into_iter().collect();
        }
        walk(body)
            .into_iter()
            .filter(|n| n.kind() == "return_statement")
            .filter_map(|n| n.named_child(0))
            .collect()
    }

    /// What is done with the value of `node`.
    fn follows(&self, node: Node<'t>, seen: &mut BTreeSet<&'s str>) -> Use {
        let mut value = node;
        let mut part = false;
        while let Some(&parent) = self.parents.get(&value.id()) {
            match parent.kind() {
                "await_expression" | "parenthesized_expression" | "postfix_unary_expression"
                    if !matches!(syntax::operator_token(parent), "++" | "--") =>
                {
                    value = parent;
                }
                "member_access_expression"
                    if parent.child_by_field_name("expression") == Some(value) =>
                {
                    let name = parent
                        .child_by_field_name("name")
                        .map_or("", |n| text(self.text, n));
                    let call = self.parents.get(&parent.id()).copied().filter(|p| {
                        p.kind() == "invocation_expression"
                            && p.child_by_field_name("function") == Some(parent)
                    });
                    match call {
                        Some(_) if MUTATORS.contains(&name) => return Use::Changes,
                        Some(_) if READS.contains(&name) => return Use::Reads,
                        Some(call) if HANDS_ON.contains(&name) => value = call,
                        // Its own method may change it.
                        Some(_) => return Use::Unclear,
                        None => value = parent,
                    }
                    part = true;
                }
                "element_access_expression" | "conditional_access_expression" => {
                    value = parent;
                    part = true;
                }
                "assignment_expression" => {
                    let left = parent.child_by_field_name("left");
                    if left == Some(value) {
                        return if part { Use::Changes } else { Use::Reads };
                    }
                    return match left {
                        Some(left) if left.kind() == "identifier" => {
                            self.alias(text(self.text, left), seen)
                        }
                        _ => Use::Unclear,
                    };
                }
                "prefix_unary_expression" | "postfix_unary_expression" => {
                    return if matches!(syntax::operator_token(parent), "++" | "--") {
                        Use::Changes
                    } else {
                        Use::Reads
                    };
                }
                "variable_declarator" => {
                    return parent
                        .child_by_field_name("name")
                        .map_or(Use::Unclear, |n| self.alias(text(self.text, n), seen));
                }
                "foreach_statement" if parent.child_by_field_name("right") == Some(value) => {
                    return parent
                        .child_by_field_name("left")
                        .map_or(Use::Unclear, |n| self.alias(text(self.text, n), seen));
                }
                "binary_expression" if syntax::operator_token(parent) != "??" => {
                    return Use::Reads;
                }
                "expression_statement"
                | "if_statement"
                | "while_statement"
                | "interpolation"
                | "is_pattern_expression" => return Use::Reads,
                _ => return Use::Unclear,
            }
        }
        Use::Unclear
    }

    /// What is done with the local that holds the value.
    fn alias(&self, name: &'s str, seen: &mut BTreeSet<&'s str>) -> Use {
        if !seen.insert(name) {
            return Use::Reads;
        }
        let mut worst = Use::Reads;
        for node in walk(self.node) {
            if node.kind() != "identifier" || text(self.text, node) != name {
                continue;
            }
            let declares = self.parents.get(&node.id()).is_some_and(|p| {
                let named = p.child_by_field_name("name") == Some(node);
                (p.kind() == "variable_declarator" && named)
                    || (p.kind() == "foreach_statement"
                        && p.child_by_field_name("left") == Some(node))
                    || (p.kind() == "member_access_expression" && named)
                    || (p.kind() == "assignment_expression"
                        && p.child_by_field_name("left") == Some(node))
            });
            if !declares {
                worst = worst.max(self.follows(node, seen));
            }
        }
        worst
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Use {
    Reads,
    Unclear,
    Changes,
}

/// The functions found to return a stored object, and where each call of the
/// graph leads.
struct Returns<'g> {
    /// By name: the functions and their classes.
    named: BTreeMap<&'g str, Vec<(SymbolId, &'g str)>>,
    /// Per caller and name: the functions of that name the graph links.
    edges: BTreeMap<(SymbolId, String), BTreeSet<SymbolId>>,
}

/// Whether a call reaches a function.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    No,
    Maybe,
    Yes,
}

impl Returns<'_> {
    fn reach(
        &self,
        from: &Function<'_, '_>,
        on: Option<Node<'_>>,
        name: &str,
        target: &SymbolId,
        class: &str,
    ) -> Reach {
        let own = on.is_none_or(|o| text(from.text, o) == "this");
        if let Some(linked) = self.edges.get(&(from.symbol.id.clone(), name.to_owned())) {
            if linked.contains(target) {
                return Reach::Yes;
            }
            return Reach::No;
        }
        if own {
            return if from.class == class {
                Reach::Yes
            } else {
                Reach::No
            };
        }
        // `_list.Find(..)` is the list's own.
        let collection = on
            .map(|o| text(from.text, o).trim_start_matches("this."))
            .and_then(|o| from.fields.get(o))
            .is_some_and(|ty| COLLECTIONS.contains(&head(ty)));
        if collection { Reach::No } else { Reach::Maybe }
    }

    /// Whether a call of `name` reaches a function that returns a stored
    /// object.
    fn reaches(&self, from: &Function<'_, '_>, on: Option<Node<'_>>, name: &str) -> bool {
        self.named.get(name).is_some_and(|targets| {
            targets
                .iter()
                .any(|(id, class)| self.reach(from, on, name, id, class) == Reach::Yes)
        })
    }
}

/// `Type.Name` of a symbol id.
fn short(id: &SymbolId) -> String {
    let full = id.0.rsplit_once('#').map_or(&*id.0, |(_, n)| n);
    let full = full.rsplit_once('~').map_or(full, |(n, _)| n);
    full.to_owned()
}

/// The name a caller writes: of an accessor, the property.
fn written(symbol: &Symbol) -> String {
    if symbol.kind != SymbolKind::Accessor {
        return symbol.name.clone();
    }
    let full = short(&symbol.id);
    full.rsplit('.').nth(1).unwrap_or(&symbol.name).to_owned()
}

/// The table of the files in `sources`.
pub(in crate::csharp) fn of(project: &Project, sources: &[String]) -> Copies {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return Copies::default();
    }
    let read: Vec<(&str, Tree, Vec<Symbol>)> = project
        .files
        .iter()
        .filter(|f| sources.contains(&f.path))
        .filter_map(|f| {
            let tree = parser.parse(&f.text, None)?;
            Some((f.text.as_str(), tree, index::index(f).value.symbols))
        })
        .collect();

    // Types that C# copies too.
    let copied: BTreeSet<&str> = read
        .iter()
        .flat_map(|(_, _, symbols)| symbols)
        .filter(|s| matches!(s.kind, SymbolKind::Enum | SymbolKind::Struct))
        .map(|s| s.name.as_str())
        .collect();

    let mut functions = Vec::new();
    for (source, tree, symbols) in &read {
        let mut nodes: BTreeMap<(usize, usize), Node<'_>> = BTreeMap::new();
        for node in walk(tree.root_node()) {
            if node.is_named() {
                nodes
                    .entry((node.start_byte(), node.end_byte()))
                    .or_insert(node);
            }
        }
        for symbol in symbols {
            conv_core::stop::point();
            use SymbolKind::{Accessor, Constructor, Function as Local, Method};
            if !matches!(symbol.kind, Accessor | Constructor | Local | Method) {
                continue;
            }
            let Some(node) = nodes.get(&(symbol.span.start_byte, symbol.span.end_byte)) else {
                continue;
            };
            let fields = symbols
                .iter()
                .filter(|s| {
                    matches!(s.kind, SymbolKind::Field | SymbolKind::Property)
                        && s.parent == symbol.parent
                        && !s.modifiers.iter().any(|m| m == "const")
                })
                .filter_map(|s| Some((s.name.as_str(), s.type_name.as_deref()?)))
                .collect();
            let class = symbol
                .parent
                .as_ref()
                .and_then(|p| symbols.iter().find(|s| &s.id == p))
                .map_or("", |s| s.name.as_str());
            functions.push(Function {
                symbol,
                node: *node,
                parents: parents(*node),
                text: source,
                fields,
                class,
            });
        }
    }

    let graph = analyze(project).value;
    let mut edges: BTreeMap<(SymbolId, String), BTreeSet<SymbolId>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.kind != EdgeKind::Calls || edge.certainty == Certainty::Unknown {
            continue;
        }
        let ids = (edge.from.strip_prefix("f:"), edge.to.strip_prefix("f:"));
        let (Some(from), Some(to)) = ids else {
            continue;
        };
        let to = SymbolId(to.to_owned());
        let name = short(&to).rsplit('.').next().unwrap_or_default().to_owned();
        edges
            .entry((SymbolId(from.to_owned()), name))
            .or_default()
            .insert(to);
    }

    let mut found = Returns {
        named: BTreeMap::new(),
        edges,
    };
    let names: Vec<String> = functions.iter().map(|f| written(f.symbol)).collect();
    let candidate = |f: &Function<'_, '_>| {
        let ty = head(f.symbol.type_name.as_deref().unwrap_or("void"));
        let ty = match f.symbol.type_name.as_deref() {
            Some(full) if matches!(ty, "Task" | "ValueTask") => full
                .split_once('<')
                .and_then(|(_, rest)| rest.rsplit_once('>'))
                .map_or("void", |(inner, _)| head(inner)),
            _ => ty,
        };
        // An action hands its result to the framework, which only reads it.
        !VALUES.contains(&ty) && !copied.contains(ty) && !f.class.ends_with("Controller")
    };
    let mut returned: BTreeSet<SymbolId> = BTreeSet::new();
    loop {
        let before = returned.len();
        for (f, name) in functions.iter().zip(&names) {
            conv_core::stop::point();
            if returned.contains(&f.symbol.id) || !candidate(f) {
                continue;
            }
            let locals = f.aliases(&found);
            if f.answers().iter().any(|a| f.stored(*a, &locals, &found)) {
                returned.insert(f.symbol.id.clone());
                found
                    .named
                    .entry(name)
                    .or_default()
                    .push((f.symbol.id.clone(), f.class));
            }
        }
        if returned.len() == before {
            break;
        }
    }

    let mut table = Copies::default();
    for id in &returned {
        table.returned.insert(
            id.clone(),
            Returned {
                name: short(id),
                ..Returned::default()
            },
        );
    }
    for f in &functions {
        for node in walk(f.node) {
            let (on, name, value) = match node.kind() {
                "invocation_expression" => match called(f.text, node) {
                    Some((on, name)) => (on, name, node),
                    None => continue,
                },
                // A property is read, not called.
                "member_access_expression"
                    if f.parents
                        .get(&node.id())
                        .is_none_or(|p| p.child_by_field_name("function") != Some(node)) =>
                {
                    let Some(name) = node.child_by_field_name("name") else {
                        continue;
                    };
                    let on = node.child_by_field_name("expression");
                    (on, text(f.text, name).to_owned(), node)
                }
                _ => continue,
            };
            let Some(targets) = found.named.get(name.as_str()) else {
                continue;
            };
            for (id, class) in targets {
                let property = id.0.contains(".get~");
                if property == (node.kind() == "invocation_expression") || *id == f.symbol.id {
                    continue;
                }
                let reach = found.reach(f, on, &name, id, class);
                if reach == Reach::No {
                    continue;
                }
                let caller = short(&f.symbol.id);
                let entry = table.returned.entry(id.clone()).or_default();
                table
                    .calls
                    .entry(f.symbol.id.clone())
                    .or_default()
                    .insert(entry.name.clone());
                match f.follows(value, &mut BTreeSet::new()) {
                    // A change through a call that may reach it counts.
                    Use::Changes => {
                        entry.changes.insert(caller);
                        table
                            .changers
                            .entry(f.symbol.id.clone())
                            .or_default()
                            .insert(entry.name.clone());
                    }
                    Use::Unclear => {
                        entry.unclear.insert(caller);
                    }
                    Use::Reads if reach == Reach::Maybe => {
                        entry.unclear.insert(caller);
                    }
                    Use::Reads => {}
                }
            }
        }
    }
    table
}
