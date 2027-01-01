//! What stands around a request (rule book 2.13): one ordered list, the one
//! source for opening a route. The part that concerns the whole project is read
//! over every source file and kept in the settings; the part of one route
//! (attributes, request types, validators) is added where the route is written.
//! What is not converted or not understood keeps the route closed. The list
//! only closes more: `guard.rs` judges `Program.cs` on its own.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Around, AroundState, Project as Sources, Symbol, SymbolKind};
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::Pipeline;
use super::errors;
use super::inputs::Inputs;
use super::items::File;
use super::public;
use super::setup::{self, Setup};
use super::startup::{self, Startup};
use super::token;
use super::types::{attribute_names, is_type, qualified};
use crate::csharp::data::{self, Dialect};
use crate::csharp::syntax;

/// The setting that holds [`Application`].
pub(in crate::csharp) const AROUND: &str = "around";

/// What holds for every route of the project.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Application {
    pub(in crate::csharp) steps: Vec<Around>,
    /// `file:line` of an action, and the types its body makes with `new`.
    pub(super) made: BTreeMap<String, Vec<String>>,
    /// The project has code that runs validators by itself.
    pub(super) auto_validation: bool,
    /// The project gives the name `NotMapped` a meaning of its own.
    #[serde(default)]
    pub(super) own_not_mapped: bool,
    /// Something changes what a validator says or does, project-wide.
    pub(super) unwritten_rules: bool,
    /// What stands between a sender and a handler.
    pub(super) pipeline: Pipeline,
    /// The set-up methods of the project.
    pub(super) setup: Setup,
    /// The statements of the program known by their shape.
    pub(super) startup: Startup,
    /// The error handler, when its class is read in full.
    pub(super) errors: Option<errors::Handler>,
    /// `Class.NAME` of each constant string that is a plain literal.
    pub(super) constants: BTreeMap<String, String>,
    /// What is checked of a body before an action.
    pub(super) inputs: Inputs,
    /// The walk of each action (row 2921): `file|class|method|line` and why it may
    /// not open, empty when it touches nothing that keeps it closed.
    pub(super) reach: BTreeMap<String, String>,
    /// The same for a route that writes, with saving reviewed (row 2983).
    #[serde(default)]
    pub(super) reach_writes: BTreeMap<String, String>,
    /// The actions whose token goes all the way (the hang-up rule), keyed as
    /// `reach`: these requests end with their caller.
    #[serde(default)]
    pub(super) ends: BTreeSet<String>,
    /// The token writer and the password hasher ([`token::found`]), only
    /// beside a converted login: the walk and the translator read this one.
    #[serde(default)]
    pub(super) token: Option<String>,
    /// [`known::regexes`], only with saving reviewed: the walk of a write.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) regexes: BTreeSet<(String, usize)>,
    /// [`known::markers`], only with saving reviewed: the bases of a body.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) markers: BTreeSet<String>,
    /// In a solution with several programs (2.13k): the files whose routes are
    /// not the converted program's alone, with why. Everything else here is of
    /// that one program.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::csharp) elsewhere: BTreeMap<String, String>,
    /// The steps of all programs together: what those files wait for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::csharp) every_step: Vec<Around>,
}

impl Application {
    /// Whether an acceptance of row 2921 is used in this project.
    pub(super) fn accepted_2921(&self) -> bool {
        self.setup.login || self.setup.database.is_some() || !self.pipeline.through.is_empty()
    }
}

/// With row 2921 on every action is walked: no address opens to the public on
/// the set-up alone. With it off no acceptance is in use and nothing changes.
fn walked_at_all(application: &Application) -> bool {
    setup::walk_all() || application.accepted_2921() || super::fast::opens()
}

/// EF Core options and package hooks that change what a query or a save does
/// without a line in the code of an address.
const DATABASE_HOOKS: &[&str] = &[
    "OnConfiguring",
    "UseLazyLoadingProxies",
    "AddInterceptors",
    "AutoInclude",
    "ReplaceService",
    "UseModel",
    "UseInternalServiceProvider",
    "UseApplicationServiceProvider",
    "AddDbContextPool",
    "AddDbContextFactory",
    "AddPooledDbContextFactory",
    "ConfigureDbContext",
];

fn database_hooks(source: &Source<'_>, steps: &mut Vec<Around>) {
    for node in source.nodes() {
        if node.kind() != "identifier" {
            continue;
        }
        let word = source.text(node);
        if DATABASE_HOOKS.contains(&word) && !steps.iter().any(|s| s.name == word) {
            steps.push(not_converted(
                "database option",
                word,
                "it changes what the database does and is not converted",
            ));
        }
    }
}

/// The sources with `[Authorize..]` blanked where it stands alone on a
/// controller or on one of its methods.
fn without_authorize(project: &Sources) -> Sources {
    let mut out = project.clone();
    for file in &mut out.files {
        if !file.text.contains("Authorize") {
            continue;
        }
        let Some(tree) = syntax::parse(&file.text) else {
            continue;
        };
        let text = |node: Node<'_>| file.text.get(node.byte_range()).unwrap_or_default();
        let controller = |class: Node<'_>| {
            let name = class.child_by_field_name("name").map_or("", text);
            let mut at = class.walk();
            class.kind() == "class_declaration"
                && (name.ends_with("Controller")
                    || class
                        .children(&mut at)
                        .any(|c| c.kind() == "base_list" && text(c).contains("Controller")))
        };
        let mut blank = Vec::new();
        for node in super::behaviours::walk(tree.root_node()) {
            let on = node.parent().and_then(|parent| match parent.kind() {
                "class_declaration" => Some(parent),
                "method_declaration" => parent.parent()?.parent(),
                _ => None,
            });
            let lone = node.kind() == "attribute_list"
                && node.named_child_count() == 1
                && node
                    .named_child(0)
                    .and_then(|a| a.child_by_field_name("name"))
                    .is_some_and(|n| text(n) == "Authorize");
            if lone && on.is_some_and(controller) {
                blank.push(node.byte_range());
            }
        }
        let mut bytes = std::mem::take(&mut file.text).into_bytes();
        for range in blank {
            for byte in &mut bytes[range] {
                if !matches!(*byte, b'\n' | b'\r') {
                    *byte = b' ';
                }
            }
        }
        file.text = String::from_utf8_lossy(&bytes).into_owned();
    }
    out
}

/// How a walk that met nothing worse than a read of the caller is kept.
const READS_CALLER: &str = "it reads who calls: ";
const WRITES: &str = "it writes: ";

/// The walk of each action a controller of this file declares with attributes.
fn walked(
    project: &Sources,
    source: &Source<'_>,
    written: &[(String, usize)],
    reading: public::Reading<'_>,
    out: &mut BTreeMap<String, String>,
    mut ends: Option<&mut BTreeSet<String>>,
) {
    let mut classes: BTreeMap<&str, usize> = BTreeMap::new();
    for node in source.nodes() {
        if node.kind() == "class_declaration" {
            *classes.entry(source.field(node, "name")).or_default() += 1;
        }
    }
    for node in source.nodes() {
        if node.kind() != "class_declaration" {
            continue;
        }
        let class = source.field(node, "name");
        // The walk is asked by name: two of one name cannot be told apart.
        if classes.get(class) != Some(&1) {
            continue;
        }
        let mut at = node.walk();
        let based = node
            .children(&mut at)
            .any(|c| c.kind() == "base_list" && source.text(c).contains("Controller"));
        let Some(body) = node.child_by_field_name("body") else {
            continue;
        };
        // Mapped handlers are walked too, behind the switch of 2.15a.
        let mapped = super::handlers::opens();
        // As are the handlers of endpoint classes (2.15b).
        let endpoint = super::fast::opens()
            && node
                .children(&mut node.walk())
                .any(|c| c.kind() == "base_list" && source.text(c).contains("Endpoint"));
        if !(based || class.ends_with("Controller") || mapped || endpoint) {
            continue;
        }
        let mut at = body.walk();
        for member in body.named_children(&mut at) {
            let mut parts = member.walk();
            let marked = member
                .children(&mut parts)
                .any(|c| c.kind() == "attribute_list");
            let handler = mapped && source.text(member).contains(" static ");
            let run = endpoint && source.field(member, "name") == "ExecuteAsync";
            if member.kind() != "method_declaration" || !(marked || handler || run) {
                continue;
            }
            let method = source.field(member, "name");
            // By symbol: two actions may share a name.
            let line = member.start_position().row + 1;
            // The name's line: the walk may read the file with `[Authorize]`
            // blanked, and then its methods start lower.
            let named = member
                .child_by_field_name("name")
                .map(|n| n.start_position().row + 1);
            let key = format!("{}|{class}|{method}|{line}", source.path);
            if let Some(ends) = ends.as_deref_mut()
                && source.text(member).contains("CancellationToken")
                && public::ends(project, source.path, class, method, named)
            {
                ends.insert(key.clone());
            }
            out.entry(key).or_insert_with(|| {
                match public::reach_at(project, source.path, class, method, named, written, reading)
                {
                    public::Reach::Clean => String::new(),
                    public::Reach::Saves(way) => format!("{WRITES}{way}"),
                    public::Reach::User(way) => format!("{READS_CALLER}{way}"),
                    public::Reach::Request(way) => {
                        format!("it uses more of the request than who calls: {way}")
                    }
                    public::Reach::Unknown(way) => format!("it is not followed: {way}"),
                }
            });
        }
    }
}

pub(super) fn step(kind: &str, name: &str, state: AroundState, why: &str) -> Around {
    Around {
        kind: kind.into(),
        name: name.into(),
        state,
        why: why.into(),
    }
}

fn not_converted(kind: &str, name: &str, why: &str) -> Around {
    step(kind, name, AroundState::NotConverted, why)
}

fn unknown(kind: &str, name: &str, why: &str) -> Around {
    step(kind, name, AroundState::Unknown, why)
}

/// The list as it was kept. None, or one that cannot be read, closes.
pub(in crate::csharp) fn read(kept: Option<&str>) -> Application {
    kept.and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_else(|| Application {
            steps: vec![unknown("project", "all of it", "it was not read")],
            ..Application::default()
        })
}

/// The route prefix of a convention, from the list as it was kept.
pub(in crate::csharp) fn prefix(kept: &str) -> Option<String> {
    read(Some(kept)).startup.prefix
}

/// Whether the app answers any origin, from the list as it was kept.
pub(in crate::csharp) fn cors_any(kept: &str) -> bool {
    read(Some(kept)).startup.cors_any
}

/// The token writer and the password hasher of what was kept.
pub(in crate::csharp) fn token_of(kept: &str) -> Option<String> {
    read(Some(kept)).token
}

/// The first step that keeps a route closed.
pub(super) fn blocking(steps: &[Around]) -> Option<&Around> {
    steps.iter().find(|s| s.state != AroundState::Converted)
}

fn short(written: &str) -> String {
    written.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Middleware of the framework that is written as nothing, when it is called
/// with no argument.
const NEUTRAL: &[(&str, &str)] = &[
    (
        "UseAuthorization",
        "a route with `[Authorize]` stays closed on its own",
    ),
    (
        "UseDeveloperExceptionPage",
        "an unhandled error answers 500 without a page",
    ),
    (
        "UseHttpsRedirection",
        "the new app does not redirect http to https",
    ),
    ("UseRouting", "the router does it"),
    ("UseSwagger", "the API description is not served"),
    ("UseSwaggerUI", "the API description page is not served"),
];

fn middleware(method: &str, written: &str, bare: bool) -> Around {
    const KIND: &str = "middleware";
    if bare && super::fast::statement(false, method, &[]) {
        return step(
            KIND,
            written,
            AroundState::Converted,
            "the endpoint classes are routes",
        );
    }
    if let Some((_, why)) = NEUTRAL.iter().find(|(n, _)| *n == method).filter(|_| bare) {
        return step(KIND, written, AroundState::Converted, why);
    }
    if NEUTRAL.iter().any(|(n, _)| *n == method) {
        return not_converted(KIND, written, "what it is configured with is not read");
    }
    match method {
        "UseAuthentication" => not_converted(KIND, written, "login is not converted"),
        "UseCors" => not_converted(KIND, written, "its CORS headers are not sent"),
        "UseExceptionHandler" | "UseMiddleware" => {
            not_converted(KIND, written, "this middleware is not converted")
        }
        _ => unknown(KIND, written, "it is not a known step"),
    }
}

struct Source<'a> {
    path: &'a str,
    text: &'a str,
    tree: tree_sitter::Tree,
}

impl<'a> Source<'a> {
    fn text(&self, node: Node<'_>) -> &'a str {
        syntax::source(node, self.text)
    }

    fn field(&self, node: Node<'_>, name: &str) -> &'a str {
        node.child_by_field_name(name).map_or("", |n| self.text(n))
    }

    /// Every node, in source order.
    fn nodes(&self) -> Vec<Node<'_>> {
        let mut out = Vec::new();
        let mut work = vec![self.tree.root_node()];
        while let Some(node) = work.pop() {
            out.push(node);
            let mut at = node.walk();
            let mut below: Vec<_> = node.children(&mut at).collect();
            below.reverse();
            work.extend(below);
        }
        out
    }
}

/// `receiver.name<..>(..)`: receiver, method name, and `name<..>` as written.
fn call<'a>(source: &Source<'a>, node: Node<'_>) -> Option<(&'a str, &'a str, &'a str)> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let function = node.child_by_field_name("function")?;
    if function.kind() != "member_access_expression" {
        return None;
    }
    let name = source.field(function, "name");
    let method = name.split('<').next().unwrap_or(name).trim();
    Some((source.field(function, "expression"), method, name))
}

/// The variable that holds the built app.
fn app_of(source: &Source<'_>) -> Option<String> {
    source.nodes().into_iter().find_map(|node| {
        if node.kind() != "variable_declarator" {
            return None;
        }
        let value = source.text(node).split_once('=')?.1.trim();
        value
            .ends_with(".Build()")
            .then(|| source.field(node, "name").to_owned())
    })
}

/// The middleware of `Program.cs`, in the order it is added.
fn pipeline(source: &Source<'_>, app: &str, steps: &mut Vec<Around>) {
    let mut calls: Vec<(usize, Around)> = Vec::new();
    for node in source.nodes() {
        let Some((receiver, method, name)) = call(source, node) else {
            continue;
        };
        // `app.UseA().UseB()` has the app at its root.
        let root = receiver.split('.').next().unwrap_or("").trim();
        if root != app || !method.starts_with("Use") {
            continue;
        }
        let bare = node
            .child_by_field_name("arguments")
            .is_some_and(|a| a.named_child_count() == 0);
        // In a chain the outer call is read first and runs last.
        let at = node
            .child_by_field_name("function")
            .and_then(|f| f.child_by_field_name("name"))
            .map_or(0, |n| n.start_byte());
        calls.push((at, middleware(method, &short(name), bare)));
    }
    calls.sort_by_key(|(at, _)| *at);
    steps.extend(calls.into_iter().map(|(_, s)| s));
}

/// Whether the class names a database context of the project.
fn works_on_the_database(sources: &[Source<'_>], class: &str) -> bool {
    let classes = |wanted: &dyn Fn(&str, &str) -> bool| -> Vec<String> {
        sources
            .iter()
            .flat_map(|source| {
                source
                    .nodes()
                    .into_iter()
                    .filter(|n| n.kind() == "class_declaration")
                    .filter(|n| wanted(source.field(*n, "name"), source.text(*n)))
                    .map(|n| source.text(n).to_owned())
            })
            .collect()
    };
    let contexts: Vec<String> = sources
        .iter()
        .flat_map(|source| {
            source.nodes().into_iter().filter_map(|n| {
                let mut at = n.walk();
                let bases = n
                    .children(&mut at)
                    .find(|c| c.kind() == "base_list")
                    .map_or("", |c| source.text(c));
                (n.kind() == "class_declaration" && bases.contains("DbContext"))
                    .then(|| source.field(n, "name").to_owned())
            })
        })
        .collect();
    classes(&|name, _| name == class).iter().any(|text| {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == "DbContext" || contexts.iter().any(|c| c == word))
    })
}

/// The first `app.Use..` call of the program stands in no branch, and only
/// one file builds the app.
fn first_is_unconditional(sources: &[Source<'_>]) -> bool {
    let mut apps = sources.iter().filter_map(|s| Some((s, app_of(s)?)));
    let (Some((source, app)), None) = (apps.next(), apps.next()) else {
        return false;
    };
    let first = source.nodes().into_iter().filter(|n| {
        call(source, *n).is_some_and(|(receiver, method, _)| {
            receiver.split('.').next().unwrap_or("").trim() == app && method.starts_with("Use")
        })
    });
    let first = first.min_by_key(|n| {
        n.child_by_field_name("function")
            .and_then(|f| f.child_by_field_name("name"))
            .map_or(0, |n| n.start_byte())
    });
    first.is_some_and(|call| {
        call.parent()
            .filter(|p| p.kind() == "expression_statement")
            .and_then(|p| p.parent())
            .is_some_and(|p| p.kind() == "global_statement")
    })
}

/// The types in `typeof(..)`, or in `<..>` of the call.
fn named_types(written: &str) -> Vec<String> {
    let mut out: Vec<String> = written
        .split("typeof(")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .map(short)
        .collect();
    if out.is_empty()
        && let Some((_, rest)) = written.split_once('<')
        && let Some((inner, _)) = rest.split_once('>')
    {
        out.push(short(inner));
    }
    out
}

/// Filters, conventions and pipeline behaviours named by calls, anywhere.
fn registered(source: &Source<'_>, steps: &mut Vec<Around>) {
    let mvc = ["MvcOptions", "AddControllers", "AddMvc", "FilterCollection"]
        .iter()
        .any(|n| source.text.contains(n));
    for node in source.nodes() {
        // The list taken to be changed elsewhere.
        if mvc
            && node.kind() == "member_access_expression"
            && source.field(node, "name") == "Filters"
            && node.parent().is_none_or(|p| {
                p.kind() != "member_access_expression"
                    || p.parent()
                        .is_none_or(|c| c.kind() != "invocation_expression")
            })
        {
            steps.push(unknown(
                "global filter",
                &short(source.text(node)),
                "the list is used in a way that is not read",
            ));
        }
        if node.kind() == "assignment_expression"
            && source.field(node, "left").ends_with("PipelineBehaviors")
        {
            let right = source.field(node, "right");
            let types = named_types(right);
            if types.is_empty() {
                steps.push(unknown(BEHAVIOUR, &short(right), "the list is not read"));
            }
            for name in types {
                steps.push(not_converted(
                    BEHAVIOUR,
                    &name,
                    "behaviours are not converted",
                ));
            }
        }
        let Some((receiver, method, name)) = call(source, node) else {
            continue;
        };
        let written = source.text(node);
        // The list itself, not a chain that holds it somewhere before.
        let filters = |part: &str| {
            receiver
                .rsplit('.')
                .next()
                .is_some_and(|p| p.trim() == part)
        };
        let label = || {
            let types = named_types(name);
            match types.first() {
                Some(found) => found.clone(),
                None => short(source.field(node, "arguments")),
            }
        };
        if mvc && filters("Filters") {
            steps.push(not_converted(
                "global filter",
                &label(),
                "filters are not converted",
            ));
        } else if mvc && filters("Conventions") {
            steps.push(not_converted(
                "convention",
                &label(),
                "it changes the routes and is not converted",
            ));
        } else if matches!(
            method,
            "AddBehavior" | "AddOpenBehavior" | "AddStreamBehavior" | "AddOpenStreamBehavior"
        ) || (matches!(method, "AddTransient" | "AddScoped" | "AddSingleton")
            && written.contains("IPipelineBehavior"))
        {
            let name = named_types(written)
                .into_iter()
                .rfind(|t| !t.starts_with("IPipelineBehavior"))
                .unwrap_or_else(|| short(written));
            steps.push(not_converted(
                BEHAVIOUR,
                &name,
                "behaviours are not converted",
            ));
        } else if method == "AddEndpointFilter" {
            steps.push(not_converted(
                "endpoint filter",
                &label(),
                "filters are not converted",
            ));
        }
    }
}

const BEHAVIOUR: &str = "pipeline behaviour";

/// Classes that act around a request by what they are.
fn hooks(source: &Source<'_>, steps: &mut Vec<Around>) {
    for node in source.nodes() {
        if !matches!(node.kind(), "class_declaration" | "record_declaration") {
            continue;
        }
        let class = source.field(node, "name");
        let mut at = node.walk();
        let bases = node
            .children(&mut at)
            .find(|c| c.kind() == "base_list")
            .map_or("", |c| source.text(c));
        let body = node.child_by_field_name("body");
        let saves = body.is_some_and(|body| {
            let mut at = body.walk();
            body.named_children(&mut at).any(|member| {
                member.kind() == "method_declaration"
                    && source.field(member, "name").starts_with("SaveChanges")
                    && source.text(member).contains("override")
            })
        });
        let has = |name: &str| bases.contains(name);
        if saves || has("SaveChangesInterceptor") {
            steps.push(not_converted(
                "save hook",
                class,
                "the data layer is not converted",
            ));
        }
        if has("INotificationHandler<") {
            steps.push(not_converted(
                "event handler",
                class,
                "events are not converted",
            ));
        }
        if has("IPipelineBehavior<") && !steps.iter().any(|s| s.name.starts_with(class)) {
            steps.push(unknown(
                BEHAVIOUR,
                class,
                "where it is registered is not read",
            ));
        }
    }
}

/// `file:line` of each method with a verb or route attribute, and what it makes.
fn made(source: &Source<'_>, out: &mut BTreeMap<String, Vec<String>>) {
    for node in source.nodes() {
        if node.kind() != "method_declaration" {
            continue;
        }
        let mut types = Vec::new();
        let mut work = vec![node];
        while let Some(at) = work.pop() {
            if at.kind() == "object_creation_expression" {
                types.push(short(source.field(at, "type")));
            }
            let mut cursor = at.walk();
            work.extend(at.children(&mut cursor));
        }
        if !types.is_empty() {
            let line = node.start_position().row + 1;
            out.insert(format!("{}:{line}", source.path), types);
        }
    }
}

fn constants(source: &Source<'_>, out: &mut BTreeMap<String, String>) {
    for node in source.nodes() {
        if node.kind() != "field_declaration" || !source.text(node).contains("const string ") {
            continue;
        }
        let class = node
            .parent()
            .and_then(|list| list.parent())
            .map_or("", |c| source.field(c, "name"));
        let mut work = vec![node];
        while let Some(at) = work.pop() {
            if at.kind() == "variable_declarator" {
                let value = source.text(at).split_once('=').map(|(_, v)| v.trim());
                if let Some(value) = value
                    .and_then(|v| v.strip_prefix('"'))
                    .and_then(|v| v.strip_suffix('"'))
                    .filter(|v| !v.contains(['"', '\\']))
                {
                    let name = format!("{class}.{}", source.field(at, "name"));
                    // Two classes of one name: neither is taken.
                    if out.insert(name.clone(), value.to_owned()).is_some() {
                        out.insert(name, "{twice}".into());
                    }
                }
            }
            let mut cursor = at.walk();
            work.extend(at.children(&mut cursor));
        }
    }
}

/// The part that holds for every route, over the files the web app is made of.
pub(in crate::csharp) fn application(
    project: &Sources,
    files: &BTreeSet<String>,
    between: Pipeline,
    facts: &BTreeMap<String, BTreeMap<String, String>>,
) -> Application {
    let mut out = Application {
        pipeline: between,
        ..Application::default()
    };
    let mut pipe = Vec::new();
    let mut rest = Vec::new();
    let mut hooked = Vec::new();
    for file in &project.files {
        if !files.contains(&file.path) || !file.path.to_ascii_lowercase().ends_with(".cs") {
            continue;
        }
        let text = file.text.trim_start_matches('\u{feff}');
        let Some(tree) = syntax::parse(text) else {
            rest.push(unknown("project", &file.path, "it cannot be parsed"));
            continue;
        };
        let source = Source {
            path: &file.path,
            text,
            tree,
        };
        if let Some(app) = app_of(&source) {
            pipeline(&source, &app, &mut pipe);
        }
        registered(&source, &mut rest);
        hooked.push(source);
    }
    let said = |path: &str, name: &str| facts.get(path).and_then(|f| f.get(name)).cloned();
    out.inputs
        .frameworks(hooked.iter().map(|s| said(s.path, "TargetFramework")));
    for source in &hooked {
        let nullable = said(source.path, "Nullable").is_some_and(|v| v == "enable");
        out.inputs
            .read(source.path, source.text, nullable, &source.nodes());
        hooks(source, &mut rest);
        made(source, &mut out.made);
        constants(source, &mut out.constants);
        out.unwritten_rules |= [
            "ValidatorOptions",
            "LanguageManager",
            "UseRequestLocalization",
            "CurrentUICulture",
            "DefaultThreadCurrent",
        ]
        .iter()
        .any(|n| source.text.contains(n));
        out.own_not_mapped |= source.nodes().into_iter().any(|node| {
            let word = source.text(node);
            node.kind() == "identifier"
                && (word == "NotMappedAttribute" || word == "NotMapped")
                && node.parent().is_some_and(|p| {
                    p.kind() == "using_directive" || p.kind().ends_with("_declaration")
                })
        });
        out.auto_validation |= source.text.contains("FluentValidationAutoValidation")
            || source.text.contains("AddFluentValidation(");
    }
    // Only the first step of the pipeline sees every error of what follows.
    let handled = pipe
        .first()
        .and_then(|s| s.name.strip_prefix("UseMiddleware<")?.strip_suffix('>'))
        .filter(|_| first_is_unconditional(&hooked))
        .and_then(|name| errors::handler(project, name));
    if let Some(step) = pipe.first_mut().filter(|_| handled.is_some()) {
        step.state = AroundState::Converted;
        step.why = "an exception is answered with its status and body".into();
    }
    out.errors = handled;
    out.setup = setup::read(project);
    // ASP.NET needs both steps, in this order; else login is only read.
    let steps: Vec<&str> = pipe
        .iter()
        .map(|s| s.name.split(['<', '(']).next().unwrap_or(""))
        .collect();
    if out.setup.jwt.is_some() && super::auth::order(&steps).is_err() {
        out.setup.jwt = None;
        out.setup.login = true;
    }
    out.startup = startup::read(project);
    for step in &mut pipe {
        let name = step.name.split(['<', '(']).next().unwrap_or("");
        if let Some(why) = out.startup.neutral.get(name) {
            step.state = AroundState::Converted;
            step.why = why.clone();
        }
    }
    for (kind, name, why) in &out.startup.left {
        // Middleware is already in the list by its place.
        if kind != "middleware" {
            rest.push(not_converted(kind, name, why));
        }
    }
    for step in &mut pipe {
        let name = step.name.split(['<', '(']).next().unwrap_or("");
        if name == "UseAuthentication" && step.name == name && out.setup.login {
            step.state = AroundState::Converted;
            step.why = "login acts only on a request with `Authorization`, which gets 501".into();
        }
        if name == "UseAuthentication" && step.name == name && out.setup.jwt.is_some() {
            step.state = AroundState::Converted;
            step.why = "the token is checked as JwtBearer checks it".into();
        }
        if let Some(why) = out.setup.unserved.get(name) {
            step.state = AroundState::Converted;
            step.why = why.clone();
        }
        if out.setup.pipeline.contains(name) {
            step.state = AroundState::Converted;
            step.why = "it adds only steps that need nothing here".into();
        }
    }
    for (name, why) in &out.setup.left {
        rest.push(not_converted("set-up method", name, why));
    }
    out.steps = pipe;
    out.steps.extend(rest);
    // No check of names reads a name that is written another way.
    for file in &project.files {
        if files.contains(&file.path)
            && file.path.to_ascii_lowercase().ends_with(".cs")
            && syntax::disguised(&file.text)
        {
            let why = "a name is written with escapes or unseen characters";
            out.steps.push(unknown("source", &file.path, why));
        }
    }
    // Only when the program holds every convention of the project, and the
    // one filter that is read and no other.
    for kind in ["convention", "global filter"] {
        let listed = |k: &str| k == kind;
        let all = out.steps.iter().filter(|s| listed(&s.kind)).count()
            == out
                .startup
                .registered
                .iter()
                .filter(|(k, ..)| listed(k))
                .count();
        for step in out.steps.iter_mut().filter(|s| listed(&s.kind)) {
            let read = out
                .startup
                .registered
                .iter()
                .find(|(k, name, _)| *k == step.kind && *name == step.name);
            if let Some((_, _, why)) = read.filter(|_| all) {
                step.state = AroundState::Converted;
                step.why = why.clone();
            }
        }
        if !all && kind == "convention" {
            out.startup.prefix = None;
        }
        if !all && kind == "global filter" {
            out.startup.model_state = false;
        }
    }
    for step in out.steps.iter_mut().filter(|s| s.kind == BEHAVIOUR) {
        let name = step.name.split('<').next().unwrap_or("");
        let name = name.rsplit('.').next().unwrap_or(name);
        if out.pipeline.through.contains_key(name) {
            step.state = AroundState::Converted;
            step.why = "it only passes on the requests with its marker; others get 501".into();
        } else if out.pipeline.matched.contains(name) {
            step.state = AroundState::Converted;
            step.why = "the validators of the request run before its handler".into();
        } else if works_on_the_database(&hooked, name) {
            step.why = "it works on the database: the data layer is not converted".into();
        }
    }
    let converted = out.setup.jwt.is_some();
    out.token = converted.then(|| token::found(project, files)).flatten();
    let database = data::database(project).and_then(|key| {
        [Dialect::Sqlite, Dialect::Postgres, Dialect::SqlServer]
            .into_iter()
            .find(|d| d.key() == key)
    });
    let at_start = out.token.as_deref().zip(out.setup.jwt.as_deref());
    if super::accounts::opens_on(database)
        && let Some(options) = at_start.and_then(|(found, jwt)| token::at_start(found, jwt))
    {
        out.setup.jwt = Some(options);
    }
    if super::saving::opens() {
        out.regexes = super::known::regexes(project);
        out.markers = super::known::markers(project);
    }
    if walked_at_all(&out) {
        let written = out
            .token
            .as_deref()
            .map(|found| token::written_at(found, database))
            .unwrap_or_default();
        // With login converted `[Authorize]` of a controller is checked in
        // front of the handler: the walk does not have to close on it.
        let enforced = out.setup.jwt.as_ref().map(|_| without_authorize(project));
        let walk_in = enforced.as_ref().unwrap_or(project);
        // The walk reads no base of the package; it is blanked as it is for
        // the translation (rule 2.15b).
        let plain = super::fast::opens().then(|| super::fast::without_base(walk_in));
        let walk_in = plain.as_ref().unwrap_or(walk_in);
        // The classes with a save hook: the walk of a write does not read the
        // override, [`saved`] says whether it is converted.
        let hooked_classes: Vec<String> = out
            .steps
            .iter()
            .filter(|s| s.kind == "save hook")
            .map(|s| s.name.clone())
            .collect();
        // The one transaction behaviour read whole (row 2983).
        let converted: Vec<String> = match super::saving::opens() && out.pipeline.writes.len() == 1
        {
            true => out.pipeline.writes.keys().cloned().collect(),
            false => Vec::new(),
        };
        for file in &project.files {
            if !files.contains(&file.path) || !file.path.to_ascii_lowercase().ends_with(".cs") {
                continue;
            }
            let text = file.text.trim_start_matches('\u{feff}');
            if let Some(tree) = syntax::parse(text) {
                let source = Source {
                    path: &file.path,
                    text,
                    tree,
                };
                database_hooks(&source, &mut out.steps);
                walked(
                    walk_in,
                    &source,
                    &written,
                    (&converted, None, &out.regexes),
                    &mut out.reach,
                    Some(&mut out.ends),
                );
                if super::saving::opens() {
                    walked(
                        walk_in,
                        &source,
                        &written,
                        (&converted, Some(&hooked_classes), &out.regexes),
                        &mut out.reach_writes,
                        None,
                    );
                }
            }
        }
    }
    out
}

/// Attributes on a request type that only say how it is read and written.
const PLAIN: &[&str] = &[
    "JsonPropertyName",
    "JsonIgnore",
    "JsonConverter",
    "JsonPropertyOrder",
    "JsonInclude",
    "JsonRequired",
    "Serializable",
    "DebuggerDisplay",
    "Obsolete",
    "FromBody",
    "FromQuery",
    "FromRoute",
    "FromHeader",
    "FromForm",
];

/// The types of the project that `written` names, through `T[]` and `List<T>`.
fn named<'a>(file: &File<'a, '_>, written: &str, scope: &Symbol) -> Vec<&'a Symbol> {
    written
        .split(['<', '>', ',', '[', ']', '?', ' '])
        .filter(|part| !part.is_empty())
        .filter_map(|part| file.project.find(part, Some(scope)))
        .filter(|s| is_type(s.kind))
        .collect()
}

/// The list of one route: what holds for all, then what this action and the
/// requests it reads or sends bring.
pub(super) fn of_route(
    file: &File<'_, '_>,
    application: &Application,
    class: &Symbol,
    method: &Symbol,
    path_of_method: &str,
    open_attributes: &[&str],
    (only_get, writes): (bool, bool),
) -> Vec<Around> {
    let sends = class
        .params
        .iter()
        .chain(&method.params)
        .any(|p| matches!(p.type_name.as_str(), "IMediator" | "ISender"))
        || file.project.members(&class.id).iter().any(|m| {
            m.type_name
                .as_deref()
                .is_some_and(|t| matches!(t, "IMediator" | "ISender"))
        });
    // Which program runs it (2.13k): the file of the action and of its class.
    let classed = file.project.path(&class.id).unwrap_or_default();
    let other = [path_of_method, classed]
        .iter()
        .find_map(|p| application.elsewhere.get(*p));
    let steps = match other {
        Some(_) => &application.every_step,
        None => &application.steps,
    };
    let mut out: Vec<Around> = steps
        .iter()
        // A behaviour stands only between a sender and a handler.
        .filter(|s| s.kind != BEHAVIOUR || sends)
        .cloned()
        .collect();
    if let Some(why) = other {
        out.push(unknown("program", "of this route", why));
    }
    let attributes = class.attributes.iter().chain(&method.attributes);
    let attributes: Vec<String> = attributes.cloned().collect();
    for name in attribute_names(&attributes) {
        if !open_attributes.contains(&name.as_str()) {
            out.push(not_converted(
                "attribute",
                &name,
                "it may restrict or change the request",
            ));
        }
    }
    let mut work: Vec<&Symbol> = method
        .params
        .iter()
        .flat_map(|p| named(file, &p.type_name, class))
        .collect();
    let key = format!("{path_of_method}:{}", method.span.start_line);
    for written in application.made.get(&key).into_iter().flatten() {
        work.extend(named(file, written, class));
    }
    let mut seen = BTreeSet::new();
    let mut validated = Vec::new();
    while let Some(kind) = work.pop() {
        if !seen.insert(qualified(&kind.id).to_owned()) || seen.len() > 64 {
            continue;
        }
        validated.push(kind);
        let mut attributes: Vec<String> = kind.attributes.clone();
        attributes.extend(kind.params.iter().flat_map(|p| p.attributes.clone()));
        for p in &kind.params {
            work.extend(named(file, &p.type_name, kind));
        }
        for base in &kind.bases {
            work.extend(named(file, base, kind));
        }
        for member in file.project.members(&kind.id) {
            if matches!(member.kind, SymbolKind::Property | SymbolKind::Field) {
                attributes.extend(member.attributes.clone());
                if let Some(written) = &member.type_name {
                    work.extend(named(file, written, member));
                }
            }
        }
        for name in attribute_names(&attributes) {
            // EF's own: neither the binder nor the JSON reader looks at it.
            let ef = name == "NotMapped" && !application.own_not_mapped;
            if !(ef || PLAIN.contains(&name.as_str())) {
                out.push(unknown(
                    "request type attribute",
                    &format!("{name} on {}", kind.name),
                    "it may check or change the request",
                ));
            }
        }
    }
    if sends {
        if let Some(why) = &application.pipeline.blocked {
            if !out
                .iter()
                .any(|s| s.kind == BEHAVIOUR && s.state != AroundState::Converted)
            {
                out.push(unknown(BEHAVIOUR, "what a send passes", why));
            }
        } else {
            let pipeline = &application.pipeline;
            let mut asked = 0;
            for kind in &validated {
                if pipeline.validation.is_empty() && pipeline.through.is_empty() {
                    break;
                }
                if super::dispatch::of(&file.project, &kind.id).is_none() {
                    continue;
                }
                asked += 1;
                if let Err(why) = super::behaviours::passes(file, kind) {
                    out.push(not_converted(BEHAVIOUR, &kind.name, &why));
                } else if let Err(why) = super::behaviours::checks(file, kind) {
                    out.push(not_converted("validator", &kind.name, &why));
                }
            }
            if asked == 0 && !pipeline.through.is_empty() {
                out.push(unknown(
                    BEHAVIOUR,
                    "what a send passes",
                    "its request is not found",
                ));
            }
        }
    }
    if walked_at_all(application) {
        let at = file.project.path(&class.id).unwrap_or_default();
        let line = method.span.start_line;
        let key = format!("{at}|{}|{}|{line}", class.name, method.name);
        // A route that writes is read for what a write is for (row 2983).
        let dialect = file.project.facts().map(|f| f.dialect());
        let saving = writes && super::saving::opens_on(dialect);
        let reach = match saving {
            true => &application.reach_writes,
            false => &application.reach,
        };
        match reach.get(&key).map(String::as_str) {
            // Nothing this address runs writes, so no save hook runs for it.
            Some("") => unsaved(&mut out),
            // Login converted (mode B): the caller is the verified one, so
            // reading it does not close. `READS_CALLER` is the whole walk
            // saying that nothing on the way writes, so for a GET no save
            // hook runs either (row 2914, part 4).
            Some(why)
                if only_get && application.setup.jwt.is_some() && why.starts_with(READS_CALLER) =>
            {
                unsaved(&mut out);
            }
            // A route that writes, saving reviewed (row 2983): that it writes
            // and who calls is what it is for. The walk still closes on what
            // it does not follow and on more of the request than the caller.
            Some(why)
                if saving
                    && (why.starts_with(WRITES)
                        || application.setup.jwt.is_some() && why.starts_with(READS_CALLER)) =>
            {
                saved(file, &mut out);
            }
            why => {
                let mut why = why.unwrap_or("it was not walked").to_owned();
                if writes && let Some(closed) = super::saving::closed_for(dialect) {
                    why = format!("{why}; {closed}");
                }
                let hashes = application
                    .token
                    .as_deref()
                    .is_some_and(token::hashes_passwords);
                if writes
                    && hashes
                    && let Some(closed) = super::accounts::closed_for(dialect)
                {
                    why = format!("{why}; {closed}");
                }
                out.push(unknown(
                    "walk of the code",
                    &format!("{}.{}", class.name, method.name),
                    &why,
                ));
            }
        }
    }
    if application.auto_validation {
        for kind in &validated {
            for validator in validators(file, kind) {
                out.push(not_converted(
                    "validator",
                    &validator.name,
                    "its rules are not run around the request",
                ));
            }
        }
    }
    out
}

/// Whether the walk of this route that writes, saving reviewed, met a read of
/// who calls (row 2983). The converted code then has to read it too.
pub(super) fn reads_caller(
    file: &File<'_, '_>,
    application: &Application,
    class: &Symbol,
    method: &Symbol,
) -> bool {
    let at = file.project.path(&class.id).unwrap_or_default();
    let line = method.span.start_line;
    let key = format!("{at}|{}|{}|{line}", class.name, method.name);
    super::saving::opens_on(file.project.facts().map(|f| f.dialect()))
        && application
            .reach_writes
            .get(&key)
            .is_some_and(|why| why.starts_with(READS_CALLER) || why.ends_with(public::AND_READS))
}

/// The save hooks that are converted: the one override of a context whose
/// saves all go through the change tracker, which runs it. Any other stays.
fn saved(file: &File<'_, '_>, steps: &mut [Around]) {
    let names: Vec<String> = steps
        .iter()
        .filter(|s| s.kind == "save hook")
        .map(|s| s.name.clone())
        .collect();
    let Some(facts) = file.project.facts() else {
        return;
    };
    for step in steps.iter_mut().filter(|s| s.kind == "save hook") {
        let mut of = facts.writes.iter().filter(|w| w.context == step.name);
        let converted = of.clone().next().is_some()
            && of.all(|w| w.conflict.is_some() && w.unknown.is_none())
            && names.iter().filter(|n| **n == step.name).count() == 1;
        if converted {
            step.state = AroundState::Converted;
            step.why = "every save goes through the change tracker, which runs it".into();
        }
    }
}

/// A save hook runs only where something saves.
fn unsaved(steps: &mut [Around]) {
    for step in steps.iter_mut().filter(|s| s.kind == "save hook") {
        step.state = AroundState::Converted;
        step.why = "nothing this address runs writes".into();
    }
}

/// The validator classes of one type.
fn validators<'a>(file: &File<'a, '_>, target: &Symbol) -> Vec<&'a Symbol> {
    file.project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| {
            s.bases.iter().any(|b| {
                b.strip_prefix("AbstractValidator<")
                    .and_then(|r| r.strip_suffix('>'))
                    .and_then(|t| file.project.find(t, Some(s)))
                    .is_some_and(|t| t.id == target.id)
            })
        })
        .collect()
}
