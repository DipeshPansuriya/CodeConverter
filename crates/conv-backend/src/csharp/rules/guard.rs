//! Whether anything can guard or change the access to routes (rule book 2.13).
//!
//! The question is turned round: it is not what `Program.cs` must not contain,
//! but what it may. A statement, a registration or an assembly attribute that
//! is not one of the shapes below closes every route.

use conv_core::model::{FileIndex, Symbol, SymbolKind};
use tree_sitter::Node;

use super::body::{children, text};
use super::items::File;
use super::path;
use super::types::{has, is_type, qualified};

/// `app.X()` with no argument.
const PIPELINE: &[&str] = &[
    "MapControllers",
    "MapOpenApi",
    "Run",
    "RunAsync",
    "UseAuthorization",
    "UseDeveloperExceptionPage",
    "UseHttpsRedirection",
    "UseRouting",
    "UseSwagger",
    "UseSwaggerUI",
];
/// `builder.Services.X()` with no argument.
const SERVICES: &[&str] = &[
    "AddControllers",
    "AddEndpointsApiExplorer",
    "AddHttpContextAccessor",
    "AddLogging",
    "AddOpenApi",
    "AddSwaggerGen",
];
/// `builder.Logging.X()` with no argument.
const LOGGING: &[&str] = &["AddConsole", "AddDebug", "ClearProviders"];
const LIFETIMES: &[&str] = &["AddSingleton", "AddScoped", "AddTransient"];
const MAPPINGS: &[&str] = &["MapGet", "MapPost", "MapPut", "MapDelete", "MapPatch"];
/// What `Program.cs` has declared so far.
#[derive(Default)]
struct Program {
    builder: Option<String>,
    app: Option<String>,
    groups: Vec<String>,
    mapped: bool,
}

/// Why no route may be as open as its own attributes say, if anything does:
/// the one place that decides. `trusted` are the attribute names that do not
/// restrict who may call. What the whole project says is in the settings
/// (`csharp/gate.rs`).
pub(super) fn closed_by(file: &File<'_, '_>, trusted: &[&str]) -> Option<String> {
    let settings = &file.index.settings;
    if settings.get("routes").map(String::as_str) != Some("open") {
        let why = settings.get("routes_closed");
        return Some(why.map_or("the project was not read".into(), String::clone));
    }
    if let Some(name) = declared_instead(file, trusted) {
        return Some(format!(
            "`{name}` of the project takes the place of a name of the framework"
        ));
    }
    (!program_is_open(file)).then(|| {
        format!(
            "{}: not every statement is one of the known harmless shapes",
            file.source.path
        )
    })
}

fn program_is_open(file: &File<'_, '_>) -> bool {
    let Some(root) = file.nodes.root() else {
        return false;
    };
    // Only the first branch of an `#if` is read.
    let branches = file.source.text.lines().any(|line| {
        line.trim_start()
            .strip_prefix('#')
            .is_some_and(|l| l.trim_start().starts_with("el"))
    });
    // The judges below follow the tree: nothing real is this deep.
    if root.has_error() || branches || deeper_than(root, 200) {
        return false;
    }
    let mut program = Program::default();
    children(root)
        .into_iter()
        .all(|node| top(file, &mut program, node))
        && program.mapped
}

fn deeper_than(root: Node<'_>, limit: usize) -> bool {
    let mut work = vec![(root, 0)];
    while let Some((node, depth)) = work.pop() {
        if depth > limit {
            return true;
        }
        work.extend(children(node).into_iter().map(|c| (c, depth + 1)));
    }
    false
}

/// A declaration that changes what the shapes or a trusted name mean.
fn declared_instead<'a>(file: &'a File<'_, '_>, trusted: &[&str]) -> Option<&'a str> {
    let mut symbols = file.project.files.iter().flat_map(|f| &f.symbols);
    symbols
        .find(|s| runs_at_start(file, s) || shadows(s, trusted))
        .map(|s| s.name.as_str())
}

/// A static constructor or field of a part of `Program`: it runs before the
/// first statement.
fn runs_at_start(file: &File<'_, '_>, symbol: &Symbol) -> bool {
    matches!(symbol.kind, SymbolKind::Constructor | SymbolKind::Field)
        && has(symbol, "static")
        && symbol
            .parent
            .as_ref()
            .and_then(|p| file.project.symbol(p))
            .is_some_and(|class| class.name == "Program")
}

/// A declaration of the project that a name of the shapes could mean.
fn shadows(symbol: &Symbol, trusted: &[&str]) -> bool {
    let name = symbol.name.trim_start_matches('@');
    if is_type(symbol.kind) {
        let short = name.strip_suffix("Attribute").unwrap_or(name);
        return matches!(
            name,
            "WebApplication" | "WebApplicationBuilder" | "ControllerBase" | "Controller"
        ) || trusted.contains(&short);
    }
    let called = [PIPELINE, SERVICES, LOGGING, LIFETIMES, MAPPINGS]
        .iter()
        .any(|list| list.contains(&name))
        || matches!(
            name,
            "Build" | "MapGroup" | "IsDevelopment" | "WithName" | "WithTags"
        );
    // Any static method with a parameter may be one: `static` can stand on
    // another part of its class.
    let extension =
        has(symbol, "extension") || (has(symbol, "static") && !symbol.params.is_empty());
    symbol.kind == SymbolKind::Method && called && extension
}

/// A node of the compilation unit or of a namespace.
fn top(file: &File<'_, '_>, program: &mut Program, node: Node<'_>) -> bool {
    match node.kind() {
        "global_statement" => children(node)
            .into_iter()
            .all(|s| statement(file, program, s, false)),
        "namespace_declaration" => node
            .child_by_field_name("body")
            .is_some_and(|body| children(body).into_iter().all(|n| top(file, program, n))),
        "class_declaration" => {
            let name = node.child_by_field_name("name").map(|n| text(file, n));
            name != Some("Program") || entry_class(file, program, node)
        }
        "file_scoped_namespace_declaration" => {
            let name = node.child_by_field_name("name");
            children(node)
                .into_iter()
                .filter(|c| Some(*c) != name)
                .all(|n| top(file, program, n))
        }
        // Aliases and assembly attributes are judged for every file.
        "using_directive"
        | "record_declaration"
        | "struct_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "global_attribute" => true,
        "preproc_if" => unguarded(node).into_iter().all(|n| top(file, program, n)),
        kind => kind.starts_with("preproc_"),
    }
}

/// What an `#if` holds, without its condition.
fn unguarded(node: Node<'_>) -> Vec<Node<'_>> {
    let condition = node.child_by_field_name("condition");
    children(node)
        .into_iter()
        .filter(|c| Some(*c) != condition)
        .collect()
}

/// `class Program { static void Main(..) { .. } }` and nothing else that runs.
fn entry_class(file: &File<'_, '_>, program: &mut Program, node: Node<'_>) -> bool {
    let members = node
        .child_by_field_name("body")
        .map(children)
        .unwrap_or_default();
    members.into_iter().all(|member| {
        let main = member.kind() == "method_declaration"
            && member
                .child_by_field_name("name")
                .is_some_and(|n| text(file, n) == "Main");
        main && member.child_by_field_name("body").is_some_and(|body| {
            body.kind() == "block"
                && children(body)
                    .into_iter()
                    .all(|s| statement(file, program, s, false))
        })
    })
}

fn statement(file: &File<'_, '_>, program: &mut Program, node: Node<'_>, nested: bool) -> bool {
    // A statement known by its whole shape, over all it names.
    if !nested && program.app.is_some() | program.builder.is_some() {
        let kept = file.index.settings.get(path::AROUND).map(String::as_str);
        let read = path::read(kept);
        let written = text(file, node);
        if read.startup.accepted.contains(written) || read.setup.program.contains(written) {
            return true;
        }
    }
    match node.kind() {
        // Declared only; a call of it is not one of the shapes.
        "local_function_statement" => true,
        "local_declaration_statement" => !nested && declaration(file, program, node),
        "expression_statement" => node.named_child(0).is_some_and(|e| {
            let e = match e.kind() {
                "await_expression" => e.named_child(0),
                _ => Some(e),
            };
            e.is_some_and(|e| call(file, program, e, nested))
        }),
        "if_statement" => {
            let condition = node
                .child_by_field_name("condition")
                .map(|c| text(file, c).replace(' ', ""));
            let development = [&program.app, &program.builder]
                .into_iter()
                .flatten()
                .any(|v| condition.as_deref() == Some(&format!("{v}.Environment.IsDevelopment()")));
            development
                && ["consequence", "alternative"].iter().all(|branch| {
                    node.child_by_field_name(branch)
                        .is_none_or(|b| statement(file, program, b, true))
                })
        }
        "block" => children(node)
            .into_iter()
            .all(|s| statement(file, program, s, true)),
        "preproc_if" => unguarded(node)
            .into_iter()
            .all(|s| statement(file, program, s, nested)),
        kind => kind.starts_with("preproc_"),
    }
}

/// `var builder = WebApplication.CreateBuilder(args);`,
/// `var app = builder.Build();` or `var group = app.MapGroup("/x");`.
fn declaration(file: &File<'_, '_>, program: &mut Program, node: Node<'_>) -> bool {
    // Not `using var` or `await using var`.
    let marked = (0..node.child_count())
        .filter_map(|i| node.child(i))
        .any(|c| matches!(c.kind(), "using" | "await"));
    if marked {
        return false;
    }
    let parts = children(node);
    let [variables] = parts.as_slice() else {
        return false;
    };
    let declarators: Vec<Node<'_>> = children(*variables)
        .into_iter()
        .filter(|c| c.kind() == "variable_declarator")
        .collect();
    let [declarator] = declarators.as_slice() else {
        return false;
    };
    let (Some(name), Some(value)) = (
        declarator.child_by_field_name("name"),
        children(*declarator).into_iter().nth(1),
    ) else {
        return false;
    };
    let name = text(file, name).to_owned();
    let Some(call) = invocation(file, value) else {
        return false;
    };
    let target = Some(call.target);
    match (call.method, call.arguments.as_slice()) {
        ("CreateBuilder" | "CreateSlimBuilder", arguments)
            if call.target == "WebApplication"
                && program.builder.is_none()
                && (arguments.is_empty()
                    || matches!(arguments, [Some(a)] if text(file, *a) == "args")) =>
        {
            program.builder = Some(name);
            true
        }
        ("Build", []) if target == program.builder.as_deref() && program.app.is_none() => {
            program.app = Some(name);
            true
        }
        // A group of a group, too, behind the switch of 2.15a.
        ("MapGroup", [Some(prefix)])
            if (target == program.app.as_deref()
                || super::handlers::opens()
                    && program.groups.iter().any(|g| Some(g.as_str()) == target))
                && is_literal(*prefix) =>
        {
            program.groups.push(name);
            true
        }
        _ => false,
    }
}

/// One string literal and nothing else: nothing in it runs.
fn is_literal(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "string_literal" | "verbatim_string_literal" | "raw_string_literal"
    )
}

/// A lambda or a method group: it is handed over, not run at start-up.
fn is_handler(file: &File<'_, '_>, program: &Program, node: Node<'_>) -> bool {
    match node.kind() {
        "lambda_expression" | "anonymous_method_expression" => true,
        "identifier" | "generic_name" | "predefined_type" => {
            let name = Some(text(file, node));
            name != program.app.as_deref()
                && name != program.builder.as_deref()
                && !program.groups.iter().any(|g| name == Some(g.as_str()))
        }
        // A member of the app may be an extension property, which runs.
        "member_access_expression" => node
            .child_by_field_name("expression")
            .is_some_and(|e| is_handler(file, program, e) && !e.kind().contains("lambda")),
        _ => false,
    }
}

/// `target.method<types>(arguments)`: names as written, arguments as nodes,
/// `None` for one with a name, `ref` or `out`.
struct Call<'a, 't> {
    target: &'a str,
    method: &'a str,
    types: Vec<&'a str>,
    arguments: Vec<Option<Node<'t>>>,
}

fn invocation<'a, 't>(file: &'a File<'_, '_>, node: Node<'t>) -> Option<Call<'a, 't>> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let function = node
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_access_expression")?;
    let target = text(file, function.child_by_field_name("expression")?);
    let name = function.child_by_field_name("name")?;
    let (method, types) = if name.kind() == "generic_name" {
        let parts = children(name);
        let list = parts.iter().find(|c| c.kind() == "type_argument_list")?;
        let types = children(*list).into_iter().map(|t| text(file, t));
        (text(file, *parts.first()?), types.collect())
    } else {
        (text(file, name), Vec::new())
    };
    let arguments = node
        .child_by_field_name("arguments")
        .map(children)
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            let plain = a.child_count() == 1 && a.named_child_count() == 1;
            a.named_child(0).filter(|_| plain)
        })
        .collect();
    Some(Call {
        target,
        method,
        types,
        arguments,
    })
}

fn call(file: &File<'_, '_>, program: &mut Program, node: Node<'_>, nested: bool) -> bool {
    let Some(found) = invocation(file, node) else {
        return false;
    };
    let Call {
        target,
        method,
        types,
        arguments,
    } = found;
    let target: String = target.split_whitespace().collect();
    // `app.MapGet(..).WithName("x")`.
    if matches!(method, "WithName" | "WithTags") {
        let inner = node
            .child_by_field_name("function")
            .and_then(|f| f.child_by_field_name("expression"));
        return types.is_empty()
            && arguments.iter().all(|a| a.is_some_and(is_literal))
            && inner.is_some_and(|inner| {
                invocation(file, inner).is_some_and(|c| {
                    MAPPINGS.contains(&c.method) || matches!(c.method, "WithName" | "WithTags")
                }) && call(file, program, inner, nested)
            });
    }
    let app = Some(target.as_str()) == program.app.as_deref();
    // The error handler that was read in full. The list of the route says
    // whether it stands where it can be written.
    if app && method == "UseMiddleware" && !nested && arguments.is_empty() {
        let kept = file.index.settings.get(path::AROUND).map(String::as_str);
        let known = path::read(kept).errors;
        return matches!((types.as_slice(), known), ([one], Some(h)) if *one == h.class);
    }
    if app && !nested && types.is_empty() && arguments.is_empty() {
        let kept = file.index.settings.get(path::AROUND).map(String::as_str);
        let setup = path::read(kept).setup;
        // Login that was read acts on no request without `Authorization`.
        if setup.pipeline.contains(method) || (method == "UseAuthentication" && setup.login_read())
        {
            return true;
        }
    }
    if app || program.groups.contains(&target) {
        if !types.is_empty() {
            return false;
        }
        if MAPPINGS.contains(&method) {
            // The walk reads controller actions only: beside an acceptance of
            // row 2921 no mapped handler opens, and so nothing does.
            let kept = file.index.settings.get(path::AROUND).map(String::as_str);
            let read = path::read(kept);
            if read.accepted_2921() || read.setup.jwt.is_some() {
                return false;
            }
            // A handler runs for its own route only.
            let known = matches!(arguments.as_slice(), [Some(route), Some(handler)]
                if is_literal(*route) && is_handler(file, program, *handler));
            // A program of mappings alone opens only behind the switch of 2.15a.
            program.mapped |= known && super::handlers::opens();
            return known;
        }
        let address = matches!(method, "Run" | "RunAsync")
            && matches!(arguments.as_slice(), [Some(a)] if is_literal(*a));
        if app && method == "MapControllers" && arguments.is_empty() && !nested {
            program.mapped = true;
        }
        let written: Vec<String> = arguments
            .iter()
            .map(|a| a.map_or_else(String::new, |a| text(file, a).to_owned()))
            .collect();
        let fast = app && !nested && super::fast::statement(false, method, &written);
        program.mapped |= fast;
        return fast || app && PIPELINE.contains(&method) && (arguments.is_empty() || address);
    }
    let Some(builder) = program.builder.as_deref() else {
        return false;
    };
    // A set-up method of the project that was read in full.
    let kept = || path::read(file.index.settings.get(path::AROUND).map(String::as_str)).setup;
    if !nested && types.is_empty() {
        let plain = arguments
            .iter()
            .all(|a| a.is_some_and(|a| text(file, a) == format!("{builder}.Configuration")));
        if plain && target == format!("{builder}.Services") && kept().services.contains(method) {
            return true;
        }
    }
    let written: Vec<String> = arguments
        .iter()
        .map(|a| a.map_or_else(String::new, |a| text(file, a).to_owned()))
        .collect();
    if !nested
        && types.is_empty()
        && target == format!("{builder}.Services")
        && super::fast::statement(true, method, &written)
    {
        return true;
    }
    if !arguments.is_empty() {
        return false;
    }
    if target == format!("{builder}.Logging") {
        return types.is_empty() && LOGGING.contains(&method);
    }
    if target != format!("{builder}.Services") {
        return false;
    }
    if LIFETIMES.contains(&method) {
        return !types.is_empty() && types.iter().all(|t| harmless(file, t, None, file.index, 0));
    }
    types.is_empty()
        && (SERVICES.contains(&method) || (method == "AddAuthorization" && kept().authorization))
}

/// A class or interface of the project that is nothing of the framework: it
/// cannot be a filter, a model provider or a startup step.
fn harmless(
    file: &File<'_, '_>,
    name: &str,
    scope: Option<&Symbol>,
    written_in: &FileIndex,
    depth: usize,
) -> bool {
    let Some(found) = file
        .project
        .find_strict(name, scope)
        .filter(|found| seen(file, found, name, scope, written_in))
    else {
        return false;
    };
    depth < 8
        && matches!(
            found.kind,
            SymbolKind::Class | SymbolKind::Record | SymbolKind::Interface
        )
        && file
            .project
            .files
            .iter()
            .flat_map(|f| f.symbols.iter().map(move |s| (f, s)))
            // Every part of a partial type has its own bases.
            .filter(|(_, s)| {
                is_type(s.kind)
                    && qualified(&s.id) == qualified(&found.id)
                    && s.namespace == found.namespace
            })
            .flat_map(|(f, s)| s.bases.iter().map(move |b| (f, s, b)))
            .all(|(f, s, base)| {
                let plain = base.split('<').next().unwrap_or(base);
                matches!(base.as_str(), "IDisposable" | "IAsyncDisposable")
                    || harmless(file, plain, Some(s), f, depth + 1)
            })
}

/// Whether the written name can mean the type where it stands: its namespace is
/// around that place, imported there or for the whole project, or written out.
/// Otherwise the name is one of the framework.
fn seen(
    file: &File<'_, '_>,
    found: &Symbol,
    written: &str,
    scope: Option<&Symbol>,
    written_in: &FileIndex,
) -> bool {
    let space = found.namespace.as_str();
    let within = scope.map_or("", |s| s.namespace.as_str());
    let around = space.is_empty()
        || within == space
        || within
            .strip_prefix(space)
            .is_some_and(|rest| rest.starts_with('.'));
    let global = file
        .project
        .files
        .iter()
        .flat_map(|f| &f.imports)
        .filter_map(|i| i.strip_prefix("global "));
    around
        || written.starts_with(&format!("{space}."))
        || written_in
            .imports
            .iter()
            .map(String::as_str)
            .chain(global)
            .any(|i| i == space)
}
