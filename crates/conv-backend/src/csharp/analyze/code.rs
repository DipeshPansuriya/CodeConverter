//! Second pass: registrations, then the body of every function (calls, request
//! handlers, database sets, stores, configuration keys, unknowns).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use conv_core::graph::{Builder, Certainty, EdgeKind, Node as GraphNode, NodeKind};
use conv_core::model::{FileIndex, Symbol, SymbolId, SymbolKind};
use tree_sitter::Node;

use super::declare::{World, by_span, parameters};
use super::{LANGUAGE, Ty, children, function_id, source, walk, written};
use crate::csharp::rules::types::{is_type, qualified};
use crate::csharp::syntax::string_value;

/// Depth of an expression that is still typed.
const DEPTH: usize = 32;
/// Named candidates of an unknown link.
const NAMED: usize = 5;

const REGISTER: [&str; 3] = ["Scoped", "Transient", "Singleton"];
const SEQUENCES: &[&str] = &[
    "DbSet",
    "IQueryable",
    "IOrderedQueryable",
    "IIncludableQueryable",
    "IEnumerable",
    "IOrderedEnumerable",
    "IAsyncEnumerable",
    "List",
    "IList",
    "ICollection",
    "IReadOnlyList",
    "IReadOnlyCollection",
    "HashSet",
    "[]",
];
/// Operators that keep the element type.
const SAME: &[&str] = &[
    "Where",
    "OrderBy",
    "OrderByDescending",
    "ThenBy",
    "ThenByDescending",
    "AsNoTracking",
    "AsTracking",
    "AsQueryable",
    "AsEnumerable",
    "AsSplitQuery",
    "Skip",
    "Take",
    "Distinct",
    "Reverse",
    "IgnoreQueryFilters",
    "TagWith",
];
/// Operators that give one element.
const ONE: &[&str] = &[
    "First",
    "FirstAsync",
    "FirstOrDefault",
    "FirstOrDefaultAsync",
    "Single",
    "SingleAsync",
    "SingleOrDefault",
    "SingleOrDefaultAsync",
    "Last",
    "LastAsync",
    "LastOrDefault",
    "LastOrDefaultAsync",
    "Find",
    "FindAsync",
];
const LISTS: &[&str] = &["ToList", "ToListAsync", "ToArray", "ToArrayAsync"];
const WRITES: &[&str] = &[
    "Add",
    "AddAsync",
    "AddRange",
    "AddRangeAsync",
    "Remove",
    "RemoveRange",
    "Update",
    "UpdateRange",
    "Attach",
    "AttachRange",
    "ExecuteDelete",
    "ExecuteDeleteAsync",
    "ExecuteUpdate",
    "ExecuteUpdateAsync",
];
const RAW_SQL: &[&str] = &[
    "FromSql",
    "FromSqlRaw",
    "FromSqlInterpolated",
    "SqlQuery",
    "SqlQueryRaw",
    "ExecuteSql",
    "ExecuteSqlAsync",
    "ExecuteSqlRaw",
    "ExecuteSqlRawAsync",
    "ExecuteSqlInterpolated",
    "ExecuteSqlInterpolatedAsync",
];

fn simple_type(name: &str) -> bool {
    matches!(
        name,
        "string"
            | "String"
            | "int"
            | "long"
            | "bool"
            | "double"
            | "decimal"
            | "Guid"
            | "DateTime"
            | "DateTimeOffset"
            | "Dictionary"
    )
}

/// What stands before a `.`.
enum Recv<'a> {
    Value(Ty<'a>),
    /// A project type named for a static member.
    Type(&'a SymbolId),
    Unknown,
}

/// What a call names.
enum Target<'a> {
    One(&'a Symbol, Certainty, Option<&'static str>),
    Unknown(&'static str, Vec<&'a Symbol>),
    /// Not code of the project.
    External,
}

/// The function being read.
struct Ctx<'a, 't> {
    id: String,
    /// Enclosing type.
    ty: Option<&'a SymbolId>,
    /// The symbol that names are looked up from.
    scope: Option<&'a Symbol>,
    text: &'t str,
    locals: HashMap<String, Ty<'a>>,
    /// Local functions of the file's top-level statements.
    top: &'t [&'a Symbol],
    /// The file has `using StackExchange.Redis`.
    redis: bool,
    /// Namespaces the file sees, with the global usings.
    seen: &'t BTreeSet<&'a str>,
    saves: bool,
    changed: BTreeSet<String>,
}

fn fits(symbol: &Symbol, skip: usize, arguments: usize) -> bool {
    let params = symbol.params.get(skip..).unwrap_or_default();
    let required = params.iter().filter(|p| p.default.is_none()).count();
    let any = params
        .last()
        .is_some_and(|p| p.attributes.iter().any(|a| a == "params"));
    arguments >= required.saturating_sub(usize::from(any)) && (any || arguments <= params.len())
}

/// The one candidate that takes this many arguments.
fn pick<'a>(found: &[&'a Symbol], arguments: usize) -> Target<'a> {
    let fitting: Vec<&Symbol> = found
        .iter()
        .copied()
        .filter(|s| fits(s, 0, arguments))
        .collect();
    match fitting[..] {
        [one] => Target::One(one, Certainty::Exact, None),
        [] if found.is_empty() => Target::External,
        [] => Target::Unknown("no overload takes these arguments", found.to_vec()),
        _ => Target::Unknown("overloads with the same number of arguments", fitting),
    }
}

fn element<'a>(ty: &Ty<'a>) -> Option<Ty<'a>> {
    SEQUENCES
        .contains(&ty.name.as_str())
        .then(|| ty.args.first().cloned())
        .flatten()
}

pub(super) fn simple<'a>(name: &str, args: Vec<Ty<'a>>) -> Ty<'a> {
    Ty {
        name: name.to_owned(),
        args,
        decl: None,
    }
}

/// The name of a `generic_name` or an identifier, without type arguments.
pub(super) fn bare<'t>(node: Node<'_>, text: &'t str) -> &'t str {
    let written = source(node, text);
    written.split('<').next().unwrap_or(written).trim()
}

pub(super) fn arguments<'t>(call: Node<'t>) -> Vec<Node<'t>> {
    let list = call.child_by_field_name("arguments");
    list.map_or_else(Vec::new, |l| {
        children(l)
            .into_iter()
            .filter(|c| c.kind() == "argument")
            .filter_map(|a| a.named_child(a.named_child_count().saturating_sub(1) as u32))
            .collect()
    })
}

/// The `<...>` of a called name.
pub(super) fn type_arguments<'t>(name: Node<'t>) -> Vec<Node<'t>> {
    children(name)
        .into_iter()
        .find(|c| c.kind() == "type_argument_list")
        .map_or_else(Vec::new, children)
}

/// Receiver, if any, and name of a call. `a?.B()` has its receiver outside.
pub(super) fn called(call: Node<'_>) -> Option<(Option<Node<'_>>, Node<'_>)> {
    let function = call.child_by_field_name("function")?;
    match function.kind() {
        "identifier" | "generic_name" => Some((None, function)),
        "member_access_expression" => Some((
            function.child_by_field_name("expression"),
            function.child_by_field_name("name")?,
        )),
        "member_binding_expression" => {
            let mut at = call.parent();
            while let Some(node) = at {
                if node.kind() == "conditional_access_expression" {
                    let receiver = node.child_by_field_name("condition");
                    return Some((receiver, function.child_by_field_name("name")?));
                }
                at = node.parent();
            }
            None
        }
        _ => None,
    }
}

struct Code<'a, 'n, 'g> {
    world: World<'a, 'n>,
    graph: &'g mut Builder,
    /// Every method of the project by name.
    methods: BTreeMap<&'a str, Vec<&'a Symbol>>,
}

impl<'a: 'n, 'n> Code<'a, 'n, '_> {
    fn scoped(&self, text: &str, ctx: &Ctx<'a, '_>) -> Ty<'a> {
        written(self.world.names, text, ctx.scope, 0)
    }

    /// The written type of a member or parameter of `symbol`.
    fn declared(&self, text: &str, symbol: &'a Symbol) -> Ty<'a> {
        written(self.world.names, text, Some(symbol), 0)
    }

    /// A field, property or parameter of the type or its bases.
    fn member(&self, ty: &'a SymbolId, name: &str) -> Option<Ty<'a>> {
        self.world
            .with_bases(ty)
            .iter()
            .find_map(|t| t.values.get(name).cloned())
    }

    fn type_of(&self, node: Node<'n>, ctx: &Ctx<'a, '_>, depth: usize) -> Recv<'a> {
        if depth >= DEPTH {
            return Recv::Unknown;
        }
        let value = |ty: Ty<'a>| {
            if ty.name.is_empty() {
                Recv::Unknown
            } else {
                Recv::Value(ty)
            }
        };
        let inner = |n: Option<Node<'n>>| match n {
            Some(n) => self.type_of(n, ctx, depth + 1),
            None => Recv::Unknown,
        };
        let typed = |n: Option<Node<'n>>| n.map(|t| value(self.scoped(source(t, ctx.text), ctx)));
        match node.kind() {
            "identifier" | "generic_name" => {
                let name = bare(node, ctx.text);
                if let Some(local) = ctx.locals.get(name) {
                    return value(local.clone());
                }
                let mut around = ctx.ty;
                for _ in 0..DEPTH {
                    let Some(ty) = around else { break };
                    if let Some(found) = self.member(ty, name) {
                        return value(found);
                    }
                    around = self.outer(ty);
                }
                match self.scoped(name, ctx).decl {
                    Some(decl) => Recv::Type(self.world.key(&decl.id)),
                    None => Recv::Unknown,
                }
            }
            "this" => self.current(ctx),
            "base" => {
                let own = ctx.ty.and_then(|t| self.world.ty(t));
                let bases = own.map_or(&[][..], |t| &t.bases);
                match bases.iter().find_map(|b| b.decl) {
                    Some(d) => Recv::Value(self.declared(qualified(&d.id), d)),
                    // A base outside the project: its members are not ours.
                    None => bases.first().cloned().map_or(Recv::Unknown, value),
                }
            }
            "member_access_expression" => {
                let receiver = node.child_by_field_name("expression");
                let Some(name) = node.child_by_field_name("name") else {
                    return Recv::Unknown;
                };
                let name = bare(name, ctx.text);
                match inner(receiver) {
                    Recv::Value(ty) => match ty.decl {
                        Some(decl) => self
                            .member(self.world.key(&decl.id), name)
                            .map_or(Recv::Unknown, value),
                        None => Recv::Unknown,
                    },
                    Recv::Type(ty) => match self.member(ty, name) {
                        Some(found) => value(found),
                        None => self.named_type(node, ctx),
                    },
                    // A namespace before a type name.
                    Recv::Unknown => self.named_type(node, ctx),
                }
            }
            "invocation_expression" => self.result(node, ctx, depth),
            "object_creation_expression" => {
                typed(node.child_by_field_name("type")).unwrap_or(Recv::Unknown)
            }
            "array_creation_expression" => {
                let ty = node.child_by_field_name("type");
                ty.map_or(Recv::Unknown, |t| {
                    let text = source(t, ctx.text);
                    let element = text.split('[').next().unwrap_or(text);
                    value(simple("[]", vec![self.scoped(element, ctx)]))
                })
            }
            "implicit_array_creation_expression" => {
                let first = children(node)
                    .into_iter()
                    .find(|c| c.kind() == "initializer_expression")
                    .and_then(|i| i.named_child(0));
                match inner(first) {
                    Recv::Value(ty) => value(simple("[]", vec![ty])),
                    _ => Recv::Unknown,
                }
            }
            "await_expression" => match inner(node.named_child(0)) {
                Recv::Value(ty) if matches!(ty.name.as_str(), "Task" | "ValueTask") => {
                    ty.args.first().cloned().map_or(Recv::Unknown, value)
                }
                // A query operator already gave the awaited type.
                other => other,
            },
            "parenthesized_expression" | "postfix_unary_expression" => inner(node.named_child(0)),
            "binary_expression" => {
                let coalesce = node
                    .child_by_field_name("operator")
                    .is_some_and(|o| o.kind() == "??");
                match node.child_by_field_name("left") {
                    Some(left) if coalesce => inner(Some(left)),
                    _ => Recv::Unknown,
                }
            }
            "conditional_access_expression" => {
                let binding = node.named_child(node.named_child_count().saturating_sub(1) as u32);
                match (inner(node.child_by_field_name("condition")), binding) {
                    (Recv::Value(ty), Some(b)) if b.kind() == "member_binding_expression" => {
                        let name = b.child_by_field_name("name");
                        let name = name.map_or("", |n| bare(n, ctx.text));
                        ty.decl
                            .and_then(|d| self.member(self.world.key(&d.id), name))
                            .map_or(Recv::Unknown, value)
                    }
                    _ => Recv::Unknown,
                }
            }
            "element_access_expression" => match inner(node.child_by_field_name("expression")) {
                Recv::Value(ty) => element(&ty).map_or(Recv::Unknown, value),
                _ => Recv::Unknown,
            },
            "cast_expression" | "as_expression" => typed(
                node.child_by_field_name("type")
                    .or_else(|| node.child_by_field_name("right")),
            )
            .unwrap_or(Recv::Unknown),
            "string_literal" | "interpolated_string_expression" => {
                Recv::Value(simple("string", Vec::new()))
            }
            _ => Recv::Unknown,
        }
    }

    /// `Outer.Name` or `Namespace.Name` read as a type.
    fn named_type(&self, node: Node<'n>, ctx: &Ctx<'a, '_>) -> Recv<'a> {
        let text = source(node, ctx.text);
        if text.len() > 400
            || text.contains(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        {
            return Recv::Unknown;
        }
        match self.scoped(text, ctx).decl {
            Some(decl) => Recv::Type(self.world.key(&decl.id)),
            None => Recv::Unknown,
        }
    }

    fn current(&self, ctx: &Ctx<'a, '_>) -> Recv<'a> {
        let symbol = ctx.ty.and_then(|t| self.world.ty(t)).and_then(|t| t.symbol);
        symbol.map_or(Recv::Unknown, |s| {
            Recv::Value(Ty {
                name: s.name.clone(),
                args: Vec::new(),
                decl: Some(s),
            })
        })
    }

    fn outer(&self, ty: &'a SymbolId) -> Option<&'a SymbolId> {
        let parent = self.world.ty(ty)?.symbol?.parent.as_ref()?;
        Some(self.world.key(parent))
    }

    /// The type a call gives.
    fn result(&self, call: Node<'n>, ctx: &Ctx<'a, '_>, depth: usize) -> Recv<'a> {
        // Once per level: typing it twice doubles the work at every link.
        let typed = called(call)
            .and_then(|(receiver, _)| receiver)
            .map(|r| self.type_of(r, ctx, depth + 1));
        if let Target::One(method, ..) = self.target_on(call, ctx, typed.as_ref()) {
            return match &method.type_name {
                Some(t) => Recv::Value(self.declared(t, method)),
                None => Recv::Unknown,
            };
        }
        let Some((Some(_), name)) = called(call) else {
            return Recv::Unknown;
        };
        let generic = type_arguments(name);
        let name = bare(name, ctx.text);
        // `database.GetCollection<T>("name")` of the MongoDB driver.
        if name == "GetCollection"
            && let Some(item) = generic.first()
        {
            let item = self.scoped(source(*item, ctx.text), ctx);
            let named = arguments(call)
                .first()
                .and_then(|a| string_value(*a, ctx.text));
            let mut args = vec![item];
            args.extend(named.map(|n| simple(&n, Vec::new())));
            return Recv::Value(simple("IMongoCollection", args));
        }
        let Some(Recv::Value(ty)) = typed else {
            return Recv::Unknown;
        };
        if name == "GetDatabase" && ty.name == "IConnectionMultiplexer" {
            return Recv::Value(simple("IDatabase", Vec::new()));
        }
        if name == "Set"
            && ty
                .decl
                .is_some_and(|d| self.world.is_context(self.world.key(&d.id)))
            && let Some(entity) = generic.first()
        {
            let entity = self.scoped(source(*entity, ctx.text), ctx);
            return Recv::Value(simple("DbSet", vec![entity]));
        }
        let Some(item) = element(&ty) else {
            return Recv::Unknown;
        };
        if SAME.contains(&name) {
            return Recv::Value(simple("IQueryable", vec![item]));
        }
        if ONE.contains(&name) {
            return Recv::Value(item);
        }
        if LISTS.contains(&name) {
            return Recv::Value(simple("List", vec![item]));
        }
        if matches!(name, "Include" | "ThenInclude") {
            // Keeps what was included, for a `ThenInclude` after it.
            let from = if name == "Include" {
                Some(item.clone())
            } else {
                ty.args.get(1).cloned()
            };
            let into = from.and_then(|f| self.included(call, &f, ctx));
            let mut args = vec![item];
            args.extend(into.map(|i| element(&i).unwrap_or(i)));
            return Recv::Value(simple("IIncludableQueryable", args));
        }
        Recv::Unknown
    }

    /// The type of `x => x.Member` given the type of `x`.
    fn included(&self, call: Node<'n>, from: &Ty<'a>, ctx: &Ctx<'a, '_>) -> Option<Ty<'a>> {
        let lambda = *arguments(call).first()?;
        let body = lambda.child_by_field_name("body")?;
        let body = match body.kind() {
            "postfix_unary_expression" => body.named_child(0)?,
            _ => body,
        };
        if body.kind() != "member_access_expression" {
            return None;
        }
        let name = bare(body.child_by_field_name("name")?, ctx.text);
        self.member(self.world.key(&from.decl?.id), name)
    }

    /// Methods of a name in a type and the types it derives from; the nearest
    /// type that has the name hides the ones above.
    fn methods_of(&self, ty: &'a SymbolId, name: &str) -> Vec<&'a Symbol> {
        let found = self
            .world
            .with_bases(ty)
            .into_iter()
            .find_map(|t| t.methods.get(name).cloned());
        found.unwrap_or_default()
    }

    /// What a call of `name` on an object of a project type runs.
    fn dispatch(&self, ty: &'a SymbolId, name: &str, count: usize) -> Target<'a> {
        let own = self.methods_of(ty, name);
        let symbol = self.world.ty(ty).and_then(|t| t.symbol);
        if symbol.is_none_or(|s| s.kind != SymbolKind::Interface) {
            return match pick(&own, count) {
                Target::One(m, _, _) if m.modifiers.iter().any(|x| x == "abstract") => {
                    Target::Unknown("an abstract method", vec![m])
                }
                Target::One(m, _, _) if m.modifiers.iter().any(|x| x == "virtual") => {
                    Target::One(m, Certainty::Inferred, Some("virtual: may be overridden"))
                }
                other => other,
            };
        }
        let declared = match pick(&own, count) {
            Target::One(m, ..) => m,
            other => return other,
        };
        let registered = self.world.registered.get(ty);
        let classes: Vec<&'a SymbolId> = match registered {
            Some(classes) => classes.iter().copied().collect(),
            None => self.world.below(ty),
        };
        let runs: Vec<&Symbol> = classes
            .iter()
            .filter(|c| {
                let symbol = self.world.ty(c).and_then(|t| t.symbol);
                symbol.is_some_and(|s| s.kind != SymbolKind::Interface)
            })
            .filter_map(|c| match pick(&self.methods_of(c, name), count) {
                Target::One(m, ..) => Some(m),
                _ => None,
            })
            .collect();
        match runs[..] {
            [one] => {
                let why = if registered.is_some() {
                    "through the interface: the registered class"
                } else {
                    "through the interface: its only class"
                };
                Target::One(one, Certainty::Inferred, Some(why))
            }
            [] => Target::One(
                declared,
                Certainty::Inferred,
                Some("interface method: no class of the project found"),
            ),
            _ => Target::Unknown("more than one class implements the interface", runs),
        }
    }

    /// An extension method of the project for this receiver: one whose type
    /// takes it, or, on a value only the framework types, the only one in
    /// scope that the arguments fit.
    fn extension(
        &self,
        name: &str,
        receiver: Option<&Ty<'a>>,
        passed: &[Node<'n>],
        ctx: &Ctx<'a, '_>,
    ) -> Target<'a> {
        let Some(all) = self.world.extensions.get(name) else {
            return Target::External;
        };
        let fitting: Vec<_> = all
            .iter()
            .filter(|e| fits(e.method, 1, passed.len()) && self.shaped(e.method, passed, ctx))
            .collect();
        if let Some(receiver) = receiver {
            let typed: Vec<&Symbol> = fitting
                .iter()
                .filter(|e| self.takes(&e.this, receiver, e.method, 0))
                .map(|e| e.method)
                .collect();
            match typed[..] {
                [] => {}
                [one] => {
                    return Target::One(one, Certainty::Inferred, Some("extension method"));
                }
                _ => return Target::Unknown("more than one extension method fits", typed),
            }
            // A project object, or a value whose members are well known.
            let name = receiver.name.as_str();
            if receiver.decl.is_some() || SEQUENCES.contains(&name) || simple_type(name) {
                return Target::External;
            }
        }
        let visible: Vec<_> = fitting
            .into_iter()
            .filter(|e| {
                let space = e.method.namespace.as_str();
                space.is_empty()
                    || space.starts_with("Microsoft.")
                    || ctx.seen.iter().any(|s| {
                        *s == space || s.strip_prefix(space).is_some_and(|r| r.starts_with('.'))
                    })
            })
            .collect();
        let found: Vec<&Symbol> = visible.iter().map(|e| e.method).collect();
        match visible[..] {
            [] => Target::External,
            [one]
                if one.this.decl.is_none()
                    && (receiver.is_some()
                        || self.methods.get(name).is_none_or(|m| m.len() <= all.len())) =>
            {
                let why = "extension method: the only one the name and arguments fit";
                Target::One(one.method, Certainty::Inferred, Some(why))
            }
            [_] => Target::Unknown("extension method name; receiver type not known", found),
            _ => Target::Unknown("more than one extension method fits", found),
        }
    }

    /// Whether the arguments can be what the parameters ask for, as far as
    /// text, method and number can be told apart.
    fn shaped(&self, method: &Symbol, passed: &[Node<'n>], ctx: &Ctx<'a, '_>) -> bool {
        method.params.iter().skip(1).zip(passed).all(|(p, a)| {
            let wanted = p.type_name.trim_end_matches('?');
            let delegate = wanted == "Delegate"
                || wanted == "RequestDelegate"
                || wanted.starts_with("Func<")
                || wanted.starts_with("Action")
                || wanted.starts_with("Expression<");
            let text = matches!(wanted, "string" | "String");
            let written = source(*a, ctx.text);
            match a.kind() {
                "string_literal"
                | "verbatim_string_literal"
                | "raw_string_literal"
                | "interpolated_string_expression" => !delegate,
                "integer_literal" => !delegate && !text,
                "lambda_expression" | "anonymous_method_expression" => !text,
                "identifier" => match ctx.locals.get(written) {
                    Some(ty) if matches!(ty.name.as_str(), "string" | "String") => !delegate,
                    Some(ty) if ty.name == "Delegate" => !text,
                    Some(_) => true,
                    None => {
                        let method = ctx
                            .ty
                            .is_some_and(|t| !self.methods_of(t, written).is_empty());
                        !(method && text)
                    }
                },
                _ => true,
            }
        })
    }

    /// Whether a parameter written as `wanted` takes an object of `given`.
    fn takes(&self, wanted: &Ty<'a>, given: &Ty<'a>, method: &Symbol, depth: usize) -> bool {
        if method.type_params.contains(&wanted.name) {
            return true;
        }
        let same_name = wanted.name == given.name
            || (matches!(wanted.name.as_str(), "IEnumerable" | "IReadOnlyCollection")
                && SEQUENCES.contains(&given.name.as_str()))
            || (wanted.name == "IQueryable"
                && matches!(
                    given.name.as_str(),
                    "DbSet" | "IOrderedQueryable" | "IIncludableQueryable"
                ));
        let derived = wanted.decl.zip(given.decl).is_some_and(|(w, g)| {
            let wanted = self.world.key(&w.id);
            let given = self.world.key(&g.id);
            wanted == given || self.world.below(wanted).contains(&given)
        });
        if !(same_name || derived) {
            return false;
        }
        depth >= DEPTH
            || wanted
                .args
                .iter()
                .zip(&given.args)
                .all(|(w, g)| self.takes(w, g, method, depth + 1))
    }

    fn target(&self, call: Node<'n>, ctx: &Ctx<'a, '_>) -> Target<'a> {
        let typed = called(call)
            .and_then(|(receiver, _)| receiver)
            .map(|r| self.type_of(r, ctx, 1));
        self.target_on(call, ctx, typed.as_ref())
    }

    /// The target of a call whose receiver, if it has one, is already typed.
    fn target_on(&self, call: Node<'n>, ctx: &Ctx<'a, '_>, typed: Option<&Recv<'a>>) -> Target<'a> {
        let Some((_, name)) = called(call) else {
            return Target::External;
        };
        let name = bare(name, ctx.text);
        let count = arguments(call).len();
        let Some(receiver) = typed else {
            // A delegate held in a local or a member is not a method.
            if ctx.locals.contains_key(name) {
                return Target::External;
            }
            let mut around = ctx.ty;
            for _ in 0..DEPTH {
                let Some(ty) = around else { break };
                let found = self.methods_of(ty, name);
                if !found.is_empty() {
                    return pick(&found, count);
                }
                around = self.outer(ty);
            }
            let top: Vec<&Symbol> = ctx.top.iter().copied().filter(|s| s.name == name).collect();
            return pick(&top, count);
        };
        match receiver {
            &Recv::Type(ty) => pick(&self.methods_of(ty, name), count),
            Recv::Value(value) => {
                if let Some(decl) = value.decl {
                    let ty = self.world.key(&decl.id);
                    if !self.methods_of(ty, name).is_empty() {
                        return self.dispatch(ty, name, count);
                    }
                }
                self.extension(name, Some(value), &arguments(call), ctx)
            }
            Recv::Unknown => match self.extension(name, None, &arguments(call), ctx) {
                Target::External => match self.methods.get(name) {
                    // None of them takes this many: it is not one of them.
                    Some(found) if found.iter().any(|m| fits(m, 0, count)) => {
                        Target::Unknown("receiver type not known", found.clone())
                    }
                    _ => Target::External,
                },
                other => other,
            },
        }
    }

    fn unknown(
        &mut self,
        ctx: &Ctx<'a, '_>,
        name: &str,
        kind: EdgeKind,
        why: &str,
        maybe: &[&Symbol],
    ) -> String {
        let mut node = GraphNode::new(
            format!("u:{}:{name}", ctx.id),
            NodeKind::Unknown,
            name,
            LANGUAGE,
        )
        .fact("reason", why);
        if !maybe.is_empty() {
            let named: BTreeSet<&str> = maybe.iter().map(|s| qualified(&s.id)).collect();
            let mut list = named
                .iter()
                .take(NAMED)
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            if named.len() > NAMED {
                list.push_str(", ...");
            }
            node = node.fact("candidates", list);
        }
        let to = self.graph.node(node);
        self.graph
            .edge(&ctx.id, &to, kind, Certainty::Unknown, Some(why));
        to
    }

    fn calls(&mut self, ctx: &Ctx<'a, '_>, to: &Symbol, certainty: Certainty, why: Option<&str>) {
        let to = function_id(&to.id);
        self.graph
            .edge(&ctx.id, &to, EdgeKind::Calls, certainty, why);
    }

    fn access(&mut self, ctx: &Ctx<'a, '_>, table: &str, write: bool, why: Option<&str>) {
        let kind = if write {
            EdgeKind::Writes
        } else {
            EdgeKind::Reads
        };
        let certainty = if why.is_some() {
            Certainty::Inferred
        } else {
            Certainty::Exact
        };
        let to = format!("table:{table}");
        self.graph.edge(&ctx.id, &to, kind, certainty, why);
    }

    fn table_of(&self, entity: &Ty<'a>) -> Option<String> {
        let id = self.world.key(&entity.decl?.id);
        self.world.tables.get(id).cloned()
    }

    /// A collection or key that is not a set of a database context.
    fn keyed(
        &mut self,
        ctx: &Ctx<'a, '_>,
        engine: &str,
        family: &str,
        name: Option<String>,
        write: Option<bool>,
    ) {
        let (fact, what) = if family == "document" {
            ("collection", "collection name")
        } else {
            ("key_pattern", "key")
        };
        let kind = match write {
            Some(true) => EdgeKind::Writes,
            _ => EdgeKind::Reads,
        };
        let Some(name) = name else {
            let why = format!("the {what} is computed at run time");
            let id = self.unknown(ctx, &format!("{engine} {what}"), kind, &why, &[]);
            if let Some(node) = self.graph.get_mut(&id) {
                node.facts.insert("store".into(), engine.to_owned());
                node.facts.insert("family".into(), family.to_owned());
            }
            return;
        };
        let id = self.graph.node(
            GraphNode::new(
                format!("table:{engine}:{name}"),
                NodeKind::Table,
                name.as_str(),
                LANGUAGE,
            )
            .fact("store", engine)
            .fact("family", family)
            .fact(fact, name.as_str()),
        );
        if write.is_some() {
            self.graph.edge(&ctx.id, &id, kind, Certainty::Exact, None);
        }
    }

    /// Calls on a MongoDB collection, a Redis database or a distributed cache.
    fn store_call(&mut self, ctx: &Ctx<'a, '_>, ty: &Ty<'a>, method: &str, passed: &[Node<'n>]) {
        match ty.name.as_str() {
            "IMongoCollection" => {
                let write = [
                    "Insert",
                    "Update",
                    "Replace",
                    "Delete",
                    "FindOneAnd",
                    "BulkWrite",
                ]
                .iter()
                .any(|w| method.starts_with(w));
                let read = [
                    "Find",
                    "Aggregate",
                    "Count",
                    "AsQueryable",
                    "Distinct",
                    "Watch",
                ]
                .iter()
                .any(|r| method.starts_with(r));
                if write || read {
                    let name = ty.args.get(1).map(|a| a.name.clone());
                    self.keyed(ctx, "mongodb", "document", name, Some(write));
                }
            }
            "IDatabase" | "IDatabaseAsync" if ctx.redis => {
                let prefix = [
                    "String",
                    "Hash",
                    "List",
                    "Set",
                    "SortedSet",
                    "Stream",
                    "Key",
                ]
                .iter()
                .any(|p| method.starts_with(p));
                if !prefix {
                    return;
                }
                let write = [
                    "Set",
                    "Add",
                    "Delete",
                    "Remove",
                    "Increment",
                    "Decrement",
                    "Append",
                    "Push",
                    "Pop",
                    "Expire",
                    "Rename",
                    "Persist",
                    "Trim",
                ]
                .iter()
                .any(|w| {
                    // The kind of value comes first: `SetAdd`, `HashSet`.
                    let rest = [
                        "String",
                        "Hash",
                        "List",
                        "SortedSet",
                        "Set",
                        "Stream",
                        "Key",
                    ]
                    .iter()
                    .find_map(|p| method.strip_prefix(p))
                    .unwrap_or(method);
                    rest.contains(w)
                });
                let key = passed.first().and_then(|k| key_pattern(*k, ctx.text));
                self.keyed(ctx, "redis", "key-value", key, Some(write));
            }
            "IDistributedCache" => {
                let write = match method.trim_end_matches("Async") {
                    "Get" | "GetString" => false,
                    "Set" | "SetString" | "Remove" | "Refresh" => true,
                    _ => return,
                };
                let engine = self.world.cache.clone();
                let key = passed.first().and_then(|k| key_pattern(*k, ctx.text));
                self.keyed(ctx, &engine, "key-value", key, Some(write));
            }
            _ => {}
        }
    }

    fn config_key(&mut self, ctx: &Ctx<'a, '_>, prefix: &str, key: Option<Node<'n>>) {
        match key.and_then(|k| string_value(k, ctx.text)) {
            Some(key) => {
                let key = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}:{key}")
                };
                let id = self.graph.node(GraphNode::new(
                    format!("cfg:{key}"),
                    NodeKind::ConfigKey,
                    key.as_str(),
                    LANGUAGE,
                ));
                self.graph
                    .edge(&ctx.id, &id, EdgeKind::Uses, Certainty::Exact, None);
            }
            None => {
                let why = "the key is not a literal";
                self.unknown(ctx, "configuration key", EdgeKind::Uses, why, &[]);
            }
        }
    }

    /// The section a configuration object stands for; `None` for other values.
    fn section(&self, node: Node<'n>, ctx: &Ctx<'a, '_>) -> Option<String> {
        // `a.GetSection("b").GetSection("c")`, followed without recursion.
        let mut node = node;
        let mut inner = Vec::new();
        while inner.len() < DEPTH
            && node.kind() == "invocation_expression"
            && let Some((Some(receiver), method)) = called(node)
            && matches!(bare(method, ctx.text), "GetSection" | "GetRequiredSection")
        {
            inner.push(string_value(*arguments(node).first()?, ctx.text)?);
            node = receiver;
        }
        let mut key = self.root_section(node, ctx)?;
        for part in inner.into_iter().rev() {
            key = [key, part].join(":").trim_start_matches(':').to_owned();
        }
        Some(key)
    }

    fn root_section(&self, node: Node<'n>, ctx: &Ctx<'a, '_>) -> Option<String> {
        if let Recv::Value(ty) = self.type_of(node, ctx, 0) {
            if ty.name == "Section" {
                return ty.args.first().map(|a| a.name.clone());
            }
            if matches!(
                ty.name.as_str(),
                "IConfiguration" | "IConfigurationRoot" | "IConfigurationSection"
            ) {
                return Some(String::new());
            }
        }
        let text = source(node, ctx.text);
        let last = text.rsplit('.').next().unwrap_or(text);
        matches!(last, "Configuration" | "configuration").then(String::new)
    }

    fn local(&self, node: Node<'n>, ctx: &mut Ctx<'a, '_>) {
        let bind = |ctx: &mut Ctx<'a, '_>, name: Node<'n>, ty: Option<Ty<'a>>| {
            let name = source(name, ctx.text).to_owned();
            ctx.locals.insert(name, ty.unwrap_or_default());
        };
        let declared = |ctx: &Ctx<'a, '_>| {
            node.child_by_field_name("type")
                .filter(|t| t.kind() != "implicit_type")
                .map(|t| self.scoped(source(t, ctx.text), ctx))
        };
        match node.kind() {
            "variable_declaration" => {
                let written = declared(ctx);
                for one in children(node) {
                    if one.kind() != "variable_declarator" {
                        continue;
                    }
                    let Some(name) = one.child_by_field_name("name") else {
                        continue;
                    };
                    let value = children(one).into_iter().rfind(|c| c.id() != name.id());
                    // A variable that holds a section keeps its key.
                    let section = value
                        .filter(|v| v.kind() == "invocation_expression")
                        .and_then(|v| self.section(v, ctx))
                        .map(|key| simple("Section", vec![simple(&key, Vec::new())]));
                    let ty = section.or_else(|| written.clone()).or_else(|| {
                        match self.type_of(value?, ctx, 0) {
                            Recv::Value(ty) => Some(ty),
                            _ => None,
                        }
                    });
                    bind(ctx, name, ty);
                }
            }
            "foreach_statement" => {
                let Some(name) = node.child_by_field_name("left") else {
                    return;
                };
                let ty = declared(ctx).or_else(|| {
                    let right = node.child_by_field_name("right")?;
                    match self.type_of(right, ctx, 0) {
                        Recv::Value(ty) => element(&ty),
                        _ => None,
                    }
                });
                bind(ctx, name, ty);
            }
            "declaration_pattern" | "catch_declaration" => {
                if let (Some(name), Some(ty)) = (node.child_by_field_name("name"), declared(ctx)) {
                    bind(ctx, name, Some(ty));
                }
            }
            _ => {}
        }
    }

    /// Lambda parameters of a query operator are its elements.
    fn lambdas(&self, call: Node<'n>, ctx: &mut Ctx<'a, '_>) {
        let lambdas: Vec<Node<'n>> = arguments(call)
            .into_iter()
            .filter(|a| a.kind() == "lambda_expression")
            .collect();
        if lambdas.is_empty() {
            return;
        }
        let receiver = called(call).and_then(|(r, name)| Some((r?, bare(name, ctx.text))));
        let item = receiver.and_then(|(receiver, name)| {
            let Recv::Value(ty) = self.type_of(receiver, ctx, 0) else {
                return None;
            };
            if name == "ThenInclude" {
                ty.args.get(1).cloned()
            } else {
                element(&ty)
            }
        });
        for lambda in lambdas {
            let names: Vec<Node<'_>> = match lambda.child_by_field_name("parameters") {
                Some(p) if p.kind() == "parameter_list" => children(p)
                    .into_iter()
                    .filter_map(|p| p.child_by_field_name("name"))
                    .collect(),
                Some(p) => vec![p],
                None => Vec::new(),
            };
            for (at, name) in names.iter().enumerate() {
                let ty = item.clone().filter(|_| at == 0).unwrap_or_default();
                let name = source(*name, ctx.text).to_owned();
                ctx.locals.insert(name, ty);
            }
        }
    }

    fn invocation(&mut self, call: Node<'n>, ctx: &mut Ctx<'a, '_>) {
        self.lambdas(call, ctx);
        let Some((receiver, name_node)) = called(call) else {
            return;
        };
        let name = bare(name_node, ctx.text);
        let passed = arguments(call);
        if matches!(name, "SaveChanges" | "SaveChangesAsync") {
            ctx.saves = true;
        }
        if RAW_SQL.contains(&name) {
            self.unknown(ctx, name, EdgeKind::Reads, "raw SQL: tables not read", &[]);
        }
        if name == "GetCollection"
            && let Recv::Value(ty) = self.type_of(call, ctx, 0)
            && let Some(named) = ty.args.get(1)
        {
            let named = Some(named.name.clone());
            self.keyed(ctx, "mongodb", "document", named, None);
        }
        if let Some(receiver) = receiver {
            let text = source(receiver, ctx.text);
            if name == "CreateInstance" && text.ends_with("Activator") {
                self.unknown(ctx, name, EdgeKind::Calls, "reflection", &[]);
            }
            if name == "GetEnvironmentVariable" && text.ends_with("Environment") {
                return self.config_key(ctx, "", passed.first().copied());
            }
            if matches!(
                name,
                "GetValue" | "GetSection" | "GetRequiredSection" | "GetConnectionString"
            ) && let Some(prefix) = self.section(receiver, ctx)
            {
                let prefix = if name == "GetConnectionString" {
                    "ConnectionStrings".to_owned()
                } else {
                    prefix
                };
                return self.config_key(ctx, &prefix, passed.first().copied());
            }
            if let Recv::Value(ty) = self.type_of(receiver, ctx, 0) {
                if ty.decl.is_none() {
                    if matches!(ty.name.as_str(), "IMediator" | "ISender" | "IPublisher")
                        && matches!(name, "Send" | "Publish" | "CreateStream")
                    {
                        return self.send(ctx, name, passed.first().copied());
                    }
                    self.store_call(ctx, &ty, name, &passed);
                }
                self.context_call(call, ctx, &ty, name, &passed);
            }
        }
        match self.target(call, ctx) {
            Target::One(to, certainty, why) => self.calls(ctx, to, certainty, why),
            Target::Unknown(why, maybe) => {
                self.unknown(ctx, name, EdgeKind::Calls, why, &maybe);
            }
            Target::External => {}
        }
    }

    /// `context.Add(entity)` and `Include(x => x.Navigation)`.
    fn context_call(
        &mut self,
        call: Node<'n>,
        ctx: &Ctx<'a, '_>,
        ty: &Ty<'a>,
        name: &str,
        passed: &[Node<'n>],
    ) {
        let context = ty
            .decl
            .is_some_and(|d| self.holds_sets(self.world.key(&d.id)));
        if context && WRITES.contains(&name) {
            let table = match passed.first().map(|a| self.type_of(*a, ctx, 0)) {
                Some(Recv::Value(t)) => self.table_of(&element(&t).unwrap_or(t)),
                _ => None,
            };
            match table {
                Some(table) => self.access(ctx, &table, true, None),
                None => {
                    let why = "the entity type is not known";
                    self.unknown(ctx, name, EdgeKind::Writes, why, &[]);
                }
            }
        }
        if matches!(name, "Include" | "ThenInclude") {
            let from = if name == "Include" {
                element(ty)
            } else {
                ty.args.get(1).cloned()
            };
            let into = from.and_then(|f| self.included(call, &f, ctx));
            let into = into.map(|i| element(&i).unwrap_or(i));
            if let Some(table) = into.and_then(|i| self.table_of(&i)) {
                self.access(ctx, &table, false, Some("loaded by Include"));
            }
        }
    }

    /// `Send(request)` runs the handler of the request's type.
    fn send(&mut self, ctx: &Ctx<'a, '_>, name: &str, request: Option<Node<'n>>) {
        let request = match request.map(|r| self.type_of(r, ctx, 0)) {
            Some(Recv::Value(Ty {
                decl: Some(decl), ..
            })) => self.world.key(&decl.id),
            _ => {
                let why = "the request type is not known";
                self.unknown(ctx, name, EdgeKind::Calls, why, &[]);
                return;
            }
        };
        let runs: Vec<&Symbol> = self
            .world
            .handlers
            .get(request)
            .into_iter()
            .flatten()
            .flat_map(|h| self.methods_of(h, "Handle"))
            .collect();
        if runs.is_empty() || (name != "Publish" && runs.len() > 1) {
            let why = if runs.is_empty() {
                "no handler of the project takes this request"
            } else {
                "more than one handler takes this request"
            };
            self.unknown(ctx, name, EdgeKind::Calls, why, &runs);
            return;
        }
        for to in runs {
            let why = Some("request handler, by its interface");
            self.calls(ctx, to, Certainty::Inferred, why);
        }
    }

    fn creation(&mut self, node: Node<'n>, ctx: &Ctx<'a, '_>) {
        let Some(ty) = node.child_by_field_name("type") else {
            return;
        };
        let Some(decl) = self.scoped(source(ty, ctx.text), ctx).decl else {
            return;
        };
        let id = self.world.key(&decl.id);
        let written_ones = self
            .world
            .ty(id)
            .map_or_else(Vec::new, |t| t.constructors.clone());
        match pick(&written_ones, arguments(node).len()) {
            Target::One(to, certainty, why) => self.calls(ctx, to, certainty, why),
            // A primary constructor takes what no written one does.
            Target::Unknown(why, maybe) if !why.starts_with("no overload") => {
                self.unknown(ctx, &decl.name, EdgeKind::Calls, why, &maybe);
            }
            _ => {}
        }
    }

    /// `x.Set` where `x` is a database context, and navigations written to.
    /// A database context, or an interface that one implements.
    fn holds_sets(&self, ty: &'a SymbolId) -> bool {
        let interface = || {
            let symbol = self.world.ty(ty).and_then(|t| t.symbol);
            symbol.is_some_and(|s| s.kind == SymbolKind::Interface)
        };
        self.world.is_context(ty)
            || (interface()
                && self
                    .world
                    .below(ty)
                    .iter()
                    .any(|c| self.world.is_context(c)))
    }

    fn member_access(&mut self, node: Node<'n>, ctx: &Ctx<'a, '_>) {
        let (Some(receiver), Some(name)) = (
            node.child_by_field_name("expression"),
            node.child_by_field_name("name"),
        ) else {
            return;
        };
        let Recv::Value(owner) = self.type_of(receiver, ctx, 0) else {
            return;
        };
        let Some(decl) = owner.decl else { return };
        let owner = self.world.key(&decl.id);
        let generic = type_arguments(name);
        let name = bare(name, ctx.text);
        if self.holds_sets(owner) {
            let entity = if name == "Set" {
                generic
                    .first()
                    .map(|g| self.scoped(source(*g, ctx.text), ctx))
            } else {
                self.member(owner, name)
                    .filter(|t| t.name == "DbSet")
                    .and_then(|t| t.args.first().cloned())
            };
            if let Some(table) = entity.and_then(|e| self.table_of(&e)) {
                self.access(ctx, &table, written_to(node, ctx.text), None);
            }
        } else if self.world.tables.contains_key(owner)
            && written_to(node, ctx.text)
            && let Some(table) = self
                .member(owner, name)
                .and_then(|t| element(&t))
                .and_then(|e| self.table_of(&e))
        {
            let why = Some("a navigation collection is changed");
            self.access(ctx, &table, true, why);
        }
    }

    /// `entity.Member = value`: written when the changes are saved.
    fn assignment(&mut self, node: Node<'n>, ctx: &mut Ctx<'a, '_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        if source(left, ctx.text).ends_with(".CommandText") {
            let why = "raw SQL: tables not read";
            self.unknown(ctx, "CommandText", EdgeKind::Reads, why, &[]);
        }
        if left.kind() != "member_access_expression" {
            return;
        }
        let owner = left
            .child_by_field_name("expression")
            .map(|r| self.type_of(r, ctx, 0));
        if let Some(Recv::Value(ty)) = owner
            && let Some(table) = self.table_of(&ty)
        {
            ctx.changed.insert(table);
        }
    }

    fn body(&mut self, root: Node<'n>, ctx: &mut Ctx<'a, '_>, others: &BTreeSet<(usize, usize)>) {
        let own = (root.start_byte(), root.end_byte());
        let mut work = vec![root];
        while let Some(node) = work.pop() {
            let span = (node.start_byte(), node.end_byte());
            // Another function of the graph reads itself.
            if span != own && node.is_named() && others.contains(&span) {
                continue;
            }
            match node.kind() {
                "variable_declaration"
                | "foreach_statement"
                | "declaration_pattern"
                | "catch_declaration" => self.local(node, ctx),
                "invocation_expression" => self.invocation(node, ctx),
                "object_creation_expression" => self.creation(node, ctx),
                "member_access_expression" => self.member_access(node, ctx),
                "assignment_expression" => self.assignment(node, ctx),
                "element_access_expression" => {
                    let subject = node.child_by_field_name("expression");
                    if let Some(prefix) = subject.and_then(|s| self.section(s, ctx)) {
                        let key = node
                            .child_by_field_name("subscript")
                            .and_then(|s| s.named_child(0))
                            .and_then(|a| a.named_child(0));
                        self.config_key(ctx, &prefix, key);
                    }
                }
                _ => {}
            }
            let mut cursor = node.walk();
            let below: Vec<Node<'n>> = node.named_children(&mut cursor).collect();
            work.extend(below.into_iter().rev());
        }
        if ctx.saves {
            for table in std::mem::take(&mut ctx.changed) {
                let why = Some("a loaded row is changed and the changes are saved");
                self.access(ctx, &table, true, why);
            }
        }
    }

    /// `AddScoped<IService, Class>()` and its relatives.
    fn register(&mut self, file: &'a FileIndex) {
        let Some(&(text, tree)) = self.world.parsed.get(file.path.as_str()) else {
            return;
        };
        let text = text.text.as_str();
        if !text.contains("Add") {
            return;
        }
        let scope = file.symbols.iter().find(|s| is_type(s.kind));
        let project = |code: &Self, node: Node<'n>| {
            let name = match node.kind() {
                "typeof_expression" => source(node.named_child(0)?, text),
                _ => source(node, text),
            };
            // `typeof(IRepository<>)`: the name without its arguments.
            let name = name.split('<').next().unwrap_or(name);
            let decl = written(code.world.names, name, scope, 0).decl?;
            Some(code.world.key(&decl.id))
        };
        for node in walk(tree.root_node()) {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some((_, name)) = called(node) else {
                continue;
            };
            let method = bare(name, text);
            let suffix = method
                .strip_prefix("TryAdd")
                .or_else(|| method.strip_prefix("Add"));
            let lifetime = REGISTER.iter().find(|l| suffix == Some(**l));
            let lifetime = match lifetime {
                Some(l) => l.to_ascii_lowercase(),
                None if matches!(method, "AddDbContext" | "AddDbContextPool") => "scoped".into(),
                None if method == "AddHostedService" => "singleton".into(),
                None => continue,
            };
            let passed = arguments(node);
            let mut types: Vec<Option<&SymbolId>> = type_arguments(name)
                .iter()
                .map(|g| project(self, *g))
                .collect();
            if types.is_empty() {
                types = passed
                    .iter()
                    .filter(|a| a.kind() == "typeof_expression")
                    .map(|a| project(self, *a))
                    .collect();
            }
            // A factory that creates one known class, or asks for one.
            if types.len() == 1
                && let Some(lambda) = passed.iter().find(|a| a.kind() == "lambda_expression")
                && let Some(body) = lambda.child_by_field_name("body")
            {
                if body.kind() == "object_creation_expression"
                    && let Some(made) = body.child_by_field_name("type")
                {
                    types.push(project(self, made));
                } else if body.kind() == "invocation_expression"
                    && let Some((_, asked)) = called(body)
                    && matches!(bare(asked, text), "GetRequiredService" | "GetService")
                    && let Some(&wanted) = type_arguments(asked).first()
                {
                    types.push(project(self, wanted));
                }
            }
            let (service, class) = match types[..] {
                [Some(one)] => (one, one),
                [Some(service), Some(class)] => (service, class),
                _ => continue,
            };
            // An interface does not implement itself: what does is not said.
            let interface = self.world.ty(service).and_then(|t| t.symbol);
            let itself =
                service == class && interface.is_some_and(|s| s.kind == SymbolKind::Interface);
            if !itself {
                self.world
                    .registered
                    .entry(service)
                    .or_default()
                    .insert(class);
            }
            let id = super::declare::provider(&self.world, self.graph, service);
            // A second class for the same service joins the first.
            if !itself {
                let to = super::type_id(class);
                self.graph
                    .edge(&id, &to, EdgeKind::ImplementedBy, Certainty::Exact, None);
            }
            if let Some(node) = self.graph.get_mut(&id) {
                node.facts.insert("lifetime".into(), lifetime);
            }
        }
    }

    fn functions(&mut self, file: &'a FileIndex) {
        let Some(&(text, tree)) = self.world.parsed.get(file.path.as_str()) else {
            return;
        };
        let text = text.text.as_str();
        let spans = by_span(tree);
        let functions: Vec<&Symbol> = file
            .symbols
            .iter()
            .filter(|s| self.graph.has(&function_id(&s.id)))
            .collect();
        let own: BTreeSet<(usize, usize)> = functions
            .iter()
            .map(|s| (s.span.start_byte, s.span.end_byte))
            .collect();
        let top: Vec<&Symbol> = functions
            .iter()
            .copied()
            .filter(|s| s.kind == SymbolKind::Function)
            .collect();
        let redis = file
            .imports
            .iter()
            .any(|i| i.ends_with("StackExchange.Redis"));
        let named = |i: &'a String| {
            let name = i.trim_end_matches(';').trim();
            name.rsplit(' ').next().unwrap_or(name)
        };
        let mut seen: BTreeSet<&'a str> = file.imports.iter().map(named).collect();
        seen.extend(file.symbols.iter().map(|s| s.namespace.as_str()));
        seen.extend(
            self.world
                .files
                .iter()
                .flat_map(|f| &f.imports)
                .filter(|i| i.contains("global "))
                .map(named),
        );
        let context = |id: String, ty, scope| Ctx {
            id,
            ty,
            scope,
            text,
            locals: HashMap::new(),
            top: &top,
            redis,
            seen: &seen,
            saves: false,
            changed: BTreeSet::new(),
        };
        for symbol in &functions {
            let Some(&node) = spans.get(&(symbol.span.start_byte, symbol.span.end_byte)) else {
                continue;
            };
            let ty = symbol.parent.as_ref().map(|p| self.world.key(p));
            let mut ctx = context(function_id(&symbol.id), ty, Some(*symbol));
            for param in parameters(node) {
                let field = |name| {
                    let found = param.child_by_field_name(name);
                    found.map_or("", |n| source(n, text))
                };
                let ty = self.scoped(field("type"), &ctx);
                ctx.locals.insert(field("name").to_owned(), ty);
            }
            self.body(node, &mut ctx, &own);
        }
        let statements: Vec<Node<'_>> = children(tree.root_node())
            .into_iter()
            .filter(|n| n.kind() == "global_statement")
            .collect();
        let Some(first) = statements.first() else {
            return;
        };
        let id = format!("f:{}#<top-level>~1", file.path);
        let node = GraphNode::new(id, NodeKind::Function, "<top-level>", LANGUAGE)
            .at(&file.path, first.start_position().row as u32 + 1)
            .fact("symbol", "top-level")
            .fact("statements", statements.len().to_string());
        let id = self.graph.node(node);
        let from = format!("file:{}", file.path);
        self.graph
            .edge(&from, &id, EdgeKind::Contains, Certainty::Exact, None);
        let mut ctx = context(id, None, None);
        for statement in statements {
            self.body(statement, &mut ctx, &own);
        }
    }
}

/// The first argument of a cache or Redis call: a literal, or an interpolated
/// string with every hole as `*`. `None` if it is computed.
fn key_pattern(node: Node<'_>, text: &str) -> Option<String> {
    if let Some(literal) = string_value(node, text) {
        return Some(literal);
    }
    if node.kind() != "interpolated_string_expression" {
        return None;
    }
    let mut pattern = String::new();
    for part in children(node) {
        match part.kind() {
            "string_content" => pattern.push_str(source(part, text)),
            "interpolation" => pattern.push('*'),
            _ => {}
        }
    }
    // Only holes say nothing about the key.
    pattern.chars().any(|c| c != '*').then_some(pattern)
}

/// Whether the chain that starts at a set ends in a change.
fn written_to(node: Node<'_>, text: &str) -> bool {
    let mut at = node;
    for _ in 0..DEPTH {
        let Some(parent) = at.parent() else { break };
        let same = |field| {
            parent
                .child_by_field_name(field)
                .is_some_and(|c| c.id() == at.id())
        };
        match parent.kind() {
            "member_access_expression" if same("expression") => {
                let name = parent.child_by_field_name("name");
                if name.is_some_and(|n| WRITES.contains(&bare(n, text))) {
                    return true;
                }
            }
            "invocation_expression" if same("function") => {}
            _ => break,
        }
        at = parent;
    }
    false
}

/// Registrations of every file first, so that every call sees them.
pub(super) fn read<'a: 'n, 'n>(world: World<'a, 'n>, graph: &mut Builder) -> World<'a, 'n> {
    let mut methods: BTreeMap<&str, Vec<&Symbol>> = BTreeMap::new();
    for (_, ty) in world.all_types() {
        for (name, found) in &ty.methods {
            methods.entry(*name).or_default().extend(found);
        }
    }
    let files = world.files.clone();
    let mut code = Code {
        world,
        graph,
        methods,
    };
    for file in &files {
        code.register(file);
    }
    for file in &files {
        code.functions(file);
    }
    code.world
}
