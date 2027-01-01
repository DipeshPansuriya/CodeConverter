//! Statements of `Program.cs` that are known by their exact shape (rule book
//! 2.13g). One thing more than the shape and the statement is not accepted: the
//! route stays closed and the statement is named.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::Project as Sources;
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::{Read, child, named_children, walk};
use crate::csharp::{appsettings, syntax};

#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Startup {
    /// Top-level statements of the program, as written.
    pub(super) accepted: BTreeSet<String>,
    /// What is not accepted, by kind and name, with the reason.
    pub(super) left: Vec<(String, String, String)>,
    /// Any origin, header and method is answered, as the program says.
    pub(super) cors_any: bool,
    /// The route prefix that a convention of the project puts before every
    /// controller.
    pub(in crate::csharp) prefix: Option<String>,
    /// Filters and conventions read in full: kind, name as listed, what it does.
    pub(super) registered: Vec<(String, String, String)>,
    /// The registered filter of the exact shape answers a refused input
    /// before the action, where `[ApiController]` does not answer first.
    pub(super) model_state: bool,
    /// `app.UseX(..)` calls with arguments that are written as nothing.
    pub(super) neutral: BTreeMap<String, String>,
}

struct All<'a> {
    files: Vec<Read<'a>>,
    /// Names of types declared by the project.
    types: BTreeSet<String>,
    /// Those of them that take type arguments.
    generic: BTreeSet<String>,
    /// Names of static methods with a parameter: each may extend another type.
    extensions: BTreeSet<String>,
    /// The text of every file that is not C# and not a settings file.
    other: Vec<&'a str>,
    project: &'a Sources,
}

pub(super) fn read(project: &Sources) -> Startup {
    let mut files = Vec::new();
    for file in &project.files {
        if !file.path.to_ascii_lowercase().ends_with(".cs") {
            continue;
        }
        let text = file.text.trim_start_matches('\u{feff}');
        let Some(tree) = syntax::parse(text) else {
            return Startup::default();
        };
        files.push(Read {
            path: &file.path,
            text,
            tree,
        });
    }
    let mut all = All {
        files,
        types: BTreeSet::new(),
        generic: BTreeSet::new(),
        extensions: BTreeSet::new(),
        project,
        other: project
            .files
            .iter()
            .filter(|f| !f.path.to_ascii_lowercase().ends_with(".cs"))
            .filter(|f| !appsettings::is_settings_file(&f.path))
            .map(|f| f.text.as_str())
            .collect(),
    };
    all.declared_names();
    all.program()
}

/// `@name` is `name`.
fn bare(written: &str) -> &str {
    written.trim_start_matches('@')
}

/// `receiver.name(..)`: receiver and name by their tokens, arguments.
struct Invocation<'t> {
    receiver: String,
    method: String,
    on: Node<'t>,
    arguments: Vec<Node<'t>>,
}

fn invocation<'t>(file: &Read<'_>, node: Node<'t>) -> Option<Invocation<'t>> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let function = node
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_access_expression")?;
    let on = function.child_by_field_name("expression")?;
    let arguments = node
        .child_by_field_name("arguments")
        .map(named_children)
        .unwrap_or_default();
    Some(Invocation {
        receiver: file.tight(on),
        method: file.tight_field(function, "name"),
        on,
        arguments,
    })
}

/// `In` of `ParameterLocation.In` or of `{ In = .. }`: a member, not a type.
fn member_name(node: Node<'_>) -> bool {
    node.parent().is_some_and(|p| match p.kind() {
        "member_access_expression" => p.child_by_field_name("name") == Some(node),
        "member_binding_expression" => true,
        "assignment_expression" => p.child_by_field_name("left") == Some(node),
        _ => false,
    })
}

/// The value of an argument written without a name, `ref` or `out`.
fn value(argument: Node<'_>) -> Option<Node<'_>> {
    let plain = argument.child_count() == 1 && argument.named_child_count() == 1;
    argument.named_child(0).filter(|_| plain)
}

/// The values of exactly `N` unnamed arguments.
fn values<'t, const N: usize>(call: &Invocation<'t>) -> Option<[Node<'t>; N]> {
    let found: Option<Vec<Node<'t>>> = call.arguments.iter().map(|a| value(*a)).collect();
    found?.try_into().ok()
}

fn string<'a>(file: &Read<'a>, node: Node<'_>) -> Option<&'a str> {
    (node.kind() == "string_literal")
        .then(|| file.text(node))?
        .strip_prefix('"')?
        .strip_suffix('"')
        .filter(|text| !text.contains(['"', '\\']))
}

/// `name => body` with one parameter.
fn lambda<'a, 't>(file: &Read<'a>, node: Node<'t>) -> Option<(&'a str, Node<'t>)> {
    if node.kind() != "lambda_expression" {
        return None;
    }
    let body = node.child_by_field_name("body")?;
    let written = file.tight(node);
    let (name, _) = written.split_once("=>")?;
    let name = name.trim_start_matches('(').trim_end_matches(')');
    let parameters = node.child_by_field_name("parameters")?;
    let written = file.text(parameters).trim_matches(['(', ')']).trim();
    (written == name && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then_some((written, body))
}

/// A class that must be written exactly so.
struct Shape {
    text: &'static str,
    /// Names of the framework in it that the project may not declare.
    types: &'static [&'static str],
    calls: &'static [&'static str],
}

const PREFIX: &Shape = &Shape {
    text: "public class __C(string __prefix) : IApplicationModelConvention
{
    private readonly AttributeRouteModel __f = new(new RouteAttribute(__prefix));
    public void Apply(ApplicationModel __a)
    {
        foreach (var __s in __a.Controllers.SelectMany(__c => __c.Selectors))
        {
            __s.AttributeRouteModel = __s.AttributeRouteModel == null ? __f
                : AttributeRouteModel.CombineAttributeRouteModel(__f, __s.AttributeRouteModel);
        }
    }
}",
    types: &[
        "IApplicationModelConvention",
        "AttributeRouteModel",
        "RouteAttribute",
        "ApplicationModel",
    ],
    calls: &["SelectMany", "CombineAttributeRouteModel", "Apply"],
};

/// The filter that answers 422 with what the model state holds.
/// `errors` is not a name of its own: it is the key of the answer.
const FILTER: &Shape = &Shape {
    text: "public class __C : IActionFilter
{
    public void OnActionExecuting(ActionExecutingContext __context)
    {
        if (!__context.ModelState.IsValid)
        {
            var __reply = new ContentResult();
            var errors = new Dictionary<string, string[]>();
            foreach (var __pair in __context.ModelState)
            {
                errors.Add(__pair.Key, [.. __pair.Value.Errors.Select(__e => __e.ErrorMessage)]);
            }
            var __content = JsonSerializer.Serialize(new { errors });
            __reply.Content = __content;
            __reply.ContentType = \"application/json\";
            __context.HttpContext.Response.StatusCode = 422;
            __context.Result = __reply;
        }
    }
    public void OnActionExecuted(ActionExecutedContext __context) { }
}",
    types: &[
        "IActionFilter",
        "ActionExecutingContext",
        "ActionExecutedContext",
        "ContentResult",
        "Dictionary",
        "JsonSerializer",
    ],
    calls: &["Select", "Serialize"],
};

/// The leaves of a node, without comments.
fn tokens<'a>(text: &'a str, node: Node<'_>) -> Vec<&'a str> {
    walk(node)
        .into_iter()
        .filter(|n| n.child_count() == 0 && n.kind() != "comment")
        .map(|n| syntax::source(n, text))
        .filter(|t| !t.is_empty())
        .collect()
}

/// Framework types that a Swagger description is made of.
const DESCRIBED: &[&str] = &[
    "OpenApiSecurityScheme",
    "OpenApiSecurityRequirement",
    "OpenApiSecuritySchemeReference",
    "OpenApiInfo",
    "OpenApiContact",
    "OpenApiLicense",
    "List<string>",
    "InvalidOperationException",
];
/// Settings of `AddSwaggerGen` that only shape the description.
const SWAGGER: &[&str] = &[
    "AddSecurityDefinition",
    "AddSecurityRequirement",
    "CustomSchemaIds",
    "DocInclusionPredicate",
    "SupportNonNullableReferenceTypes",
    "SwaggerDoc",
    "TagActionsBy",
];
/// Levels and enrichers of Serilog that only say what is logged.
const LOG_CHAIN: &[&str] = &[
    "MinimumLevel.Verbose",
    "MinimumLevel.Debug",
    "MinimumLevel.Information",
    "MinimumLevel.Warning",
    "MinimumLevel.Error",
    "Enrich.FromLogContext",
];

impl All<'_> {
    fn declared_names(&mut self) {
        for file in &self.files {
            for node in walk(file.tree.root_node()) {
                let name = bare(file.field(node, "name"));
                if matches!(
                    node.kind(),
                    "class_declaration"
                        | "record_declaration"
                        | "struct_declaration"
                        | "interface_declaration"
                        | "enum_declaration"
                        | "delegate_declaration"
                ) {
                    self.types.insert(name.to_owned());
                    if child(node, "type_parameter_list").is_some() {
                        self.generic.insert(name.to_owned());
                    }
                }
                let takes = node
                    .child_by_field_name("parameters")
                    .is_some_and(|p| p.named_child_count() > 0);
                if node.kind() == "method_declaration"
                    && takes
                    && named_children(node)
                        .into_iter()
                        .any(|c| c.kind() == "modifier" && file.text(c) == "static")
                {
                    self.extensions.insert(name.to_owned());
                }
            }
        }
    }

    /// The one file that builds the app, with the builder and the app.
    fn program(&self) -> Startup {
        let mut out = Startup::default();
        let mut found = Vec::new();
        for file in &self.files {
            let mut builder = None;
            let mut app = None;
            for node in walk(file.tree.root_node()) {
                if node.kind() != "variable_declarator" {
                    continue;
                }
                let name = file.field(node, "name");
                let written = file.tight(node);
                if written == format!("{name}=WebApplication.CreateBuilder(args)") {
                    builder = Some(name);
                }
                if written.ends_with(".Build()") {
                    app = Some(name);
                }
            }
            if let (Some(builder), Some(app)) = (builder, app) {
                found.push((file, builder, app));
            }
        }
        let [(file, builder, app)] = found.as_slice() else {
            return out;
        };
        let root = file.tree.root_node();
        for global in named_children(root) {
            if global.kind() != "global_statement" {
                continue;
            }
            let Some(statement) = global.named_child(0) else {
                continue;
            };
            match self.judged(file, statement, builder, app, &mut out) {
                Some(Ok(())) => {
                    out.accepted.insert(file.text(statement).to_owned());
                }
                Some(Err((kind, name, why))) => {
                    out.left.push((kind.into(), name, why.into()));
                }
                None => {}
            }
        }
        out
    }

    /// `None` for a statement this list says nothing about.
    fn judged(
        &self,
        file: &Read<'_>,
        statement: Node<'_>,
        builder: &str,
        app: &str,
        out: &mut Startup,
    ) -> Option<Result<(), (&'static str, String, &'static str)>> {
        if statement.kind() == "if_statement" {
            let written = file.tight(statement);
            if !written.contains("Initialize") && !written.contains("Migrat") {
                return None;
            }
            let fine = self.migration(file, statement, builder, app);
            return Some(fine.ok_or_else(|| {
                (
                    "database migration",
                    "if".into(),
                    "it does more than migrate the database",
                )
            }));
        }
        if statement.kind() != "expression_statement" {
            return None;
        }
        let call = invocation(file, statement.named_child(0)?)?;
        if call.method == "AddControllers" && !call.arguments.is_empty() {
            let fine = if call.receiver == format!("{builder}.Services")
                && !self.extensions.contains("AddControllers")
            {
                self.mvc(file, &call, builder, out)?
            } else {
                false
            };
            return Some(fine.then_some(()).ok_or_else(|| {
                (
                    "registration",
                    "AddControllers".into(),
                    "not every line of its options is understood",
                )
            }));
        }
        let services = format!("{builder}.Services");
        let logger = format!("{app}.Services.GetRequiredService<ILoggerFactory>()");
        let name = call.method.clone();
        if let Some(found) = self.controllers(file, &call, builder, out) {
            return Some(found);
        }
        let (kind, fine, why): (_, bool, _) = if call.receiver == services {
            match name.as_str() {
                "AddLocalization" => (
                    "registration",
                    self.localization(file, &call),
                    "what it is configured with is not read",
                ),
                "AddCors" => (
                    "registration",
                    call.arguments.is_empty()
                        || super::setup::program::opens() && self.policy(file, &call).is_some(),
                    "named policies are not converted",
                ),
                "AddSwaggerGen" if !call.arguments.is_empty() => (
                    "registration",
                    self.swagger(file, &call),
                    "its lambda does more than describe the API",
                ),
                _ => return None,
            }
        } else if call.receiver == logger {
            (
                "logging set-up",
                call.arguments.is_empty() && self.logging(&name),
                "it does more than set up logging",
            )
        } else if call.receiver == app && name == "UseCors" {
            let fine = self.cors(file, &call);
            if fine {
                out.cors_any = true;
                out.neutral.insert(
                    name.clone(),
                    "any origin, header and method: the headers and the preflight are sent".into(),
                );
            }
            (
                "middleware",
                fine,
                "only any origin, header and method is converted",
            )
        } else if call.receiver == app && matches!(name.as_str(), "UseSwagger" | "UseSwaggerUI") {
            if call.arguments.is_empty() {
                return None;
            }
            let fine = self.served(file, &call);
            if fine {
                out.neutral.insert(
                    name.clone(),
                    "the API description and its page are not served".into(),
                );
            }
            ("middleware", fine, "what it is configured with is not read")
        } else {
            return None;
        };
        // A method of the project could stand in for the framework's.
        let own = call.receiver != logger && self.extensions.contains(&name);
        let framework = ["GetRequiredService", "CreateScope", "GetValue"];
        let fine = fine && !own && !framework.iter().any(|n| self.extensions.contains(*n));
        Some(if fine { Ok(()) } else { Err((kind, name, why)) })
    }

    /// `builder.Services.AddControllers(..)` with `.AddJsonOptions(..)` or a
    /// lambda of its own.
    fn controllers(
        &self,
        file: &Read<'_>,
        call: &Invocation<'_>,
        builder: &str,
        out: &mut Startup,
    ) -> Option<Result<(), (&'static str, String, &'static str)>> {
        let services = format!("{builder}.Services");
        if call.method != "AddJsonOptions" {
            return None;
        }
        let inner = invocation(file, call.on)?;
        if inner.receiver != services || inner.method != "AddControllers" {
            return None;
        }
        let framework = !self.extensions.contains("AddControllers")
            && !self.extensions.contains("AddJsonOptions");
        let mut result = Ok(());
        if !(framework && self.json(file, call)) {
            result = Err((
                "JSON options",
                "AddJsonOptions".into(),
                "they may change what is answered",
            ));
        }
        let options = match inner.arguments.is_empty() {
            true => Some(true),
            false if framework => self.mvc(file, &inner, builder, out),
            false => Some(false),
        };
        match options {
            Some(true) => {}
            Some(false) => {
                result = Err((
                    "registration",
                    "AddControllers".into(),
                    "not every line of its options is understood",
                ));
            }
            // Never accepted; the filters are listed by name.
            None if result.is_ok() => return None,
            None => {}
        }
        Some(result)
    }

    /// `o => o.JsonSerializerOptions.DefaultIgnoreCondition = ..Never`: the
    /// value ASP.NET has by itself, so nothing of an answer changes.
    /// <https://learn.microsoft.com/en-us/dotnet/api/system.text.json.jsonserializeroptions.defaultignorecondition>
    fn json(&self, file: &Read<'_>, call: &Invocation<'_>) -> bool {
        let Some((o, body)) = values::<1>(call).and_then(|[l]| lambda(file, l)) else {
            return false;
        };
        let written = file.tight(body);
        let set = format!("{o}.JsonSerializerOptions.DefaultIgnoreCondition=");
        if super::setup::program::opens() && self.json_lines(file, o, body) {
            return true;
        }
        !self.types.contains("JsonIgnoreCondition")
            && written.strip_prefix(&set).is_some_and(|value| {
                matches!(
                    value,
                    "JsonIgnoreCondition.Never"
                        | "System.Text.Json.Serialization.JsonIgnoreCondition.Never"
                )
            })
    }

    /// Lines that keep what ASP.NET does, or that only break a cycle of
    /// references: every one an assignment to the options.
    fn json_lines(&self, file: &Read<'_>, o: &str, body: Node<'_>) -> bool {
        const KEPT: [(&str, &str); 4] = [
            ("DefaultIgnoreCondition", "JsonIgnoreCondition.Never"),
            ("PropertyNamingPolicy", "JsonNamingPolicy.CamelCase"),
            ("PropertyNameCaseInsensitive", "true"),
            ("ReferenceHandler", "ReferenceHandler.IgnoreCycles"),
        ];
        let lines = match body.kind() {
            "block" => named_children(body),
            _ => vec![body],
        };
        let declared = [
            "JsonIgnoreCondition",
            "JsonNamingPolicy",
            "ReferenceHandler",
        ];
        !declared.iter().any(|n| self.types.contains(*n))
            && lines.into_iter().all(|line| {
                if line.kind() == "comment" {
                    return true;
                }
                let written = file.tight(line);
                let written = written.trim_end_matches(';');
                KEPT.iter().any(|(member, value)| {
                    written == format!("{o}.JsonSerializerOptions.{member}={value}")
                })
            })
    }

    /// `o => o.AddPolicy("name", p => ..)` with any origin, header and method:
    /// the name of the one policy.
    fn policy<'a>(&self, file: &Read<'a>, call: &Invocation<'_>) -> Option<&'a str> {
        let (o, body) = values::<1>(call).and_then(|[l]| lambda(file, l))?;
        let added =
            invocation(file, body).filter(|c| c.receiver == o && c.method == "AddPolicy")?;
        let [name, policy] = values::<2>(&added)?;
        let name = string(file, name)?;
        let (x, at) = lambda(file, policy)?;
        (self.any(file, x, at) && !self.extensions.contains("AddPolicy")).then_some(name)
    }

    /// `x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod()`, in any order.
    fn any<'t>(&self, file: &Read<'_>, x: &str, mut at: Node<'t>) -> bool {
        const ANY: [&str; 3] = ["AllowAnyHeader", "AllowAnyMethod", "AllowAnyOrigin"];
        let mut said = Vec::new();
        while let Some(part) = invocation(file, at) {
            if !part.arguments.is_empty() || said.len() > ANY.len() {
                return false;
            }
            said.push(part.method);
            at = part.on;
        }
        said.sort();
        file.text(at) == x && said == ANY && !ANY.iter().any(|n| self.extensions.contains(*n))
    }

    /// The options of `AddControllers`: every line a filter or a convention
    /// that is read in full. `None` when only global filters are not: they
    /// are listed by their own name, and the statement is not accepted.
    fn mvc(
        &self,
        file: &Read<'_>,
        call: &Invocation<'_>,
        builder: &str,
        out: &mut Startup,
    ) -> Option<bool> {
        let Some((o, body)) = values::<1>(call).and_then(|[l]| lambda(file, l)) else {
            return Some(false);
        };
        if body.kind() != "block" {
            return Some(false);
        }
        let mut fine = true;
        let mut filtered = false;
        // Of the filters, one that is read in full, added once.
        let mut answering = Vec::new();
        for line in named_children(body) {
            if line.kind() == "comment" {
                continue;
            }
            let added = (line.kind() == "expression_statement")
                .then(|| line.named_child(0))
                .flatten()
                .and_then(|e| invocation(file, e));
            match added {
                Some(added) if added.receiver == format!("{o}.Filters") => {
                    match self.answering(&added) {
                        Some(name) => answering.push(name),
                        None => filtered = true,
                    }
                }
                Some(added)
                    if added.receiver == format!("{o}.Conventions") && added.method == "Add" =>
                {
                    fine &= self.convention(file, &added, builder, out);
                }
                _ => fine = false,
            }
        }
        match answering.as_slice() {
            [] => {}
            [name] if fine && !filtered && !out.model_state => {
                out.model_state = true;
                out.registered.push((
                    "global filter".into(),
                    name.clone(),
                    "a refused input is answered 422 with the model state".into(),
                ));
            }
            _ => filtered = true,
        }
        (!fine || !filtered).then_some(fine)
    }

    /// `o.Filters.Add<F>()` where `F` is the only class of its name and is
    /// the filter of the shape, in a file that means the framework's JSON.
    fn answering(&self, added: &Invocation<'_>) -> Option<String> {
        let name = added.method.strip_prefix("Add<")?.strip_suffix('>')?;
        if !added.arguments.is_empty() || self.extensions.contains("Add") {
            return None;
        }
        let (in_file, node) = self.one_class(name)?;
        let json = self.files.iter().any(|f| {
            walk(f.tree.root_node())
                .into_iter()
                .filter(|n| n.kind() == "using_directive")
                .map(|n| f.tight(n))
                .any(|l| {
                    (l == "using System.Text.Json;" && f.path == in_file.path)
                        || l == "global using System.Text.Json;"
                })
        });
        (json && self.shaped(FILTER, in_file, node)).then(|| name.to_owned())
    }

    /// `o.Conventions.Add(new C(..))`.
    fn convention(
        &self,
        file: &Read<'_>,
        added: &Invocation<'_>,
        builder: &str,
        out: &mut Startup,
    ) -> bool {
        let Some([made]) = values::<1>(added) else {
            return false;
        };
        if made.kind() != "object_creation_expression" {
            return false;
        }
        let class = file.field(made, "type");
        let Some(arguments) = made.child_by_field_name("arguments") else {
            return false;
        };
        let arguments = named_children(arguments);
        let listed = added
            .on
            .parent()
            .and_then(|f| f.parent())
            .and_then(|c| c.child_by_field_name("arguments"))
            .map(|a| {
                let written = file.text(a);
                written.split_whitespace().collect::<Vec<_>>().join(" ")
            });
        let (Some(listed), Some((in_file, node))) = (listed, self.one_class(class)) else {
            return false;
        };
        let what = if arguments.is_empty() && self.groups(in_file, node) {
            "it sets the group of the API description only".to_owned()
        } else {
            let [argument] = arguments.as_slice() else {
                return false;
            };
            let Some((prefix, said)) =
                value(*argument).and_then(|a| self.prefix_given(file, a, builder))
            else {
                return false;
            };
            if out.prefix.is_some() || !self.shaped(PREFIX, in_file, node) {
                return false;
            }
            out.prefix = Some(prefix);
            said
        };
        out.registered.push(("convention".into(), listed, what));
        true
    }

    /// A literal, or a setting with a literal that stands in for it.
    fn prefix_given(
        &self,
        file: &Read<'_>,
        node: Node<'_>,
        builder: &str,
    ) -> Option<(String, String)> {
        let plain = |prefix: &str| {
            let prefix = prefix.trim_matches('/');
            (!prefix.is_empty()
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/')))
            .then(|| prefix.to_owned())
        };
        if let Some(text) = string(file, node) {
            let prefix = plain(text)?;
            let said = format!("every controller route starts with `{prefix}`");
            return Some((prefix, said));
        }
        if node.kind() != "binary_expression" {
            return None;
        }
        let written = file.tight(node);
        let (key, rest) = written
            .strip_prefix(&format!("{builder}.Configuration[\""))?
            .split_once("\"]??\"")?;
        let prefix = plain(rest.strip_suffix('"')?)?;
        // A settings file of the project that names the key decides it.
        let quoted = format!("\"{key}\"");
        if key.contains(['"', '\\'])
            || appsettings::may_set(self.project, key)
            || self.other.iter().any(|t| t.contains(&quoted))
        {
            return None;
        }
        let said = format!(
            "every controller route starts with `{prefix}`; the setting `{key}` is not read"
        );
        Some((prefix, said))
    }

    /// The only declaration of this name.
    fn one_class(&self, name: &str) -> Option<(&Read<'_>, Node<'_>)> {
        let mut found = Vec::new();
        for file in &self.files {
            for node in walk(file.tree.root_node()) {
                if matches!(
                    node.kind(),
                    "class_declaration" | "record_declaration" | "struct_declaration"
                ) && bare(file.field(node, "name")) == name
                {
                    found.push((file, node));
                }
            }
        }
        match found.as_slice() {
            [one] if one.1.kind() == "class_declaration" => Some(*one),
            _ => None,
        }
    }

    /// Whether the class is token for token the shape, names that start with
    /// `__` standing for its own.
    fn shaped(&self, shape: &Shape, file: &Read<'_>, node: Node<'_>) -> bool {
        let Some(tree) = syntax::parse(shape.text) else {
            return false;
        };
        let wanted = walk(tree.root_node())
            .into_iter()
            .find(|n| n.kind() == "class_declaration");
        let Some(wanted) = wanted else {
            return false;
        };
        let wanted = tokens(shape.text, wanted);
        let written = tokens(file.text, node);
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        let same = wanted.len() == written.len()
            && wanted.iter().zip(&written).all(|(w, t)| {
                if !w.starts_with("__") {
                    return w == t;
                }
                let name = t
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_');
                name && !wanted.contains(t) && *names.entry(w).or_insert(t) == *t
            });
        let distinct: BTreeSet<&str> = names.values().copied().collect();
        same && !node.has_error()
            && distinct.len() == names.len()
            && !shape.types.iter().any(|n| self.types.contains(*n))
            && !shape.calls.iter().any(|n| self.extensions.contains(*n))
    }

    /// A convention that only reads the attributes and sets the group of the
    /// API description.
    fn groups(&self, file: &Read<'_>, class: Node<'_>) -> bool {
        const CALLS: &[&str] = &[
            ".OfType<RouteAttribute>",
            ".FirstOrDefault",
            ".Split",
            ".First",
            ".ToLowerInvariant",
        ];
        let name = file.field(class, "name");
        let head = file.tight(class);
        if !head.starts_with(&format!("public class {name}:IControllerModelConvention{{"))
            || class.has_error()
            || [
                "IControllerModelConvention",
                "ControllerModel",
                "RouteAttribute",
            ]
            .iter()
            .any(|n| self.types.contains(*n))
            || [
                "OfType",
                "FirstOrDefault",
                "Split",
                "First",
                "ToLowerInvariant",
            ]
            .iter()
            .any(|n| self.extensions.contains(*n))
        {
            return false;
        }
        let Some(members) = class.child_by_field_name("body").map(named_children) else {
            return false;
        };
        let [method] = members.as_slice() else {
            return false;
        };
        let Some(parameters) = method.child_by_field_name("parameters").map(named_children) else {
            return false;
        };
        let [model] = parameters.as_slice() else {
            return false;
        };
        let model_name = file.field(*model, "name");
        if method.kind() != "method_declaration"
            || !file
                .tight(*method)
                .starts_with("public void Apply(ControllerModel")
            || file.field(*model, "type") != "ControllerModel"
        {
            return false;
        }
        let Some(body) = method.child_by_field_name("body") else {
            return false;
        };
        let lines: Vec<Node<'_>> = named_children(body)
            .into_iter()
            .filter(|n| n.kind() != "comment")
            .collect();
        let Some((last, before)) = lines.split_last() else {
            return false;
        };
        let group = format!("{model_name}.ApiExplorer.GroupName=");
        let set = file
            .tight(*last)
            .strip_prefix(&group)
            .and_then(|v| v.strip_suffix(';'))
            .is_some_and(|v| {
                v.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '"' | ' '))
            });
        set && before.iter().all(|line| {
            line.kind() == "local_declaration_statement"
                && walk(*line).into_iter().all(|n| match n.kind() {
                    "invocation_expression" => {
                        let called = n
                            .child_by_field_name("function")
                            .map(|f| file.tight(f))
                            .unwrap_or_default();
                        CALLS.iter().any(|c| called.ends_with(c))
                    }
                    "assignment_expression"
                    | "lambda_expression"
                    | "object_creation_expression"
                    | "implicit_object_creation_expression"
                    | "prefix_unary_expression"
                    | "postfix_unary_expression"
                    | "await_expression" => false,
                    _ => true,
                })
        })
    }

    /// `x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod()`, the only
    /// `UseCors` of the project, after the bare `AddCors()`.
    fn cors(&self, file: &Read<'_>, call: &Invocation<'_>) -> bool {
        let calls = |name: &str| {
            self.files
                .iter()
                .flat_map(|f| walk(f.tree.root_node()).into_iter().map(move |n| (f, n)))
                .filter_map(|(f, n)| invocation(f, n).map(|c| (f, c)))
                .filter(|(_, c)| bare(&c.method) == name)
                .collect::<Vec<_>>()
        };
        if calls("UseCors").len() != 1 {
            return false;
        }
        let added = calls("AddCors");
        let [(at, added)] = added.as_slice() else {
            return false;
        };
        let fine = match values::<1>(call) {
            None => false,
            // The policy by the name it was added with.
            Some([name]) if super::setup::program::opens() && string(file, name).is_some() => {
                self.policy(at, added) == string(file, name)
            }
            Some([l]) => {
                added.arguments.is_empty()
                    && lambda(file, l).is_some_and(|(x, body)| self.any(file, x, body))
            }
        };
        fine && !self.extensions.contains("UseCors") && !self.extensions.contains("AddCors")
    }

    /// `x => x.ResourcesPath = "path"`.
    fn localization(&self, file: &Read<'_>, call: &Invocation<'_>) -> bool {
        let Some((x, body)) = values::<1>(call).and_then(|[l]| lambda(file, l)) else {
            return false;
        };
        body.kind() == "assignment_expression"
            && body
                .child_by_field_name("left")
                .is_some_and(|l| file.tight(l) == format!("{x}.ResourcesPath"))
            && body
                .child_by_field_name("right")
                .is_some_and(|r| string(file, r).is_some())
    }

    /// `UseSwagger(c => c.RouteTemplate = "swagger/..")` and
    /// `UseSwaggerUI(x => x.SwaggerEndpoint("..", ".."))`: they serve the
    /// description only, under its own path.
    fn served(&self, file: &Read<'_>, call: &Invocation<'_>) -> bool {
        let Some((x, body)) = values::<1>(call).and_then(|[l]| lambda(file, l)) else {
            return false;
        };
        if call.method == "UseSwagger" {
            return body.kind() == "assignment_expression"
                && body
                    .child_by_field_name("left")
                    .is_some_and(|l| file.tight(l) == format!("{x}.RouteTemplate"))
                && body
                    .child_by_field_name("right")
                    .and_then(|r| string(file, r))
                    .is_some_and(|path| {
                        path.starts_with("swagger/")
                            && path.contains("{documentName}")
                            && path.ends_with(".json")
                    });
        }
        invocation(file, body).is_some_and(|inner| {
            inner.receiver == x
                && inner.method == "SwaggerEndpoint"
                && values::<2>(&inner)
                    .is_some_and(|all| all.iter().all(|a| string(file, *a).is_some()))
        })
    }

    /// Every line of the lambda is a known setting of the description, and
    /// nothing in it calls or assigns anything else.
    fn swagger(&self, file: &Read<'_>, call: &Invocation<'_>) -> bool {
        let Some((x, body)) = values::<1>(call).and_then(|[l]| lambda(file, l)) else {
            return false;
        };
        body.kind() == "block"
            && named_children(body).into_iter().all(|line| {
                line.kind() == "comment"
                    || (line.kind() == "expression_statement"
                        && line
                            .named_child(0)
                            .and_then(|e| invocation(file, e))
                            .is_some_and(|c| {
                                c.receiver == x
                                    && SWAGGER.contains(&c.method.as_str())
                                    && !self.extensions.contains(&c.method)
                                    && c.arguments
                                        .iter()
                                        .all(|a| value(*a).is_some_and(|v| self.inert(file, v, 0)))
                            }))
            })
    }

    /// An expression that only makes a value: nothing of the project runs and
    /// nothing is changed.
    fn inert(&self, file: &Read<'_>, node: Node<'_>, depth: usize) -> bool {
        if depth > 24 || node.has_error() {
            return false;
        }
        let below = |nodes: Vec<Node<'_>>| nodes.iter().all(|n| self.inert(file, *n, depth + 1));
        match node.kind() {
            // A member of a type of the project may run code.
            "identifier" => !self.types.contains(file.text(node)) || member_name(node),
            "comment" | "generic_name" | "predefined_type" | "string_literal"
            | "integer_literal" | "boolean_literal" | "null_literal" => true,
            "member_access_expression" | "conditional_access_expression" => {
                below(named_children(node))
            }
            "member_binding_expression"
            | "argument_list"
            | "initializer_expression"
            | "parenthesized_expression"
            | "throw_expression" => below(named_children(node)),
            "argument" | "element_binding_expression" | "bracketed_argument_list" => {
                below(named_children(node))
            }
            "binary_expression" => {
                syntax::operator_token(node) == "??" && below(named_children(node))
            }
            "lambda_expression" => node
                .child_by_field_name("body")
                .is_some_and(|b| b.kind() != "block" && self.inert(file, b, depth + 1)),
            // `Name = value` and `[key] = value` inside `{ .. }` only.
            "assignment_expression" => {
                node.parent()
                    .is_some_and(|p| p.kind() == "initializer_expression")
                    && below(named_children(node))
            }
            "object_creation_expression" => {
                let written = file.tight_field(node, "type");
                DESCRIBED.contains(&written.as_str())
                    // `List<..>` cannot mean a type of the project without
                    // type parameters.
                    && !match written.split_once('<') {
                        Some((name, _)) => self.generic.contains(name),
                        None => self.types.contains(&written),
                    }
                    && named_children(node)
                        .into_iter()
                        .filter(|c| Some(*c) != node.child_by_field_name("type"))
                        .all(|c| self.inert(file, c, depth + 1))
            }
            // `x?.Replace("a", "b")`.
            "invocation_expression" => {
                let function = node.child_by_field_name("function");
                function.is_some_and(|f| file.tight(f).ends_with(".Replace"))
                    && !self.extensions.contains("Replace")
                    && function.is_some_and(|f| self.inert(file, f, depth + 1))
                    && node.child_by_field_name("arguments").is_some_and(|a| {
                        named_children(a)
                            .into_iter()
                            .all(|a| value(a).is_some_and(|v| string(file, v).is_some()))
                    })
            }
            _ => false,
        }
    }

    /// The one method of this name, `this ILoggerFactory`, that makes a
    /// Serilog logger writing to the console and adds it.
    fn logging(&self, name: &str) -> bool {
        let mut found = Vec::new();
        for file in &self.files {
            for node in walk(file.tree.root_node()) {
                if node.kind() == "method_declaration" && bare(file.field(node, "name")) == name {
                    found.push((file, node));
                }
            }
        }
        let [(file, method)] = found.as_slice() else {
            return false;
        };
        let shadowed = ["LoggerConfiguration", "AnsiConsoleTheme", "ILoggerFactory"]
            .iter()
            .any(|n| self.types.contains(*n))
            || [
                "AddSerilog",
                "CreateLogger",
                "Console",
                "Verbose",
                "FromLogContext",
            ]
            .iter()
            .any(|n| self.extensions.contains(*n));
        let Some(list) = method.child_by_field_name("parameters") else {
            return false;
        };
        let [first] = named_children(list)[..] else {
            return false;
        };
        let factory = file.field(first, "name");
        let Some(body) = method.child_by_field_name("body") else {
            return false;
        };
        let lines: Vec<Node<'_>> = named_children(body)
            .into_iter()
            .filter(|n| n.kind() != "comment")
            .collect();
        let [made, added] = lines.as_slice() else {
            return false;
        };
        if shadowed
            || method.has_error()
            || child(*method, "attribute_list").is_some()
            || !file.tight(first).starts_with("this ")
            || file.field(first, "type") != "ILoggerFactory"
            || made.kind() != "local_declaration_statement"
        {
            return false;
        }
        let Some(declarator) = walk(*made)
            .into_iter()
            .find(|n| n.kind() == "variable_declarator")
        else {
            return false;
        };
        let log = file.field(declarator, "name");
        if file.tight(*added) != format!("{factory}.AddSerilog({log},dispose:true);") {
            return false;
        }
        let Some(mut at) = named_children(declarator).into_iter().nth(1) else {
            return false;
        };
        let mut first = true;
        loop {
            let Some(call) = invocation(file, at) else {
                return at.kind() == "object_creation_expression"
                    && file.tight(at) == "new LoggerConfiguration()";
            };
            let part = call.method.as_str();
            if first {
                if part != "CreateLogger" || !call.arguments.is_empty() {
                    return false;
                }
                first = false;
                at = call.on;
                continue;
            }
            // `.MinimumLevel.Verbose()`: the call stands on a member of the chain.
            if call.on.kind() != "member_access_expression" {
                return false;
            }
            let group = file.tight_field(call.on, "name");
            let whole = format!("{group}.{part}");
            let fine = (LOG_CHAIN.contains(&whole.as_str()) && call.arguments.is_empty())
                || (whole == "WriteTo.Console"
                    && call.arguments.iter().all(|a| {
                        a.named_child(a.named_child_count().saturating_sub(1) as u32)
                            .is_some_and(|v| {
                                string(file, v).is_some()
                                    || file.tight(v).starts_with("AnsiConsoleTheme.")
                            })
                    }));
            let Some(on) = call.on.child_by_field_name("expression") else {
                return false;
            };
            if !fine {
                return false;
            }
            at = on;
        }
    }

    /// `if (builder.Configuration.GetValue("key", true))` around a scope, the
    /// database context and its migration. The new app never runs it: it does
    /// not migrate a database.
    fn migration(&self, file: &Read<'_>, node: Node<'_>, builder: &str, app: &str) -> Option<()> {
        let condition = file.tight(node.child_by_field_name("condition")?);
        let key = condition
            .strip_prefix(&format!("{builder}.Configuration.GetValue(\""))?
            .strip_suffix("\",true)")
            .or_else(|| {
                condition
                    .strip_prefix(&format!("{builder}.Configuration.GetValue(\""))?
                    .strip_suffix("\",false)")
            })?;
        if key.contains(['"', '\\']) || node.child_by_field_name("alternative").is_some() {
            return None;
        }
        let body = node.child_by_field_name("consequence")?;
        let lines: Vec<String> = (body.kind() == "block").then(|| {
            named_children(body)
                .into_iter()
                .filter(|n| n.kind() != "comment")
                .map(|n| {
                    file.text(n)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        })?;
        let [scope, context, run] = lines.as_slice() else {
            return None;
        };
        let scope = scope
            .strip_prefix("using var ")?
            .strip_suffix(&format!(" = {app}.Services.CreateScope();"))?;
        let (context, kind) = context
            .strip_prefix("var ")?
            .split_once(&format!(" = {scope}.ServiceProvider.GetRequiredService<"))?;
        let kind = kind.strip_suffix(">();")?;
        let run = run
            .strip_prefix("await ")?
            .strip_suffix(&format!("({context});"))?;
        if run == format!("{context}.Database.MigrateAsync") {
            return Some(());
        }
        let own = run.strip_suffix(&format!("({context}")).unwrap_or(run);
        let (class, method) = own.split_once('.')?;
        self.migrates(class, method, kind).then_some(())
    }

    /// A static method of a static class that only works on the database of the
    /// context it is given and on its own locals.
    fn migrates(&self, class: &str, method: &str, kind: &str) -> bool {
        let mut classes = Vec::new();
        for file in &self.files {
            for node in walk(file.tree.root_node()) {
                if node.kind() == "class_declaration" && bare(file.field(node, "name")) == class {
                    classes.push((file, node));
                }
            }
        }
        let [(file, class)] = classes.as_slice() else {
            return false;
        };
        let Some(members) = class.child_by_field_name("body") else {
            return false;
        };
        let members: Vec<Node<'_>> = named_children(members)
            .into_iter()
            .filter(|n| n.kind() != "comment")
            .collect();
        let [only] = members.as_slice() else {
            return false;
        };
        if only.kind() != "method_declaration" || file.field(*only, "name") != method {
            return false;
        }
        let Some(context) = only
            .child_by_field_name("parameters")
            .and_then(|list| named_children(list).into_iter().next())
            .filter(|p| file.field(*p, "type") == kind)
            .map(|p| file.field(p, "name"))
        else {
            return false;
        };
        let Some(body) = only.child_by_field_name("body") else {
            return false;
        };
        let nodes = walk(body);
        let locals: BTreeSet<&str> = nodes
            .iter()
            .filter(|n| n.kind() == "variable_declarator")
            .map(|n| file.field(*n, "name"))
            .collect();
        let rooted = |written: &str| {
            let root = written
                .split(['.', '(', '<', '?', '!'])
                .next()
                .unwrap_or("");
            root == context || locals.contains(root)
        };
        nodes.iter().all(|node| match node.kind() {
            "assignment_expression" => {
                let left = file.tight_field(*node, "left");
                rooted(&left)
            }
            "invocation_expression" => {
                let written = file.tight(*node);
                let name = node
                    .child_by_field_name("function")
                    .map(|f| file.tight(f))
                    .unwrap_or_default();
                let called = name.rsplit('.').next().unwrap_or("");
                !self.extensions.contains(called)
                    && (rooted(&written) || written.starts_with("Convert."))
            }
            "object_creation_expression" => {
                file.tight_field(*node, "type") == "InvalidOperationException"
            }
            "prefix_unary_expression" | "postfix_unary_expression" => {
                !file.tight(*node).contains("++") && !file.tight(*node).contains("--")
            }
            _ => true,
        })
    }
}
