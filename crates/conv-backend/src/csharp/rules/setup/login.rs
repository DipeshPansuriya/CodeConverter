//! The set-up method that registers the JWT bearer login (row 2921, rule book
//! 2.13e). Reading it makes login neutral for a request **without** an
//! `Authorization` header and nothing more: such a request gets 501
//! (`start.rs`). What that rests on, read in the source of ASP.NET Core 10:
//!
//! - `AuthenticationMiddleware` runs request handler schemes, then the default
//!   scheme, and calls the next step whatever the result; only a principal that
//!   was returned becomes the user.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Security/Authentication/Core/src/AuthenticationMiddleware.cs>
//! - `JwtBearerHandler.HandleAuthenticateAsync` raises `OnMessageReceived`, then
//!   with no token and no `Authorization` header answers `NoResult`: nothing is
//!   validated and no other event runs.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Security/Authentication/JwtBearer/src/JwtBearerHandler.cs>
//! - `AuthorizationMiddleware`: an endpoint with no `[Authorize]` data and no
//!   fallback policy gives no policy, and the request goes on.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Security/Authorization/Policy/src/AuthorizationMiddleware.cs>
//! - `IClaimsTransformation` runs only after a successful result.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Http/Authentication.Core/src/AuthenticationService.cs>
//! - `JwtBearerConfigureOptions` also takes options (with `ForwardDefault`) from
//!   the configuration section `Authentication:Schemes:<name>`: such a section
//!   closes.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Security/Authentication/JwtBearer/src/JwtBearerConfigureOptions.cs>
//! - `JwtBearerPostConfigureOptions` throws for an `Authority` without HTTPS, so
//!   only the three options below may be set.
//!   <https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Security/Authentication/JwtBearer/src/JwtBearerPostConfigureOptions.cs>

use std::collections::BTreeSet;

use conv_core::model::Project as Sources;
use tree_sitter::Node;

use super::super::behaviours::{Read, child, named_children, walk};
use super::database::{arguments, lambda, literal, local, set_up, stops};
use super::{All, called};
use crate::csharp::syntax;

/// A word of code anywhere in the project that could make login act on a
/// request without a token.
const ELSEWHERE: &[&str] = &[
    "AddCookie",
    "AddScheme",
    "AddPolicyScheme",
    "AddRemoteScheme",
    "AddOAuth",
    "AddOpenIdConnect",
    "AddIdentity",
    "AddIdentityCore",
    "AddIdentityApiEndpoints",
    "AddNegotiate",
    "AddCertificate",
    "AddBearerToken",
    "AddAuthorizationBuilder",
    "IClaimsTransformation",
    "IAuthorizationPolicyProvider",
    "IAuthorizationMiddlewareResultHandler",
    "IAuthorizationService",
    "IAuthorizationHandler",
    "IPolicyEvaluator",
    "IAuthenticationSchemeProvider",
    "IAuthenticationService",
    "IAuthenticationHandlerProvider",
    "IAuthenticationHandler",
    "IPostConfigureOptions",
    "IConfigureOptions",
    "IConfigureNamedOptions",
    "IOptionsFactory",
    "PostConfigure",
    "PostConfigureAll",
    "ConfigureAll",
    "ForwardDefault",
    "ForwardAuthenticate",
    "ForwardDefaultSelector",
    "EventsType",
    "FallbackPolicy",
    "RequireAuthorization",
    "IStartupFilter",
    "IHostingStartup",
];

/// Names of the framework the shape relies on: no type or method of the project
/// may be called so.
const TAKEN: &[&str] = &[
    "AddOptions",
    "Configure",
    "Authorize",
    "AuthorizeAttribute",
    "AllowAnonymous",
    "AllowAnonymousAttribute",
    "AddAuthentication",
    "AddJwtBearer",
    "AddAuthorization",
    "FromBase64String",
    "Convert",
    "Encoding",
    "SymmetricSecurityKey",
    "SigningCredentials",
    "SecurityAlgorithms",
    "TokenValidationParameters",
    "JwtBearerDefaults",
    "JwtBearerEvents",
    "Distinct",
    "Count",
    "GetString",
    "Contains",
    // `Configure<JsonOptions>` would set what every answer is written with.
    "JsonOptions",
    "JsonSerializerOptions",
    "MvcOptions",
    "ApiBehaviorOptions",
    "CorsOptions",
    "RouteOptions",
    "AuthorizationOptions",
    "AuthenticationOptions",
    "JwtBearerOptions",
    "ForwardedHeadersOptions",
];

const RECEIVED: &str = "{ var TOKEN = CTX.HttpContext.Request.Headers.Authorization.ToString(); \
    if (TOKEN.StartsWith(WORD, StringComparison.OrdinalIgnoreCase)) \
    { CTX.Token = TOKEN[WORD.Length..].Trim(); } return Task.CompletedTask; }";

/// Events that a request without a token does not reach.
const UNREACHED: &[&str] = &[
    "OnTokenValidated",
    "OnChallenge",
    "OnAuthenticationFailed",
    "OnForbidden",
];

/// Whether nothing else in the project touches login or what stands before it.
pub(super) fn alone(all: &All<'_>, project: &Sources) -> bool {
    let configured = project.files.iter().any(|f| {
        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
        name.to_ascii_lowercase().starts_with("appsettings")
            && f.text.to_ascii_lowercase().contains("\"authentication")
    });
    !configured
        && all.files.iter().all(|file| {
            walk(file.tree.root_node()).into_iter().all(|node| {
                let word = match node.kind() {
                    "identifier" => file.text(node),
                    // `AddAuthorization(options => ..)` configures policies.
                    "invocation_expression" => {
                        return !called(file, node).is_some_and(|(_, m)| m == "AddAuthorization")
                            || arguments(node).is_some_and(|a| a.is_empty());
                    }
                    _ => return true,
                };
                !ELSEWHERE.contains(&word)
            })
        })
}

fn tokens<'a>(text: &'a str, node: Node<'_>) -> Vec<&'a str> {
    walk(node)
        .into_iter()
        .filter(|n| n.child_count() == 0 && n.kind() != "comment")
        .filter_map(|n| text.get(n.byte_range()))
        .collect()
}

/// `var token = ..Authorization..; if (token.StartsWith("x", ..)) ..` and
/// nothing else: the event reads that header only.
fn received(file: &Read<'_>, context: &str, body: Node<'_>) -> bool {
    let Some(first) = body.named_child(0) else {
        return false;
    };
    let Some((token, _)) = local(file, first) else {
        return false;
    };
    let word = walk(body)
        .into_iter()
        .find(|n| n.kind() == "string_literal")
        .map(|n| file.text(n));
    let Some(word) = word else {
        return false;
    };
    let expected = RECEIVED
        .replace("WORD", "\u{1}")
        .replace("CTX", context)
        .replace("TOKEN[", &format!("{token}["))
        .replace("TOKEN.", &format!("{token}."))
        .replace("var TOKEN", &format!("var {token}"))
        .replace('\u{1}', word);
    syntax::parse(&expected).is_some_and(|tree| {
        let top = tree.root_node();
        !top.has_error() && tokens(file.text, body) == tokens(&expected, top)
    })
}

/// A value that runs nothing: a literal, a name, a member of one, or a list.
fn value(file: &Read<'_>, node: Node<'_>) -> bool {
    walk(node).into_iter().all(|n| {
        !matches!(
            n.kind(),
            "invocation_expression"
                | "object_creation_expression"
                | "implicit_object_creation_expression"
                | "assignment_expression"
                | "await_expression"
                | "lambda_expression"
                | "anonymous_method_expression"
                | "with_expression"
                | "postfix_unary_expression"
        )
    }) && !file.text(node).contains("++")
}

/// `name = value` pairs of `{ .. }`.
fn assigned<'a, 't>(file: &Read<'a>, list: Node<'t>) -> Option<Vec<(&'a str, Node<'t>)>> {
    named_children(list)
        .into_iter()
        .filter(|n| n.kind() != "comment")
        .map(|n| {
            (n.kind() == "assignment_expression" && file.field(n, "operator") == "=")
                .then(|| Some((file.field(n, "left"), n.child_by_field_name("right")?)))?
        })
        .collect()
}

/// The statements of the lambda of `options => { a.B = c; }`.
fn settings<'a, 't>(file: &Read<'a>, given: Node<'t>) -> Option<Vec<(&'a str, Node<'t>)>> {
    let (parameter, body) = lambda(file, given)?;
    (body.kind() == "block").then_some(())?;
    named_children(body)
        .into_iter()
        .filter(|n| n.kind() != "comment")
        .map(|s| {
            let e = (s.kind() == "expression_statement").then(|| s.named_child(0))??;
            (e.kind() == "assignment_expression" && file.field(e, "operator") == "=")
                .then_some(())?;
            let member = file
                .field(e, "left")
                .strip_prefix(parameter.as_str())?
                .strip_prefix('.')?;
            Some((member, e.child_by_field_name("right")?))
        })
        .collect()
}

fn bearer_options(file: &Read<'_>, given: Node<'_>) -> Option<()> {
    for (member, made) in settings(file, given)? {
        match member {
            "TokenValidationParameters" => (made.kind() == "identifier").then_some(())?,
            "MapInboundClaims" => (made.kind() == "boolean_literal").then_some(())?,
            "Events" => {
                (made.kind() == "object_creation_expression"
                    && file.field(made, "type") == "JwtBearerEvents"
                    && arguments(made).is_none_or(|a| a.is_empty()))
                .then_some(())?;
                let list = child(made, "initializer_expression")?;
                for (event, handler) in assigned(file, list)? {
                    if UNREACHED.contains(&event) {
                        (handler.kind() == "lambda_expression").then_some(())?;
                        continue;
                    }
                    (event == "OnMessageReceived").then_some(())?;
                    let (context, body) = lambda(file, handler)?;
                    received(file, &context, body).then_some(())?;
                }
            }
            _ => return None,
        }
    }
    Some(())
}

/// A private static method of the same class that only reads what it is given.
fn helper(all: &All<'_>, file: &Read<'_>, class: Node<'_>, name: &str) -> bool {
    let Some((at, method)) = all.one(name) else {
        return false;
    };
    let modifiers: Vec<&str> = named_children(method)
        .into_iter()
        .filter(|n| n.kind() == "modifier")
        .map(|n| at.text(n))
        .collect();
    let own = at.path == file.path
        && method.parent().and_then(|p| p.parent()).map(|c| c.id()) == Some(class.id())
        && modifiers == ["private", "static"];
    let Some(body) = method.child_by_field_name("body") else {
        return false;
    };
    let locals: BTreeSet<&str> = walk(body)
        .into_iter()
        .filter(|n| n.kind() == "variable_declarator")
        .map(|n| at.field(n, "name"))
        .collect();
    own && walk(body).into_iter().all(|n| match n.kind() {
        "invocation_expression"
        | "object_creation_expression"
        | "await_expression"
        | "lambda_expression" => false,
        "assignment_expression" => locals.contains(at.field(n, "left")),
        "postfix_unary_expression" | "prefix_unary_expression" => {
            let written = at.text(n);
            !(written.contains("++") || written.contains("--"))
                || locals.contains(written.trim_matches(['+', '-']))
        }
        _ => true,
    })
}

/// A test before a `throw` that changes nothing.
fn check(all: &All<'_>, file: &Read<'_>, class: Node<'_>, on: &str, node: Node<'_>) -> bool {
    walk(node).into_iter().all(|n| match n.kind() {
        "identifier" => file.text(n) != on,
        "invocation_expression" => match called(file, n) {
            Some((_, method)) => {
                matches!(method, "Distinct" | "Count" | "GetString" | "Contains")
            }
            None => helper(all, file, class, file.field(n, "function")),
        },
        "assignment_expression"
        | "object_creation_expression"
        | "await_expression"
        | "lambda_expression"
        | "postfix_unary_expression" => false,
        _ => true,
    })
}

/// The one login registration, `true` when this statement is it.
fn statement(
    all: &All<'_>,
    file: &Read<'_>,
    class: Node<'_>,
    (on, configuration): (&str, &str),
    node: Node<'_>,
) -> Option<bool> {
    if node.kind() == "local_declaration_statement" {
        let (_, made) = local(file, node)?;
        let Some(made) = made else {
            return file.tight(node).starts_with("byte[]").then_some(false);
        };
        if literal(file, made).is_some() {
            return Some(false);
        }
        (made.kind() == "object_creation_expression").then_some(())?;
        let given = arguments(made).unwrap_or_default();
        let list = child(made, "initializer_expression");
        let plain = given.iter().all(|a| value(file, *a));
        match file.field(made, "type") {
            "SymmetricSecurityKey" | "SigningCredentials" => {
                (plain && list.is_none()).then_some(false)
            }
            "TokenValidationParameters" => (given.is_empty()
                && assigned(file, list?)?.iter().all(|(_, v)| value(file, *v)))
            .then_some(false),
            _ => None,
        }
    } else if node.kind() == "try_statement" {
        let body = node.child_by_field_name("body")?;
        for line in named_children(body) {
            if line.kind() == "comment" {
                continue;
            }
            let written = file.tight(line);
            let (to, rest) = written.split_once('=')?;
            let key = rest
                .strip_prefix("Convert.FromBase64String(")?
                .strip_prefix(configuration)?
                .strip_prefix("[\"")?
                .strip_suffix("\"]??\"\");")?;
            (!to.contains(['.', '[']) && !key.contains('"')).then_some(())?;
        }
        let rest: Vec<Node<'_>> = named_children(node)
            .into_iter()
            .filter(|n| n.id() != body.id() && n.kind() != "comment")
            .collect();
        let [catch] = rest[..] else {
            return None;
        };
        (catch.kind() == "catch_clause" && child(catch, "catch_filter_clause").is_none())
            .then_some(())?;
        stops(file, catch.child_by_field_name("body")?).then_some(false)
    } else if node.kind() == "if_statement" {
        (node.child_by_field_name("alternative").is_none()
            && check(all, file, class, on, node.child_by_field_name("condition")?)
            && stops(file, node.child_by_field_name("consequence")?))
        .then_some(false)
    } else {
        let call = (node.kind() == "expression_statement").then(|| node.named_child(0))??;
        let (receiver, method) = called(file, call)?;
        let given = arguments(call)?;
        let name = file.field(call.child_by_field_name("function")?, "name");
        match method {
            "AddOptions" => (receiver == on && given.is_empty() && name == method).then_some(false),
            "Configure" => {
                let of = name.split_once('<')?.1.strip_suffix('>')?;
                (receiver == on && !all.declared(of).is_empty()).then_some(())?;
                let [given] = given[..] else {
                    return None;
                };
                settings(file, given)?
                    .iter()
                    .all(|(_, v)| value(file, *v))
                    .then_some(false)
            }
            "AddJwtBearer" => {
                let scheme = "(JwtBearerDefaults.AuthenticationScheme)";
                (receiver == format!("{on}.AddAuthentication{scheme}")).then_some(())?;
                let [given] = given[..] else {
                    return None;
                };
                bearer_options(file, given)?;
                Some(true)
            }
            _ => None,
        }
    }
}

/// The body of the set-up method and every source file, for the reader of the
/// options. Only after `read` accepted the method.
pub(super) fn texts<'a>(all: &All<'a>, name: &str) -> Option<(&'a str, Vec<&'a str>)> {
    let (file, method) = all.one(name)?;
    let body = method.child_by_field_name("body")?;
    let block = file.text.get(body.byte_range())?;
    Some((block, all.files.iter().map(|f| f.text).collect()))
}

/// Whether no name the login shape relies on is taken by the project, nothing
/// else touches login, and it is registered once.
/// `unused` are those of them the caller's shape does not rest on.
pub(super) fn clear(all: &All<'_>, project: &Sources, unused: &[&str]) -> bool {
    let typed = TAKEN.iter().any(|n| !all.declared(n).is_empty());
    let named = TAKEN
        .iter()
        .any(|n| !unused.contains(n) && all.methods.contains_key(n));
    if typed || named || !alone(all, project) {
        return false;
    }
    let count = |word: &str| {
        all.files
            .iter()
            .flat_map(|f| {
                walk(f.tree.root_node())
                    .into_iter()
                    .filter(|n| n.kind() == "identifier" && f.text(*n) == word)
            })
            .count()
    };
    count("AddAuthentication") == 1 && count("AddJwtBearer") == 1
}

/// Whether the method is the login set-up in full and nothing else touches
/// login.
pub(super) fn read(all: &All<'_>, project: &Sources, name: &str) -> bool {
    if !clear(all, project, &[]) {
        return false;
    }
    let Some((file, method)) = all.one(name) else {
        return false;
    };
    let Some(class) = method.parent().and_then(|p| p.parent()) else {
        return false;
    };
    let Some((on, configuration, statements)) = set_up(file, method) else {
        return false;
    };
    let mut registered = 0;
    statements.into_iter().all(|node| {
        let found = statement(all, file, class, (&on, &configuration), node);
        registered += usize::from(found == Some(true));
        found.is_some()
    }) && registered == 1
}
