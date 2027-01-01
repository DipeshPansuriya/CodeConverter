//! The set-up methods of the project: `builder.Services.AddX()` and
//! `app.UseX()` (rule book 2.13e). A method counts only when every one of its
//! statements is understood; one other line and it is not.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::Project as Sources;
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::{Read, child, head, named_children, walk};
use crate::csharp::syntax;

mod database;
mod login;
pub(super) mod program;
#[cfg(test)]
mod program_tests;
pub(super) mod start;
#[cfg(test)]
mod tests;

pub(super) use database::Database;

/// Every acceptance of row 2921. Karan reviews before it is turned on.
pub(super) const KARAN_REVIEWED_ROW_2921: bool = true;

pub(super) fn reviewed() -> bool {
    KARAN_REVIEWED_ROW_2921 || cfg!(test)
}

#[cfg(test)]
thread_local! {
    /// A test stands in for the switch: every action is walked.
    pub(super) static WALK_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// With the switch on every action is walked, whatever the project uses.
pub(super) fn walk_all() -> bool {
    #[cfg(test)]
    if WALK_ALL.get() {
        return true;
    }
    KARAN_REVIEWED_ROW_2921
}

impl Setup {
    /// The login set-up was read, converted or not.
    pub(super) fn login_read(&self) -> bool {
        self.login || self.jwt.is_some()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Setup {
    /// Methods on the services that are read in full.
    pub(super) services: BTreeSet<String>,
    /// Methods on the app that add only steps written as nothing.
    pub(super) pipeline: BTreeSet<String>,
    /// Methods called by the program that are not, with the reason.
    pub(super) left: BTreeMap<String, String>,
    /// The database set-up the program calls (row 2921).
    pub(super) database: Option<Database>,
    /// The login set-up the program calls was read: neutral without
    /// `Authorization` (row 2921).
    pub(super) login: bool,
    /// The login set-up is converted (row 2914): `conv_login_options` of the
    /// new app. `login` is then false.
    pub(super) jwt: Option<String>,
    /// The new app has a database module that reads the claims.
    pub(super) jwt_database: bool,
    /// A bare `AddAuthorization()` adds no policy (row 2921).
    pub(super) authorization: bool,
    /// Statements written in `Program.cs` that are accepted (row 3009).
    pub(super) program: BTreeSet<String>,
    /// Those of them that add nothing to the new app, by name, with what is
    /// not carried over.
    pub(super) unserved: BTreeMap<String, String>,
}

/// Steps of the app that need nothing in the new one.
const NEUTRAL_STEPS: &[&str] = &[
    "UseHttpsRedirection",
    "UseRouting",
    "UseSwagger",
    "UseSwaggerUI",
    "UseDeveloperExceptionPage",
];
/// Registrations of the framework with no argument.
const PLAIN: &[&str] = &[
    "AddHttpContextAccessor",
    "AddLogging",
    "AddOptions",
    "AddCors",
    "AddAuthorization",
    "AddEndpointsApiExplorer",
    "AddSwaggerGen",
    "AddOpenApi",
];
/// Steps and registrations of the framework. A method of the project with
/// such a name does not count: it may not be the one that is called.
const FRAMEWORK: &[&str] = &[
    "Use",
    "UseAntiforgery",
    "UseAuthentication",
    "UseAuthorization",
    "UseCertificateForwarding",
    "UseCookiePolicy",
    "UseCors",
    "UseDefaultFiles",
    "UseDeveloperExceptionPage",
    "UseDirectoryBrowser",
    "UseEndpoints",
    "UseExceptionHandler",
    "UseFileServer",
    "UseForwardedHeaders",
    "UseHeaderPropagation",
    "UseHealthChecks",
    "UseHostFiltering",
    "UseHsts",
    "UseHttpLogging",
    "UseHttpsRedirection",
    "UseMiddleware",
    "UseOutputCache",
    "UsePathBase",
    "UseRateLimiter",
    "UseRequestLocalization",
    "UseRequestTimeouts",
    "UseResponseCaching",
    "UseResponseCompression",
    "UseRewriter",
    "UseRouting",
    "UseSession",
    "UseStaticFiles",
    "UseStatusCodePages",
    "UseSwagger",
    "UseSwaggerUI",
    "UseW3CLogging",
    "UseWebSockets",
    "UseWelcomePage",
    "UseWhen",
    "AddAntiforgery",
    "AddAuthentication",
    "AddAuthorization",
    "AddControllers",
    "AddCors",
    "AddDbContext",
    "AddHostFiltering",
    "AddHsts",
    "AddHttpClient",
    "AddHttpContextAccessor",
    "AddHttpsRedirection",
    "AddIdentity",
    "AddLogging",
    "AddMvc",
    "AddOptions",
    "AddOutputCache",
    "AddRateLimiter",
    "AddResponseCaching",
    "AddRouting",
    "AddScoped",
    "AddSession",
    "AddSingleton",
    "AddTransient",
];
/// Imported in every file of a web project with `ImplicitUsings`.
const IMPLICIT: &[&str] = &[
    "Microsoft.AspNetCore.Builder",
    "Microsoft.AspNetCore.Http",
    "Microsoft.AspNetCore.Routing",
    "Microsoft.Extensions.Configuration",
    "Microsoft.Extensions.DependencyInjection",
    "Microsoft.Extensions.Hosting",
    "Microsoft.Extensions.Logging",
];
const UNSEEN: &str = "it may not be the method that is called here";
const DATA: &str = "it sets up the database: the data layer is not converted";
const LOGIN: &str = "it sets up login, which is not converted";
const UNREAD: &str = "it holds a statement that is not understood";

struct All<'a> {
    files: Vec<Read<'a>>,
    /// Every method of the project by name.
    methods: BTreeMap<&'a str, usize>,
    /// `global using` namespaces, each with the folder of its project.
    imported: BTreeSet<(String, String)>,
    /// The folders that hold a project file.
    projects: Vec<String>,
}

pub(super) fn read(project: &Sources) -> Setup {
    let mut files = Vec::new();
    for file in &project.files {
        if !file.path.to_ascii_lowercase().ends_with(".cs") {
            continue;
        }
        let text = file.text.trim_start_matches('\u{feff}');
        let Some(tree) = syntax::parse(text) else {
            return Setup::default();
        };
        files.push(Read {
            path: &file.path,
            text,
            tree,
        });
    }
    let mut all = All {
        methods: BTreeMap::new(),
        files: Vec::new(),
        imported: BTreeSet::new(),
        projects: project
            .files
            .iter()
            .filter(|f| f.path.to_ascii_lowercase().ends_with(".csproj"))
            .map(|f| folder(&f.path).to_owned())
            .collect(),
    };
    for file in &files {
        for node in walk(file.tree.root_node()) {
            if matches!(
                node.kind(),
                "method_declaration" | "local_function_statement"
            ) {
                *all.methods.entry(file.field(node, "name")).or_default() += 1;
            }
        }
    }
    all.files = files.iter().map(copy).collect();
    for file in &files {
        let at = all.project_of(file.path);
        for node in walk(file.tree.root_node()) {
            let written = file.tight(node);
            if node.kind() == "using_directive"
                && let Some(name) = written.strip_prefix("global using ")
            {
                all.imported
                    .insert((at.clone(), name.trim_end_matches(';').to_owned()));
            }
        }
    }
    for file in &project.files {
        let lower = file.path.to_ascii_lowercase();
        let web = file.text.contains("Sdk=\"Microsoft.NET.Sdk.Web\"");
        // A build file, not code.
        let text: String = file.text.split_whitespace().collect();
        let implicit = text.contains("<ImplicitUsings>enable</ImplicitUsings>")
            || text.contains("<ImplicitUsings>true</ImplicitUsings>");
        let shared = lower.ends_with("directory.build.props");
        if implicit && (shared || (web && lower.ends_with(".csproj"))) {
            let folders: Vec<String> = match shared {
                true => all.projects.clone(),
                false => vec![folder(&file.path).to_owned()],
            };
            for at in folders {
                for name in IMPLICIT {
                    all.imported.insert((at.clone(), (*name).to_owned()));
                }
            }
        }
    }
    let mut out = Setup {
        authorization: reviewed() && login::alone(&all, project),
        ..Setup::default()
    };
    let dialect = crate::csharp::data::database(project);
    // Methods with one call that C# may take elsewhere.
    let mut unseen = BTreeSet::new();
    program::read(&all, project, dialect, &mut out);
    for file in &all.files {
        let (builder, built) = variables(file);
        for node in walk(file.tree.root_node()) {
            if node.kind() != "global_statement" {
                continue;
            }
            for call in walk(node) {
                let Some((receiver, method)) = called(file, call) else {
                    continue;
                };
                let services = receiver.ends_with(".Services");
                let app = !receiver.contains('.') && method.starts_with("Use");
                if !(services || app) || all.methods.get(method) != Some(&1) {
                    continue;
                }
                let known = match services {
                    true => builder.iter().any(|b| receiver == format!("{b}.Services")),
                    false => built.contains(&receiver),
                };
                if !(known && all.callable(method, file, call)) {
                    unseen.insert(method.to_owned());
                    continue;
                }
                let kind = if services {
                    "IServiceCollection"
                } else {
                    "IApplicationBuilder"
                };
                if services && reviewed() {
                    if let Some(found) =
                        dialect.and_then(|dialect| database::read(&all, method, dialect))
                    {
                        out.database = Some(found);
                        out.services.insert(method.to_owned());
                        continue;
                    }
                    if login::read(&all, project, method) {
                        out.jwt = super::auth::opens()
                            .then(|| login::texts(&all, method))
                            .flatten()
                            .and_then(|(block, files)| {
                                super::auth::options_code(block, &files, &|| {
                                    crate::csharp::data::facts(project)
                                })
                            });
                        out.jwt_database = out.jwt.is_some() && dialect.is_some();
                        out.login = out.jwt.is_none();
                        out.services.insert(method.to_owned());
                        continue;
                    }
                }
                match all.method(method, kind, 0) {
                    Ok(()) if services => {
                        out.services.insert(method.to_owned());
                    }
                    Ok(()) => {
                        out.pipeline.insert(method.to_owned());
                    }
                    Err(why) => {
                        out.left.insert(method.to_owned(), why.to_owned());
                    }
                }
            }
        }
    }
    for name in unseen {
        out.services.remove(&name);
        out.pipeline.remove(&name);
        out.left.insert(name, UNSEEN.to_owned());
    }
    if out.left.values().any(|why| why == UNSEEN) {
        out.database = None;
        out.program.clear();
        out.login = false;
        out.jwt = None;
    }
    out
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The variables that hold the builder, and those that hold the app it built.
fn variables(file: &Read<'_>) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut builders, mut apps) = (BTreeSet::new(), BTreeSet::new());
    for node in walk(file.tree.root_node()) {
        if node.kind() != "variable_declarator" {
            continue;
        }
        let written = file.tight(node);
        let Some((name, value)) = written.split_once('=') else {
            continue;
        };
        if value.starts_with("WebApplication.Create") && value.contains("Builder(") {
            builders.insert(name.to_owned());
        } else if value
            .strip_suffix(".Build()")
            .is_some_and(|b| builders.contains(b))
        {
            apps.insert(name.to_owned());
        }
    }
    (builders, apps)
}

/// The namespace a node stands in, empty for the global one.
fn namespace(file: &Read<'_>, node: Node<'_>) -> String {
    let mut parts = Vec::new();
    let mut at = Some(node);
    while let Some(n) = at {
        if n.kind() == "namespace_declaration" {
            parts.push(file.tight_field(n, "name"));
        }
        at = n.parent();
    }
    let whole = named_children(file.tree.root_node())
        .into_iter()
        .find(|n| n.kind() == "file_scoped_namespace_declaration");
    parts.extend(whole.map(|n| file.tight_field(n, "name")));
    parts.reverse();
    parts.join(".")
}

fn copy<'a>(file: &Read<'a>) -> Read<'a> {
    Read {
        path: file.path,
        text: file.text,
        tree: file.tree.clone(),
    }
}

/// `receiver.Name<..>(..)`: the receiver without spaces and `Name`.
fn called<'a>(file: &Read<'a>, node: Node<'_>) -> Option<(String, &'a str)> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let function = node
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_access_expression")?;
    let name = file.field(function, "name");
    Some((
        file.tight_field(function, "expression"),
        name.split('<').next().unwrap_or(name).trim(),
    ))
}

impl<'a> All<'a> {
    /// The one method of this name and its file.
    fn one(&self, name: &str) -> Option<(&Read<'a>, Node<'_>)> {
        if self.methods.get(name) != Some(&1) {
            return None;
        }
        self.files.iter().find_map(|file| {
            walk(file.tree.root_node())
                .into_iter()
                .find(|n| n.kind() == "method_declaration" && file.field(*n, "name") == name)
                .map(|n| (file, n))
        })
    }

    fn project_of(&self, path: &str) -> String {
        self.projects
            .iter()
            .filter(|p| p.is_empty() || path.starts_with(&format!("{p}/")))
            .max_by_key(|p| p.len())
            .cloned()
            .unwrap_or_default()
    }

    /// Whether C# at `call` sees the one method of this name: no step of the
    /// framework is called so, its class can be called from there, and its
    /// namespace is imported or around the call.
    fn callable(&self, name: &str, from: &Read<'_>, call: Node<'_>) -> bool {
        let found = self.files.iter().find_map(|file| {
            walk(file.tree.root_node())
                .into_iter()
                .find(|n| n.kind() == "method_declaration" && file.field(*n, "name") == name)
                .map(|n| (file, n))
        });
        let Some((file, method)) = found else {
            return false;
        };
        let modifiers = |node: Node<'_>| -> Vec<&str> {
            named_children(node)
                .into_iter()
                .filter(|n| n.kind() == "modifier")
                .map(|n| file.text(n))
                .collect()
        };
        let own = modifiers(method);
        let class = method
            .parent()
            .and_then(|body| body.parent())
            .filter(|c| c.kind() == "class_declaration");
        let open = class.is_some_and(|c| {
            let of = modifiers(c);
            let nested = c.parent().and_then(|p| p.parent()).is_some_and(|p| {
                p.kind().ends_with("_declaration")
                    && p.kind() != "namespace_declaration"
                    && p.kind() != "file_scoped_namespace_declaration"
            });
            of.contains(&"static") && !of.contains(&"file") && !of.contains(&"private") && !nested
        });
        if FRAMEWORK.contains(&name)
            || !open
            || !own.iter().any(|m| matches!(*m, "public" | "internal"))
        {
            return false;
        }
        let wanted = namespace(file, method);
        let around = namespace(from, call);
        if wanted.is_empty() || around == wanted || around.starts_with(&format!("{wanted}.")) {
            return true;
        }
        let mut outer = Vec::new();
        let mut at = Some(call);
        while let Some(n) = at {
            outer.push(n.id());
            at = n.parent();
        }
        let written = walk(from.tree.root_node()).into_iter().any(|n| {
            n.kind() == "using_directive"
                && n.parent().is_some_and(|p| {
                    let above = if p.kind() == "declaration_list" {
                        p.parent()
                    } else {
                        Some(p)
                    };
                    above.is_some_and(|a| {
                        a.kind() == "file_scoped_namespace_declaration" || outer.contains(&a.id())
                    })
                })
                && from.tight(n) == format!("using {wanted};")
        });
        written
            || self
                .imported
                .contains(&(self.project_of(from.path), wanted))
    }

    /// The one method of this name, an extension of `kind`, read in full.
    fn method(&self, name: &str, kind: &str, depth: usize) -> Result<(), &'static str> {
        if depth > 3 || self.methods.get(name) != Some(&1) {
            return Err(UNREAD);
        }
        let found = self.files.iter().find_map(|file| {
            walk(file.tree.root_node())
                .into_iter()
                .find(|n| n.kind() == "method_declaration" && file.field(*n, "name") == name)
                .map(|n| (file, n))
        });
        let (file, method) = found.ok_or(UNREAD)?;
        let whole = file.text(method);
        // What it is about says more than "not understood".
        let why = if ["DbContext", "UseSqlite", "UseSqlServer", "UseNpgsql"]
            .iter()
            .any(|n| whole.contains(n))
        {
            DATA
        } else if [
            "AddAuthentication",
            "AddJwtBearer",
            "AddCookie",
            "AddIdentity",
        ]
        .iter()
        .any(|n| whole.contains(n))
        {
            LOGIN
        } else {
            UNREAD
        };
        if method.has_error() || child(method, "attribute_list").is_some() {
            return Err(why);
        }
        let list = method.child_by_field_name("parameters").ok_or(why)?;
        let parameters = named_children(list);
        let first = parameters.first().ok_or(why)?;
        let apps: &[&str] = if kind == "IApplicationBuilder" {
            &["IApplicationBuilder", "WebApplication"]
        } else {
            &["IServiceCollection"]
        };
        if !file.tight(*first).starts_with("this ")
            || !apps.contains(&file.field(*first, "type"))
            || parameters[1..]
                .iter()
                .any(|p| file.field(*p, "type") != "IConfiguration")
        {
            return Err(why);
        }
        let on = file.field(*first, "name");
        let body = method.child_by_field_name("body").ok_or(why)?;
        let statements = match body.kind() {
            "block" => named_children(body),
            _ => vec![body],
        };
        for statement in statements {
            let expression = match statement.kind() {
                "expression_statement" | "arrow_expression_clause" => statement.named_child(0),
                "invocation_expression" => Some(statement),
                "return_statement" if file.tight(statement) == format!("return {on};") => {
                    continue;
                }
                _ => None,
            };
            if !expression.is_some_and(|e| self.statement(file, e, on, kind, depth)) {
                return Err(why);
            }
        }
        Ok(())
    }

    fn statement(
        &self,
        file: &Read<'_>,
        node: Node<'_>,
        on: &str,
        kind: &str,
        depth: usize,
    ) -> bool {
        let Some((receiver, method)) = called(file, node) else {
            return false;
        };
        if receiver != on {
            return false;
        }
        let name = node
            .child_by_field_name("function")
            .map_or("", |f| file.field(f, "name"));
        let types: Vec<String> = name
            .split_once('<')
            .and_then(|(_, rest)| rest.strip_suffix('>'))
            .map(|inner| inner.split(',').map(|t| t.trim().to_owned()).collect())
            .unwrap_or_default();
        let arguments = node
            .child_by_field_name("arguments")
            .map(named_children)
            .unwrap_or_default();
        let own = self.methods.contains_key(method);
        if own {
            return self.callable(method, file, node)
                && types.is_empty()
                && arguments.iter().all(|a| {
                    file.text(*a)
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_')
                })
                && self.method(method, kind, depth + 1).is_ok();
        }
        let lambda = match arguments.as_slice() {
            [one] => one
                .named_child(0)
                .filter(|a| a.kind() == "lambda_expression"),
            _ => None,
        };
        let bare = types.is_empty() && arguments.is_empty();
        if kind == "IApplicationBuilder" {
            return bare && NEUTRAL_STEPS.contains(&method);
        }
        if program::opens() && program::registration(self, file, node) {
            return true;
        }
        match method {
            "AddSingleton" | "AddScoped" | "AddTransient" => {
                if types == ["IHttpContextAccessor", "HttpContextAccessor"] {
                    return arguments.is_empty()
                        && types.iter().all(|t| self.declared(t).is_empty());
                }
                if types.is_empty() {
                    // `typeof(IPipelineBehavior<,>)`: judged with the behaviours.
                    return arguments.len() == 2
                        && arguments.iter().all(|a| {
                            let written = file.tight(*a);
                            written.starts_with("typeof(") && written.contains("<,>")
                        });
                }
                arguments.is_empty() && types.iter().all(|t| self.harmless(t, 0))
            }
            "AddMediator" | "AddMediatR" => lambda.is_some_and(|l| mediator(file, l)),
            "AddLocalization" => lambda.is_some_and(|l| {
                let body = l.child_by_field_name("body").map(|b| file.tight(b));
                body.is_some_and(|b| {
                    b.split_once(".ResourcesPath=\"")
                        .and_then(|(_, rest)| rest.strip_suffix('"'))
                        .is_some_and(|path| !path.contains('"'))
                })
            }),
            // Judged with the behaviours, which run them.
            "AddValidatorsFromAssemblyContaining" => arguments.is_empty(),
            "AddValidatorsFromAssembly" => arguments.len() == 1,
            _ => bare && PLAIN.contains(&method),
        }
    }

    fn declared(&self, name: &str) -> Vec<(usize, Node<'_>)> {
        let mut out = Vec::new();
        for (at, file) in self.files.iter().enumerate() {
            for node in walk(file.tree.root_node()) {
                if matches!(
                    node.kind(),
                    "class_declaration" | "record_declaration" | "interface_declaration"
                ) && file.field(node, "name") == name
                {
                    out.push((at, node));
                }
            }
        }
        out
    }

    /// A type of the project that is nothing of the framework.
    fn harmless(&self, written: &str, depth: usize) -> bool {
        let name = head(written);
        let parts = self.declared(name);
        depth < 8
            && !parts.is_empty()
            && parts.iter().all(|(at, node)| {
                let file = &self.files[*at];
                child(*node, "base_list").is_none_or(|bases| {
                    named_children(bases).into_iter().all(|base| {
                        // `: Base<T>(context)`: what is given to the base runs
                        // when an object is made, which the walk judges.
                        if base.kind() == "argument_list" && program::opens() {
                            return true;
                        }
                        let base = file.text(base);
                        matches!(base, "IDisposable" | "IAsyncDisposable")
                            || self.harmless(base, depth + 1)
                    })
                })
            })
    }
}

/// Only the settings of the mediator that change nothing of a send here.
fn mediator(file: &Read<'_>, lambda: Node<'_>) -> bool {
    let Some(body) = lambda.child_by_field_name("body") else {
        return false;
    };
    let lines = match body.kind() {
        "block" => named_children(body),
        _ => vec![body],
    };
    lines.into_iter().all(|line| {
        let text = file.tight(line);
        let Some((_, what)) = text.split_once('.') else {
            return false;
        };
        let one = text.matches(';').count() <= 1;
        one && (what.starts_with("ServiceLifetime=ServiceLifetime.")
            // Judged with the behaviours.
            || what.starts_with("PipelineBehaviors=")
            || what.starts_with("AddOpenBehavior(typeof(")
            || what.starts_with("RegisterServicesFromAssembly"))
    })
}
