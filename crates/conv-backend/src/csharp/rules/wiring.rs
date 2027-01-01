//! Services (PLAN step B1): what the program registers, and how an object of a
//! registered class, a handler or a controller is made for one request.
//!
//! A registration counts only as `Add{Singleton,Scoped,Transient}<I, K>()` (or
//! `<K>()`) in a statement the program certainly runs: a top-level statement,
//! or a direct statement of an extension method such a statement calls. Every
//! other way to register a service is named, and what needs it stays a stub.
//! A way that can put another class behind any name closes all of them.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Diagnostic, Plan, Project as Sources, Symbol, SymbolId, SymbolKind};
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser};

use super::body::{self, children, walk};
use super::items::File;
use super::types::{Kind, Project, Ty, has};
use crate::csharp::syntax::takes_this;

/// The setting that holds the table, in one file of the project.
pub(in crate::csharp) const WIRING: &str = "wiring";

/// How deep extension methods and dependencies are followed.
const DEEPEST: usize = 8;

/// Names that replace or add registrations in ways that are not read.
const ANY_NAME: &[&str] = &[
    ".Scan(",
    "RegisterAssemblyTypes",
    "UseServiceProviderFactory",
    "ContainerBuilder",
    "ServiceDescriptor",
    "RegisterModule",
    "Decorate",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Lifetime {
    Singleton,
    Scoped,
    Transient,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Registration {
    /// As written, without `global::`.
    pub(super) service: String,
    pub(super) implementation: String,
    pub(super) lifetime: Lifetime,
    /// `p => p.GetRequiredService<K>()`: the one object of `K`, not another.
    #[serde(default)]
    pub(super) forwards: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Table {
    pub(super) registered: Vec<Registration>,
    /// Service name and why it is not wired.
    pub(super) refused: BTreeMap<String, String>,
    /// Every registration that is not in `registered`, where it stands.
    pub(super) named: Vec<String>,
    /// Each `using` alias of the project and what it stands for.
    #[serde(default)]
    pub(super) aliases: BTreeMap<String, BTreeSet<String>>,
}

impl Table {
    pub(super) fn read(plan: &Plan) -> Self {
        plan.files
            .iter()
            .find_map(|f| f.settings.get(WIRING))
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default()
    }

    /// An open registration as one for each `T` a class was made for. A closed
    /// one of the same service wins, as in the container, and so does one in a
    /// form that is not read: the plain class never takes its place.
    pub(super) fn close(&mut self, made: &[(String, String, String)]) {
        let (open, mut closed): (Vec<Registration>, Vec<Registration>) =
            std::mem::take(&mut self.registered)
                .into_iter()
                .partition(|one| one.service.ends_with("<>"));
        let own: BTreeSet<String> = closed
            .iter()
            .map(|one| keyed(&one.service))
            .chain(self.refused.keys().cloned())
            .collect();
        for one in open {
            let (service, class) = (short(&one.service), short(&one.implementation));
            for (template, arg, name) in made {
                let written = format!("{}<{arg}>", one.service.trim_end_matches("<>"));
                // Through an alias it may be the service of its own registration.
                let meant = self.aliases.get(arg.trim_end_matches('?'));
                let other = meant.is_some_and(|meant| {
                    meant
                        .iter()
                        .any(|m| own.contains(&keyed(&unaliased(&written, &[(arg.as_str(), m)]))))
                });
                if template != service || other || own.contains(&keyed(&written)) {
                    continue;
                }
                if let Some((_, _, implementation)) =
                    made.iter().find(|m| m.0 == class && m.1 == *arg)
                {
                    closed.push(Registration {
                        service: name.clone(),
                        implementation: implementation.clone(),
                        ..one.clone()
                    });
                }
            }
        }
        self.registered = closed;
    }
}

// ---- reading ----

struct Source<'a> {
    path: &'a str,
    text: &'a str,
    tree: tree_sitter::Tree,
}

fn written<'a>(source: &Source<'a>, node: Node<'_>) -> &'a str {
    source.text.get(node.byte_range()).unwrap_or_default()
}

/// The last part of a type name, without its type arguments.
fn short(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit(['.', ':']).next().unwrap_or(name).trim()
}

/// What makes two registrations one service: the type arguments too. Names are
/// taken without their namespaces, as the classes for each `T` are.
pub(super) fn keyed(service: &str) -> String {
    match service.split_once('<') {
        Some((head, args)) => {
            // `Order?` of a class is the same service as `Order`.
            let args = args.split_whitespace().collect::<String>().replace('?', "");
            let args: String = args
                .split_inclusive(['<', ',', '>'])
                .map(|part| part.rsplit(['.', ':']).next().unwrap_or(part))
                .collect();
            format!("{}<{args}", short(head))
        }
        None => short(service).to_owned(),
    }
}

/// `text` with each name that is an alias written as what it stands for.
fn unaliased<T: AsRef<str>>(text: &str, aliases: &[(&str, T)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        // `Shop.Name` is a member of `Shop`, not the alias.
        let found = aliases.iter().find(|a| a.0 == word && !out.ends_with('.'));
        out.push_str(found.map_or(word, |a| a.1.as_ref()));
        let mut chars = after.chars();
        out.extend(chars.next());
        rest = chars.as_str();
    }
    out
}

/// The `using Name = Type;` lines of a file, those for every file only if
/// `global`.
fn aliases_of<'a>(source: &Source<'a>, global: bool) -> Vec<(&'a str, &'a str)> {
    walk(source.tree.root_node())
        .into_iter()
        .filter(|n| n.kind() == "using_directive")
        .filter_map(|n| {
            let line = written(source, n).trim_end_matches(';');
            let everywhere = line.starts_with("global ");
            let line = line.trim_start_matches("global ").strip_prefix("using ")?;
            let (name, means) = line.split_once('=')?;
            (everywhere || !global).then_some((name.trim(), means.trim()))
        })
        .collect()
}

/// `target.Name<A, B>(args)`: the target, the name, the type arguments and the
/// value arguments.
struct Call<'t> {
    target: Option<Node<'t>>,
    name: Node<'t>,
    types: Vec<Node<'t>>,
    values: Vec<Node<'t>>,
}

fn call<'t>(node: Node<'t>) -> Option<Call<'t>> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let function = node.child_by_field_name("function")?;
    let (target, mut name) = match function.kind() {
        "member_access_expression" => (
            function.child_by_field_name("expression"),
            function.child_by_field_name("name")?,
        ),
        _ => (None, function),
    };
    let mut types = Vec::new();
    if name.kind() == "generic_name" {
        let parts = children(name);
        types = parts
            .iter()
            .find(|c| c.kind() == "type_argument_list")
            .map(|list| children(*list))
            .unwrap_or_default();
        name = *parts.first()?;
    }
    let values = node
        .child_by_field_name("arguments")
        .map(children)
        .unwrap_or_default();
    Some(Call {
        target,
        name,
        types,
        values,
    })
}

fn lifetime(name: &str) -> Option<Lifetime> {
    match name {
        "AddSingleton" => Some(Lifetime::Singleton),
        "AddScoped" => Some(Lifetime::Scoped),
        "AddTransient" => Some(Lifetime::Transient),
        _ => None,
    }
}

/// `services` or `x.Services`, alone or at the start of a chain of calls.
fn on_services(source: &Source<'_>, mut target: Node<'_>) -> bool {
    loop {
        let text = written(source, target);
        if text == "services" || text.ends_with(".Services") {
            return true;
        }
        match call(target).and_then(|c| c.target) {
            Some(next) => target = next,
            None => return false,
        }
    }
}

/// The type a value argument registers, where the text says it.
fn made_of<'a>(source: &Source<'a>, value: Node<'_>) -> Option<&'a str> {
    let value = children(value).into_iter().next_back().unwrap_or(value);
    match value.kind() {
        "typeof_expression" => value
            .child_by_field_name("type")
            .map(|t| written(source, t)),
        "object_creation_expression" => value
            .child_by_field_name("type")
            .map(|t| written(source, t)),
        "member_access_expression" => value
            .child_by_field_name("expression")
            .map(|t| written(source, t)),
        "lambda_expression" => {
            let body = value.child_by_field_name("body")?;
            (body.kind() == "object_creation_expression")
                .then(|| body.child_by_field_name("type"))
                .flatten()
                .map(|t| written(source, t))
        }
        _ => None,
    }
}

/// `IRepository<>` of `typeof(IRepository<>)`.
fn open_type(source: &Source<'_>, value: Node<'_>) -> Option<String> {
    let value = children(value).into_iter().next_back().unwrap_or(value);
    (value.kind() == "typeof_expression").then_some(())?;
    let named: String = written(source, value.child_by_field_name("type")?)
        .split_whitespace()
        .collect();
    named
        .ends_with("<>")
        .then(|| named.trim_start_matches("global::").to_owned())
}

/// `K` of `p => p.GetRequiredService<K>()` or `GetService<K>()`, asked of the
/// lambda's own parameter and nothing more.
fn forwarded<'a>(source: &Source<'a>, value: Node<'_>) -> Option<&'a str> {
    let lambda = children(value).into_iter().next_back().unwrap_or(value);
    (lambda.kind() == "lambda_expression").then_some(())?;
    let parameters = written(source, lambda.child_by_field_name("parameters")?);
    let parameter = parameters.trim_matches(['(', ')']).trim();
    let mut body = lambda.child_by_field_name("body")?;
    // `GetService<K>()!`
    if body.kind() == "postfix_unary_expression" && written(source, body).ends_with('!') {
        body = children(body).into_iter().next()?;
    }
    let c = call(body)?;
    let asked = written(source, c.target?) == parameter
        && matches!(written(source, c.name), "GetRequiredService" | "GetService")
        && c.values.is_empty();
    match c.types.as_slice() {
        [made] if asked => Some(written(source, *made)),
        _ => None,
    }
}

/// What the whole program registers.
pub(in crate::csharp) fn registrations(project: &Sources, sources: &[String]) -> Table {
    let mut parser = Parser::new();
    let mut table = Table::default();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return table;
    }
    let read: Vec<Source<'_>> = project
        .files
        .iter()
        .filter(|f| sources.contains(&f.path))
        .filter_map(|f| {
            let tree = parser.parse(&f.text, None)?;
            Some(Source {
                path: &f.path,
                text: &f.text,
                tree,
            })
        })
        .collect();

    // Extension methods of the project on the service collection.
    let mut extensions: BTreeMap<&str, Vec<(usize, Node<'_>)>> = BTreeMap::new();
    for (at, source) in read.iter().enumerate() {
        for node in walk(source.tree.root_node()) {
            if node.kind() != "method_declaration" {
                continue;
            }
            let extends = node.child_by_field_name("parameters").is_some_and(|list| {
                children(list).first().is_some_and(|p| {
                    takes_this(*p, source.text)
                        && written(source, *p).contains("IServiceCollection")
                })
            });
            if let (true, Some(name)) = (extends, node.child_by_field_name("name")) {
                extensions
                    .entry(written(source, name))
                    .or_default()
                    .push((at, node));
            }
        }
    }

    let everywhere: Vec<(&str, &str)> = read.iter().flat_map(|s| aliases_of(s, true)).collect();
    let aliases: Vec<Vec<(&str, &str)>> = read
        .iter()
        .map(|s| {
            let mut own = aliases_of(s, false);
            own.extend(&everywhere);
            own
        })
        .collect();
    for (name, means) in aliases.iter().flatten() {
        let meant = table.aliases.entry((*name).to_owned()).or_default();
        meant.insert((*means).to_owned());
    }

    // The statements that certainly run.
    let mut certain: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut work: Vec<(usize, Node<'_>, usize)> = Vec::new();
    for (at, source) in read.iter().enumerate() {
        for node in children(source.tree.root_node()) {
            if node.kind() != "global_statement" {
                continue;
            }
            // Past a `return`, nothing is certain.
            if walk(node).iter().any(|n| n.kind() == "return_statement")
                && !walk(node).iter().any(|n| n.kind() == "lambda_expression")
            {
                break;
            }
            work.extend(children(node).into_iter().map(|n| (at, n, 0)));
        }
    }
    let mut followed: BTreeSet<&str> = BTreeSet::new();
    let mut found: Vec<Registration> = Vec::new();
    while let Some((at, statement, depth)) = work.pop() {
        if statement.kind() != "expression_statement" {
            continue;
        }
        let source = &read[at];
        let mut next = children(statement).into_iter().next();
        while let Some(node) = next {
            let Some(c) = call(node) else { break };
            next = c.target;
            let name = written(source, c.name);
            let services = c.target.is_some_and(|t| on_services(source, t));
            if services
                && let Some(lifetime) = lifetime(name)
                && c.values.is_empty()
                && let (Some(service), Some(made)) = (c.types.first(), c.types.last())
                && c.types.len() <= 2
            {
                let plain =
                    |n: Node<'_>| written(source, n).trim_start_matches("global::").to_owned();
                certain.insert((at, node.start_byte()));
                found.push(Registration {
                    service: unaliased(&plain(*service), &aliases[at]),
                    implementation: plain(*made),
                    lifetime,
                    forwards: false,
                });
                continue;
            }
            if services
                && let Some(lifetime) = lifetime(name)
                && let ([service], [value]) = (c.types.as_slice(), c.values.as_slice())
                && let Some(made) = forwarded(source, *value)
            {
                let plain = |t: &str| t.trim_start_matches("global::").to_owned();
                certain.insert((at, node.start_byte()));
                found.push(Registration {
                    service: unaliased(&plain(written(source, *service)), &aliases[at]),
                    implementation: plain(made),
                    lifetime,
                    forwards: true,
                });
                continue;
            }
            // `AddScoped(typeof(IRepository<>), typeof(Repository<>))`.
            if services
                && let Some(lifetime) = lifetime(name)
                && c.types.is_empty()
                && let [service, made] = c.values.as_slice()
                && let (Some(service), Some(made)) =
                    (open_type(source, *service), open_type(source, *made))
            {
                certain.insert((at, node.start_byte()));
                found.push(Registration {
                    service,
                    implementation: made,
                    lifetime,
                    forwards: false,
                });
                continue;
            }
            // An extension method of the project, followed once.
            if let Some(methods) = extensions.get(name)
                && c.target.is_some_and(|t| on_services(source, t))
                && depth < DEEPEST
                && methods.len() == 1
                && followed.insert(name)
            {
                let (in_file, method) = methods[0];
                let Some(body) = method.child_by_field_name("body") else {
                    continue;
                };
                if body.kind() != "block" {
                    continue;
                }
                for inner in children(body) {
                    if walk(inner).iter().any(|n| n.kind() == "return_statement")
                        && inner.kind() != "expression_statement"
                    {
                        break;
                    }
                    work.push((in_file, inner, depth + 1));
                }
            }
        }
    }

    // Every registration anywhere, to tell whether another one takes over.
    let mut mentions: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    let mut others: Vec<(String, Option<String>)> = Vec::new();
    let mut closed = None;
    for (at, source) in read.iter().enumerate() {
        if let Some(name) = ANY_NAME.iter().find(|n| source.text.contains(**n)) {
            closed = Some(format!("{}: {name}", source.path));
        }
        for node in walk(source.tree.root_node()) {
            let Some(c) = call(node) else { continue };
            let name = written(source, c.name);
            if !c.target.is_some_and(|t| on_services(source, t)) {
                continue;
            }
            let adds = name.starts_with("Add")
                || name.starts_with("TryAdd")
                || matches!(name, "Replace" | "RemoveAll" | "Insert");
            if !adds {
                continue;
            }
            let service = c
                .types
                .first()
                .map(|t| written(source, *t))
                .or_else(|| c.values.first().and_then(|v| made_of(source, *v)));
            let wired = certain.contains(&(at, node.start_byte()));
            if !wired && !followed.contains(name) {
                let line = source.text[..c.name.start_byte()].lines().count();
                let types = c.types.iter().map(|t| written(source, *t));
                let types = types.collect::<Vec<_>>().join(", ");
                let types = if types.is_empty() {
                    String::new()
                } else {
                    format!("<{types}>")
                };
                others.push((
                    format!("{} line {line}: {name}{types}", source.path),
                    service.map(|s| keyed(&unaliased(s, &aliases[at]))),
                ));
            }
            match service {
                Some(service) => mentions
                    .entry(keyed(&unaliased(service, &aliases[at])))
                    .or_default()
                    .push(certain.contains(&(at, node.start_byte()))),
                // Its service cannot be read: it may be any of them.
                None if (lifetime(name).is_some()
                    || name.starts_with("TryAdd")
                    || name == "Add")
                    && !c.values.is_empty() =>
                {
                    closed = Some(format!(
                        "{}: a registration whose service cannot be read",
                        source.path
                    ));
                }
                None => {}
            }
        }
    }

    for (service, seen) in &mentions {
        let why = match seen.as_slice() {
            [true] => continue,
            [_] => "it is registered in a form or a place that is not read",
            _ => "it is registered more than once",
        };
        table.refused.insert(service.clone(), why.to_owned());
    }
    for (place, service) in others {
        let why = service
            .and_then(|s| table.refused.get(&s).cloned())
            .unwrap_or_else(|| "this form of registration is not read".to_owned());
        table.named.push(format!("{place}: not wired: {why}"));
    }
    for one in found {
        let service = keyed(&one.service);
        let why = closed
            .as_ref()
            .map(|why| format!("registrations cannot all be read ({why})"))
            .or_else(|| table.refused.get(&service).cloned());
        match why {
            Some(why) => {
                table.named.push(format!(
                    "{} as {}: not wired: {why}",
                    one.implementation, one.service
                ));
                table.refused.insert(service, why);
            }
            None => table.registered.push(one),
        }
    }
    table
}

// ---- making ----

/// What a class takes: its own line and its one constructor.
fn taken<'a>(project: &Project<'a>, class: &'a Symbol) -> impl Iterator<Item = &'a str> {
    let line = (class.kind != SymbolKind::Record)
        .then_some(&class.params)
        .into_iter()
        .flatten();
    let constructors = project
        .members(&class.id)
        .iter()
        .filter(|m| m.kind == SymbolKind::Constructor)
        .flat_map(|m| m.params.iter());
    line.chain(constructors).map(|p| p.type_name.as_str())
}

/// The token writer of the known shape (`token.rs`).
fn is_writer(project: &Project<'_>, class: &Symbol) -> bool {
    project
        .path(&class.id)
        .is_some_and(|path| project.token().is_some_and(|t| t.writes(path, &class.name)))
}

/// Every parameter is the sender or a registered service.
pub(super) fn all_given(project: &Project<'_>, class: &Symbol) -> bool {
    let Some(class) = project.symbol(&class.id) else {
        return false;
    };
    if is_writer(project, class) {
        return true;
    }
    let one = project
        .members(&class.id)
        .iter()
        .filter(|m| m.kind == SymbolKind::Constructor)
        .count()
        <= 1;
    one && taken(project, class)
        .all(|t| matches!(project.given(t, class), Some(Ty::Sender | Ty::Shared(_))))
}

/// Whether everything below the class can be made, as far as the index
/// says: a route of a controller that cannot be built stays closed.
pub(super) fn buildable<'a>(project: &Project<'a>, class: &'a Symbol, depth: usize) -> bool {
    depth <= DEEPEST
        && all_given(project, class)
        && taken(project, class).all(|written| match project.given(written, class) {
            Some(Ty::Sender) => true,
            Some(Ty::Shared(id)) if project.is_context(&id) || project.is_caller(&id) => true,
            Some(Ty::Shared(id)) => project.symbol(&id).is_some_and(|next| {
                stateless(project, next).is_ok()
                    && lifetime_of(project, &id).is_ok()
                    && buildable(project, next, depth + 1)
            }),
            _ => false,
        })
}

/// The lifetime of a registered class. Two services served by one class are
/// two objects in .NET and one here, so that is refused.
fn lifetime_of(project: &Project<'_>, class: &SymbolId) -> Result<Option<Lifetime>, &'static str> {
    let mut found = project
        .wired()
        .values()
        .filter(|(made, _)| made == class)
        .map(|(_, l)| *l);
    let first = found.next();
    match found.next() {
        Some(_) => Err("it is registered for two services"),
        None => Ok(first),
    }
}

/// Whether a class gets `conv_make`: it serves a service or handles a request.
pub(super) fn is_made(project: &Project<'_>, class: &Symbol) -> bool {
    project.wired().values().any(|(made, _)| *made == class.id)
        || class
            .bases
            .iter()
            .any(|b| b.trim().starts_with("IRequestHandler<"))
}

/// Whether one object can be used by many without any of them changing it:
/// only what is fixed when it is made.
pub(super) fn stateless(project: &Project<'_>, class: &Symbol) -> Result<(), String> {
    // Its options are fixed by its shape.
    if is_writer(project, class) {
        return Ok(());
    }
    for field in project.fields(class) {
        let kept = matches!(field.ty, Some(Ty::Sender | Ty::Shared(_)));
        let fixed = field.symbol.is_none_or(|s| {
            s.kind == SymbolKind::Field
                && has(s, "readonly")
                && field.ty.as_ref().is_none_or(|t| kept || t.is_value())
        });
        if !fixed {
            return Err(format!(
                "`{}` keeps state that changes, or may: one shared object is not copied",
                field.source
            ));
        }
    }
    Ok(())
}

/// A scoped service below a singleton, or a class that needs itself.
fn check_below<'a>(
    project: &Project<'a>,
    class: &'a Symbol,
    singleton: bool,
    above: &mut Vec<SymbolId>,
) -> Result<(), String> {
    if above.contains(&class.id) || above.len() > DEEPEST {
        return Err(format!("{} needs itself to be made", class.name));
    }
    above.push(class.id.clone());
    for written in taken(project, class) {
        let Some(Ty::Shared(id)) = project.injected(written, class) else {
            continue;
        };
        // One made for the whole program would keep the first request's caller.
        if singleton && project.is_caller(&id) {
            return Err("it is a singleton and reads the request".to_owned());
        }
        let Some(next) = project.symbol(&id) else {
            continue;
        };
        // A `DbContext` is scoped, and is not made from its own constructor.
        let context = project.is_context(&id);
        if singleton && (context || lifetime_of(project, &id) == Ok(Some(Lifetime::Scoped))) {
            return Err(format!(
                "it is a singleton and takes `{written}`, which is scoped (ASP.NET refuses this)"
            ));
        }
        if !context {
            check_below(project, next, singleton, above)?;
        }
    }
    above.pop();
    Ok(())
}

/// The names kept by a constructor that only stores what it is given:
/// (field, parameter).
fn kept(file: &File<'_, '_>, constructor: &Symbol) -> Option<Vec<(String, String)>> {
    let node = file.node(constructor)?;
    if children(node)
        .iter()
        .any(|c| c.kind() == "constructor_initializer")
    {
        return None;
    }
    let mut body = node.child_by_field_name("body")?;
    if body.kind() == "arrow_expression_clause" {
        body = children(body).into_iter().next()?;
    }
    let statements = match body.kind() {
        "block" => children(body),
        _ => vec![body],
    };
    let mut pairs = Vec::new();
    for mut statement in statements {
        if statement.kind() == "comment" {
            continue;
        }
        if statement.kind() == "expression_statement" {
            statement = children(statement).into_iter().next()?;
        }
        if statement.kind() != "assignment_expression" {
            return None;
        }
        let parts = children(statement);
        let (left, right) = (parts.first()?, parts.last()?);
        let left = body::text(file, *left);
        let right = body::text(file, *right);
        if !body::text(file, statement)[left.len()..]
            .trim_start()
            .starts_with('=')
        {
            return None;
        }
        let field = left.strip_prefix("this.").unwrap_or(left);
        constructor.params.iter().find(|p| p.name == right)?;
        pairs.push((field.to_owned(), right.to_owned()));
    }
    Some(pairs)
}

/// The `DbContext` of the request: one for each scope, as EF's scoped context.
pub(super) fn context(file: &File<'_, '_>, class: &SymbolId) -> String {
    let project = &file.project;
    let address = project.facts().and_then(|f| f.address.clone());
    let address = address.unwrap_or_default();
    let keys: Vec<String> = address.keys.iter().map(|k| format!("{k:?}")).collect();
    let fallback = address
        .fallback
        .map_or_else(|| "None".to_owned(), |f| format!("Some({f:?})"));
    format!(
        "scope.get(|| Ok(crate::conv_db::Context::<{}>::new(&[{}], {fallback})))?",
        project.name(class, &file.uses),
        keys.join(", ")
    )
}

/// The statements that fetch what the class takes, and its struct literal.
pub(super) fn construct<'a>(
    file: &File<'a, '_>,
    class: &'a Symbol,
) -> Result<(Vec<String>, String), (&'static str, String)> {
    // The token writer takes its options, which are made from the set-up.
    if let Some(made) = super::token::made(file, class) {
        return Ok(made);
    }
    let project = &file.project;
    let controller = project.kind(class) == Kind::Controller;
    let other = |why: &str| ("BE-X007", why.to_owned());
    if !matches!(project.kind(class), Kind::Data | Kind::Controller)
        || class.kind == SymbolKind::Record
        || (has(class, "partial") && !super::translate::mapper::is_mapper(project, class))
        || has(class, "abstract")
        || !class.type_params.is_empty()
    {
        return Err(other("no rule makes an object of this kind of class"));
    }
    // Its own constructor says nothing of what a base's one sets.
    if super::inherit::made(project, class) {
        return Err(("BE-X003", "its base has a constructor".into()));
    }
    let constructors: Vec<&Symbol> = project
        .members(&class.id)
        .iter()
        .copied()
        .filter(|m| m.kind == SymbolKind::Constructor)
        .collect();
    let (params, pairs) = match constructors.as_slice() {
        [] => (
            &class.params,
            class
                .params
                .iter()
                .map(|p| (p.name.clone(), p.name.clone()))
                .collect(),
        ),
        [one] if class.params.is_empty() => (
            &one.params,
            kept(file, one)
                .ok_or_else(|| other("its constructor does more than keep what it is given"))?,
        ),
        _ => return Err(other("it has more than one constructor")),
    };
    let registered = lifetime_of(project, &class.id).map_err(|why| ("BE-X003", why.to_owned()))?;
    if !controller {
        stateless(project, class).map_err(|why| ("BE-X003", why))?;
        let singleton = registered == Some(Lifetime::Singleton);
        check_below(project, class, singleton, &mut Vec::new()).map_err(|why| ("BE-X003", why))?;
    }
    let mut lets = Vec::new();
    for (i, param) in params.iter().enumerate() {
        let value = match project.given(&param.type_name, class) {
            Some(Ty::Sender) if registered.is_none() => {
                "crate::conv_runtime::Sender::new(scope.clone())".to_owned()
            }
            Some(Ty::Shared(id)) if project.is_context(&id) => context(file, &id),
            Some(Ty::Shared(id)) if project.is_caller(&id) => {
                "crate::conv_db::Caller::of(scope)".to_owned()
            }
            Some(Ty::Shared(id)) => format!("{}::conv_make(scope)?", project.name(&id, &file.uses)),
            _ => {
                let why = project
                    .refused(&param.type_name)
                    .map(|w| format!(": {w}"))
                    .unwrap_or_default();
                return Err((
                    "BE-X003",
                    format!("it takes `{}`, which is not wired{why}", param.type_name),
                ));
            }
        };
        lets.push(format!("let a{i} = {value};"));
    }
    let mut left: Vec<(String, String)> = pairs;
    let mut fields = Vec::new();
    for field in project.fields(class) {
        let Some(ty) = &field.ty else { continue };
        let value = match left.iter().position(|(f, _)| *f == field.source) {
            Some(at) => {
                let (_, param) = left.swap_remove(at);
                let i = params
                    .iter()
                    .position(|p| p.name == param)
                    .ok_or_else(|| other("a value it keeps is not a parameter"))?;
                if project.given(&params[i].type_name, class).as_ref() != Some(ty) {
                    return Err(other("a field and what it is given differ in type"));
                }
                format!("a{i}.clone()")
            }
            None => match ty {
                Ty::Sender => "Default::default()".to_owned(),
                _ => body::field_default(file, class, field.symbol, ty)
                    .ok_or_else(|| other("a field has no start value"))?,
            },
        };
        fields.push(format!("{}: {value}", field.name));
    }
    // A primary constructor parameter need not be a field.
    if !constructors.is_empty() && !left.is_empty() {
        return Err(other(
            "its constructor stores a value in something with no field",
        ));
    }
    let literal = if fields.is_empty() {
        "Self {}".to_owned()
    } else {
        format!("Self {{ {} }}", fields.join(", "))
    };
    Ok((lets, literal))
}

/// Whether `conv_make` of this class gives an object nothing else holds.
pub(super) fn fresh(project: &Project<'_>, class: &SymbolId) -> bool {
    !matches!(
        lifetime_of(project, class),
        Ok(Some(Lifetime::Singleton | Lifetime::Scoped))
    )
}

/// `conv_new` of a controller, or `conv_make` of a class that is injected or
/// handles requests.
pub(super) fn maker<'a>(file: &mut File<'a, '_>, class: &'a Symbol) -> String {
    let controller = file.project.kind(class) == Kind::Controller;
    let lifetime = lifetime_of(&file.project, &class.id).ok().flatten();
    let made = construct(file, class);
    let body = match &made {
        Ok((lets, literal)) => {
            let lets: String = lets.iter().map(|l| format!("        {l}\n")).collect();
            match lifetime {
                _ if controller => format!("{lets}        Ok({literal})\n"),
                Some(Lifetime::Singleton) => format!(
                    "        crate::conv_runtime::singletons().get(|| {{\n{lets}        Ok({literal})\n        }})\n"
                ),
                Some(Lifetime::Scoped) => {
                    format!("        scope.get(|| {{\n{lets}        Ok({literal})\n        }})\n")
                }
                _ => format!("{lets}        Ok(std::sync::Arc::new({literal}))\n"),
            }
        }
        Err((code, why)) => {
            file.note(
                code,
                format!("{}: it is not made: {why}", class.name),
                class,
            );
            format!("        Err(AppError::not_converted({code:?}))\n")
        }
    };
    let used = body.contains("scope");
    let scope = if used { "scope" } else { "_scope" };
    let (name, ret) = if controller {
        ("conv_new", "Self")
    } else {
        ("conv_make", "std::sync::Arc<Self>")
    };
    format!(
        "    pub fn {name}({scope}: &crate::conv_runtime::Scope) -> AppResult<{ret}> {{\n{body}    }}\n"
    )
}

/// The trait whose `impl` holds the method, where `items` writes one: only
/// where the class has every member of the interface.
fn in_trait(project: &Project<'_>, class: &Symbol, method: &Symbol) -> Option<SymbolId> {
    let same = |a: &Symbol, b: &Symbol| {
        a.kind == SymbolKind::Method
            && a.name == b.name
            && a.params.len() == b.params.len()
            && a.params
                .iter()
                .zip(&b.params)
                .all(|(a, b)| a.type_name == b.type_name)
    };
    class.bases.iter().find_map(|base| {
        let interface = project
            .find(base, Some(class))
            .filter(|s| s.kind == SymbolKind::Interface)?;
        let members = project.members(&interface.id);
        let written = |m: &&Symbol| {
            m.kind == SymbolKind::Method
                && !has(m, "static")
                && m.type_params.is_empty()
                && project.returns(m, Some(interface)).is_some()
                && m.params.iter().all(|p| {
                    p.type_name == "CancellationToken"
                        || project.ty(&p.type_name, Some(interface)).is_some()
                })
                && project.members(&class.id).iter().any(|own| same(own, m))
        };
        (members.iter().all(written) && members.iter().any(|m| same(method, m)))
            .then(|| interface.id.clone())
    })
}

/// A method of an injected object that the rules can call: its Rust name,
/// whether it is async, what it gives and what it takes.
pub(super) struct Callee {
    pub(super) name: String,
    pub(super) is_async: bool,
    pub(super) ret: Ty,
    pub(super) params: Vec<Ty>,
    /// The trait whose method it is.
    pub(super) through: Option<String>,
}

pub(super) fn callee(
    project: &Project<'_>,
    class: &SymbolId,
    name: &str,
    arguments: usize,
) -> Option<Callee> {
    let class = project.symbol(class)?;
    stateless(project, class).ok()?;
    let named = |count: usize| {
        project.members(&class.id).iter().filter(move |m| {
            m.kind == SymbolKind::Method && m.name == name && m.params.len() == count
        })
    };
    // Else the one that takes a token the caller leaves out: C# compiles such
    // a call only where the token has a default.
    let left_out = |m: &&&Symbol| {
        m.params
            .last()
            .is_some_and(|p| p.type_name == "CancellationToken")
    };
    let mut found: Vec<&&Symbol> = named(arguments).collect();
    if found.is_empty() {
        found = named(arguments + 1).filter(left_out).collect();
    }
    let [&method] = found[..] else {
        return None;
    };
    if !has(method, "public")
        || ["static", "virtual", "override", "abstract"]
            .iter()
            .any(|m| has(method, m))
        || !method.type_params.is_empty()
    {
        return None;
    }
    let (is_async, ret) = project.returns(method, Some(class))?;
    let mut params = Vec::new();
    // A token at the end is not part of the generated method.
    let written = match method.params.as_slice() {
        [before @ .., last] if last.type_name == "CancellationToken" => before,
        all => all,
    };
    for param in written {
        // A value that is copied cannot be changed for the caller.
        let ty = project.ty(&param.type_name, Some(class))?;
        // A mapper only reads what it is given: the caller hands it a copy.
        if !ty.is_value()
            && !super::translate::mapper::is_mapper(project, class)
            && !super::token::is_hasher(project, class)
        {
            return None;
        }
        params.push(ty);
    }
    let through = in_trait(project, class, method).and_then(|id| project.layout.type_path(&id));
    let name = project
        .layout
        .placed(&method.id)
        .map_or_else(|| crate::rustgen::ident(&method.name), |p| p.name.clone());
    Some(Callee {
        name,
        is_async,
        ret,
        params,
        through,
    })
}

/// Every registration that is not wired, for the report: said once, with the
/// start-up file.
pub(super) fn name_unwired(file: &mut File<'_, '_>) {
    let mut lines = file.project.table().named.clone();
    for one in &file.project.table().registered {
        let resolved = file
            .project
            .registered(&one.service)
            .is_some_and(|s| file.project.wired().contains_key(&s.id));
        if !resolved {
            lines.push(format!(
                "{} as {}: not wired: the service or its class is not one class of the project that the rules write",
                one.implementation, one.service
            ));
        }
    }
    for line in lines {
        file.diagnostics.push(Diagnostic::coded("BE-X003", line));
    }
}
