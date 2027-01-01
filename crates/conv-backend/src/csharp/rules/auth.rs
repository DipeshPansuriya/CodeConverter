//! What `[Authorize]`, `[AllowAnonymous]`, roles, simple policies and the
//! fallback policy ask of a caller (rule book 2.17), by exact shape. One
//! thing that is not known is an error: the route stays closed.
//!
//! Routes that ask for login open only behind [`KARAN_REVIEWED_LOGIN`].

use std::collections::BTreeMap;

use tree_sitter::Node;

use super::behaviours::{child, named_children, walk};
use crate::csharp::data::query;
use crate::csharp::syntax;

#[path = "auth_hash.rs"]
mod hash;

#[path = "auth_jwt.rs"]
mod jwt;

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "auth_wired_tests.rs"]
mod wired;

/// Login as in .NET (row 2914): the token check, `[Authorize]` and the claims
/// of a verified token. On since karan-security reviewed it at 33007ac
/// (security-review-login.md, Part 4; the conditions there hold it). Write
/// routes stay closed: L4 and L9 are to be fixed before they open.
pub(super) const KARAN_REVIEWED_LOGIN: bool = true;

/// Whether a route that needs login may open at all.
pub(super) fn opens() -> bool {
    KARAN_REVIEWED_LOGIN || cfg!(test)
}

/// The class of the set `set` of the context class `context`.
fn entity_of(context: &str, set: &str, project: &[&str]) -> Option<String> {
    let mut found = Vec::new();
    for text in project.iter().filter(|t| t.contains(context)) {
        let tree = syntax::parse(text)?;
        for class in walk(tree.root_node()) {
            let named = |n: Node<'_>| {
                n.child_by_field_name("name")
                    .and_then(|n| text.get(n.byte_range()))
            };
            if class.kind() != "class_declaration" || named(class) != Some(context) {
                continue;
            }
            for property in walk(class) {
                if property.kind() != "property_declaration" || named(property) != Some(set) {
                    continue;
                }
                let kind = property.child_by_field_name("type");
                let kind = kind.and_then(|n| text.get(n.byte_range()))?;
                found.push(kind.strip_prefix("DbSet<")?.strip_suffix('>')?.to_owned());
            }
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

/// `fn conv_token_validated` of the new app: the event of the source, with its
/// query written as the converted queries are.
fn event_code(event: &jwt::event::Validated, project: &[&str], facts: &str) -> Option<String> {
    let facts: query::Facts = serde_json::from_str(facts).ok()?;
    let class = entity_of(&event.context, &event.set, project)?;
    let table = facts.table(&class).ok()?;
    let field = table.fields.iter().find(|f| f.property == event.key)?;
    if table.context != event.context
        || field.cs != "int"
        || field.nullable
        || field.refused.is_some()
    {
        return None;
    }
    let asked = query::Select {
        wheres: vec![query::Cond::With {
            column: field.column.clone(),
            nullable: false,
            op: query::Compare::Equal,
            value: (),
            optional: false,
        }],
        order: Vec::new(),
        skip: None,
        take: None,
        columns: Vec::new(),
        terminal: query::Terminal::Any,
    };
    let mut text = String::new();
    let mut values = 0;
    for piece in query::sql(facts.dialect(), table, &asked) {
        match piece {
            query::Piece::Text(part) => {
                text.push_str(&format!("    sql.push_str({part:?});\n"));
            }
            query::Piece::Value(()) => {
                values += 1;
                text.push_str(&format!(
                    "    sql.push_str(&crate::conv_db::param({values}, crate::conv_db::Kind::Plain));\n"
                ));
            }
            _ => return None,
        }
    }
    let address = facts.address.as_ref()?;
    if values != 1 {
        return None;
    }
    let keys: Vec<String> = address.keys.iter().map(|k| format!("{k:?}")).collect();
    let fallback = match &address.fallback {
        Some(value) => format!("Some({value:?})"),
        None => "None".to_owned(),
    };
    let jwt::event::Validated {
        subject,
        prefix,
        revision,
        wanted,
        ..
    } = event;
    Some(format!(
        r#"
// Claims of a type in any casing: older .NET counts them all as one type.
fn conv_count(user: &crate::conv_auth::Principal, kind: &str) -> usize {{
    user.claims().iter().filter(|(t, _)| t.eq_ignore_ascii_case(kind)).count()
}}

// `OnTokenValidated` of the source: false where it calls `context.Fail`.
async fn conv_token_validated(user: &crate::conv_auth::Principal) -> Result<bool, crate::conv_runtime::AppError> {{
    let failed = || crate::conv_runtime::AppError::internal("DbException");
    let Some(subject) = user.first({subject:?}) else {{
        return Ok(false);
    }};
    if conv_count(user, {subject:?}) != 1
        || conv_count(user, {revision:?}) != 1
        || user.first({revision:?}) != Some({wanted:?})
    {{
        return Ok(false);
    }}
    // `NumberStyles.None`: digits only, and .NET passes over trailing NULs.
    let Some(number) = subject
        .strip_prefix({prefix:?})
        .map(|v| v.trim_end_matches('\0'))
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|v| *v > 0)
    else {{
        return Ok(false);
    }};
    let context = crate::conv_db::Context::<()>::new(&[{keys}], {fallback});
    let mut sql = String::new();
{text}    let rows = context
        .fetch(&sql, &[crate::conv_db::Val::Int(Some(number))])
        .await
        .map_err(|_| failed())?;
    let row = rows.first().ok_or_else(failed)?;
    Ok(row.bool(0).map_err(|_| failed())? == Some(true))
}}
"#,
        keys = keys.join(", "),
    ))
}

/// `fn conv_login_options` of the new app for the set-up method with this body,
/// or none where the login of the source is not one that is known.
pub(super) fn options_code(
    block: &str,
    project: &[&str],
    data: &dyn Fn() -> Option<String>,
) -> Option<String> {
    let found = jwt::bearer(block, project).ok()?;
    // A key written in the source is not copied into the new app.
    let jwt::Key::Setting(name) = &found.key.from else {
        return None;
    };
    // An event that cannot be written leaves login closed.
    let event = match &found.validated {
        None => String::new(),
        Some(event) => event_code(event, project, &data()?)?,
    };
    let encoding = match found.key.encoding {
        jwt::Encoding::Base64 => "Base64",
        jwt::Encoding::Utf8 => "Utf8",
    };
    let text = |value: &Option<jwt::Text>| match value {
        None => "None".to_owned(),
        Some(jwt::Text::Fixed(fixed)) => format!("Some({fixed:?}.to_owned())"),
        Some(jwt::Text::Setting(key)) => format!("Some(conv_login_setting({key:?}))"),
    };
    let mut out = format!(
        "\n// The login of the source, read from its `AddJwtBearer`.\n\
         fn conv_login_setting(name: &str) -> String {{\n    \
         match crate::conv_auth::setting(name) {{\n        \
         Ok(Some(value)) if !value.is_empty() => value,\n        \
         Ok(_) => crate::conv_runtime::refuse_start(&format!(\"the setting {{name}} is not set\")),\n        \
         Err(why) => crate::conv_runtime::refuse_start(&why),\n    }}\n}}\n\
         \nfn conv_login_options() -> &'static crate::conv_auth::Options {{\n    \
         static ONE: std::sync::OnceLock<crate::conv_auth::Options> = std::sync::OnceLock::new();\n    \
         ONE.get_or_init(|| {{\n        \
         let value = conv_login_setting({name:?});\n        \
         let key = match crate::conv_auth::Key::from_setting({name:?}, Some(&value), crate::conv_auth::Encoding::{encoding}) {{\n            \
         Ok(key) => key,\n            \
         Err(why) => crate::conv_runtime::refuse_start(&why),\n        }};\n        \
         WEAK         let mut options = crate::conv_auth::Options::new(key);\n"
    );
    let weak = found.weak.as_ref().map_or_else(String::new, |w| {
        format!(
            "if key.weak({}, {}, {:?}, {}) {{\n            crate::conv_runtime::refuse_start({:?});\n        }}\n",
            w.shortest,
            w.distinct,
            w.placeholder,
            w.repeated,
            format!("the setting {name} is a weak or placeholder key"),
        )
    });
    out = out.replace("WEAK", &weak);
    let mut set = |name: &str, value: String| {
        out.push_str(&format!("        options.{name} = {value};\n"));
    };
    if let Some(algorithms) = &found.algorithms {
        let list: Vec<String> = algorithms
            .iter()
            .map(|a| format!("crate::conv_auth::Algorithm::{a}"))
            .collect();
        set("algorithms", format!("Some(&[{}])", list.join(", ")));
    }
    set("issuer", text(&found.issuer));
    set("audience", text(&found.audience));
    set("require_expiry", found.require_expiry.to_string());
    set("validate_lifetime", found.validate_lifetime.to_string());
    set("skew_seconds", found.skew_seconds.to_string());
    set("map_inbound", found.map_inbound.to_string());
    if let Some(claim) = &found.name_claim {
        set("name_claim", format!("{claim:?}"));
    }
    if let Some(claim) = &found.role_claim {
        set("role_claim", format!("{claim:?}"));
    }
    if let Some(prefix) = &found.prefix {
        set("prefix", format!("Some({prefix:?})"));
    }
    let challenge = match &found.challenge {
        jwt::Challenge::Bearer { details } => format!("Bearer {{ details: {details} }}"),
        jwt::Challenge::Fixed {
            status,
            content_type,
            body,
        } => {
            format!("Fixed {{ status: {status}, content_type: {content_type:?}, body: {body:?} }}")
        }
    };
    set(
        "challenge",
        format!("crate::conv_auth::Challenge::{challenge}"),
    );
    out.push_str("        options\n    })\n}\n");
    out.push_str(&event);
    Some(out)
}

/// The requirements of a route as the new app writes them, from the attributes
/// of its controller with its base classes, and of its action. Only the plain
/// `[Authorize]`, its `Roles`, and `[AllowAnonymous]`: policies close login.
/// `named` are the `Class.NAME` constants of the project that spell the scheme.
pub(super) fn needs_code(
    class: &[String],
    action: &[String],
    named: &[&str],
) -> Result<String, String> {
    let written = |lists: &[String]| -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for list in lists {
            let names = super::types::attribute_names(std::slice::from_ref(list));
            let login = |n: &String| n.contains("Authorize") || n.contains("AllowAnonymous");
            if !names.iter().any(login) {
                continue;
            }
            if names.len() != 1 {
                return Err("an attribute list with login and more".to_owned());
            }
            let inside = list.trim();
            let inside = inside.strip_prefix('[').unwrap_or(inside);
            out.push(inside.strip_suffix(']').unwrap_or(inside).trim().to_owned());
        }
        Ok(out)
    };
    let (class, action) = (written(class)?, written(action)?);
    let (class, action): (Vec<&str>, Vec<&str>) = (
        class.iter().map(String::as_str).collect(),
        action.iter().map(String::as_str).collect(),
    );
    let mut schemes = vec!["JwtBearerDefaults.AuthenticationScheme", "\"Bearer\""];
    schemes.extend(named);
    let all: Vec<String> = needs(&class, &action, &Policies::default(), &schemes)?
        .iter()
        .map(|need| match need {
            Need::Authenticated => "crate::conv_auth::Requirement::Authenticated".to_owned(),
            Need::Role(roles) => format!("crate::conv_auth::Requirement::Role(&{roles:?})"),
            Need::Claim(kind, values) => {
                format!("crate::conv_auth::Requirement::Claim({kind:?}, &{values:?})")
            }
        })
        .collect();
    Ok(format!("&[{}]", all.join(", ")))
}

/// One thing a caller must have; `conv_auth::Requirement` in the new app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Need {
    Authenticated,
    Role(Vec<String>),
    Claim(String, Vec<String>),
}

/// What `AddAuthorization` declares.
#[derive(Debug, Default)]
pub(super) struct Policies {
    /// By name in lower case: policy names are compared without regard to case.
    named: BTreeMap<String, Vec<Need>>,
    fallback: Option<Vec<Need>>,
}

/// What the attributes of a controller and of an action ask; empty means open.
/// Only the attributes that concern login are passed in, as written inside
/// the brackets. `schemes` are the spellings of the one configured scheme.
pub(super) fn needs(
    class: &[&str],
    action: &[&str],
    policies: &Policies,
    schemes: &[&str],
) -> Result<Vec<Need>, String> {
    let mut anonymous = false;
    let mut asked = Vec::new();
    let mut guarded = false;
    for written in class.iter().chain(action) {
        let unknown = || format!("`[{written}]` is not understood");
        if matches!(*written, "AllowAnonymous" | "AllowAnonymousAttribute") {
            anonymous = true;
            continue;
        }
        guarded = true;
        asked.extend(authorize(written, policies, schemes).ok_or_else(unknown)?);
    }
    // `[AllowAnonymous]` anywhere wins over every `[Authorize]`.
    Ok(match (anonymous, guarded) {
        (true, _) => Vec::new(),
        (false, true) => asked,
        (false, false) => policies.fallback.clone().unwrap_or_default(),
    })
}

/// One `[Authorize..]`.
fn authorize(written: &str, policies: &Policies, schemes: &[&str]) -> Option<Vec<Need>> {
    let (name, arguments) = match written.split_once('(') {
        Some((name, rest)) => (name.trim(), Some(rest.strip_suffix(')')?)),
        None => (written.trim(), None),
    };
    if !matches!(name, "Authorize" | "AuthorizeAttribute") {
        return None;
    }
    let code = format!("Call({});", arguments.unwrap_or_default());
    let tree = syntax::parse(&code)?;
    if tree.root_node().has_error() {
        return None;
    }
    let list = walk(tree.root_node())
        .into_iter()
        .find(|n| n.kind() == "argument_list")?;
    let (mut roles, mut policy, mut needs) = (false, false, Vec::new());
    for (at, argument) in named_children(list).into_iter().enumerate() {
        let text = code.get(argument.byte_range())?;
        // In an attribute `Name = value` is a property, parsed as an assignment.
        let (property, value) = match text.split_once('=') {
            Some((property, value)) if !property.contains('"') => (property.trim(), value.trim()),
            _ if at == 0 => ("Policy", text.trim()),
            _ => return None,
        };
        match property {
            "Roles" if !roles => {
                roles = true;
                let list: Vec<String> = plain(value)?
                    .split(',')
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map(str::to_owned)
                    .collect();
                if list.is_empty() {
                    return None;
                }
                needs.push(Need::Role(list));
            }
            "Policy" if !policy => {
                policy = true;
                let name = plain(value)?.to_ascii_lowercase();
                needs.extend(policies.named.get(&name)?.iter().cloned());
            }
            "AuthenticationSchemes" if schemes.contains(&value) => {}
            _ => return None,
        }
    }
    // With neither roles nor a policy the default policy holds.
    if !roles && !policy {
        needs.push(Need::Authenticated);
    }
    Some(needs)
}

/// The text of a string literal without escapes.
fn plain(written: &str) -> Option<&str> {
    let inside = written.strip_prefix('"')?.strip_suffix('"')?;
    (!inside.contains(['"', '\\'])).then_some(inside)
}

/// The statement `..Services.AddAuthorization(..);`, read in full.
pub(super) fn policies(statement: &str) -> Result<Policies, String> {
    read(statement).ok_or_else(|| "this `AddAuthorization` is not understood".to_owned())
}

struct Code<'a>(&'a str);

impl<'a> Code<'a> {
    fn text(&self, node: Node<'_>) -> &'a str {
        self.0.get(node.byte_range()).unwrap_or_default()
    }

    /// `receiver.name(arguments)`.
    fn call<'t>(&self, node: Node<'t>) -> Option<(Node<'t>, &'a str, Vec<Node<'t>>)> {
        if node.kind() != "invocation_expression" {
            return None;
        }
        let member = node.child_by_field_name("function")?;
        if member.kind() != "member_access_expression" {
            return None;
        }
        let arguments = named_children(node.child_by_field_name("arguments")?)
            .into_iter()
            .map(|a| match named_children(a)[..] {
                [value] if a.kind() == "argument" && a.child_count() == 1 => Some(value),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some((
            member.child_by_field_name("expression")?,
            self.text(member.child_by_field_name("name")?),
            arguments,
        ))
    }

    /// `name => body` or `(name) => body`.
    fn lambda<'t>(&self, node: Node<'t>) -> Option<(&'a str, Node<'t>)> {
        if node.kind() != "lambda_expression" {
            return None;
        }
        let parameters = node.child_by_field_name("parameters")?;
        let name = self.text(parameters).trim_matches(['(', ')']).trim();
        let simple = name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.is_empty();
        Some((simple.then_some(name)?, node.child_by_field_name("body")?))
    }

    /// The `Require..` calls on `start`, in the order written.
    fn chain(&self, mut node: Node<'_>, start: &dyn Fn(Node<'_>) -> bool) -> Option<Vec<Need>> {
        let mut needs = Vec::new();
        while !start(node) {
            let (receiver, name, arguments) = self.call(node)?;
            let values = arguments
                .iter()
                .map(|a| plain(self.text(*a)).map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            needs.push(match (name, &values[..]) {
                ("RequireAuthenticatedUser", []) => Need::Authenticated,
                ("RequireRole", [_, ..]) => Need::Role(values),
                ("RequireClaim", [kind, rest @ ..]) => Need::Claim(kind.clone(), rest.to_vec()),
                _ => return None,
            });
            node = receiver;
        }
        // A policy that asks nothing does not build in ASP.NET.
        needs.reverse();
        (!needs.is_empty()).then_some(needs)
    }
}

fn read(statement: &str) -> Option<Policies> {
    let tree = syntax::parse(statement)?;
    if tree.root_node().has_error() {
        return None;
    }
    let code = Code(statement);
    let call = walk(tree.root_node())
        .into_iter()
        .find(|n| n.kind() == "invocation_expression")?;
    let (_, name, arguments) = code.call(call)?;
    let mut found = Policies::default();
    if name != "AddAuthorization" {
        return None;
    }
    let lambda = match arguments[..] {
        [] => return Some(found),
        [lambda] => lambda,
        _ => return None,
    };
    let (options, body) = code.lambda(lambda)?;
    if body.kind() != "block" {
        return None;
    }
    for statement in named_children(body) {
        if statement.kind() == "comment" {
            continue;
        }
        if statement.kind() != "expression_statement" {
            return None;
        }
        let expression = *named_children(statement).first()?;
        if expression.kind() == "assignment_expression" {
            let left = code.text(expression.child_by_field_name("left")?);
            let right = expression.child_by_field_name("right")?;
            let (builder, build, none) = code.call(right)?;
            if left != format!("{options}.FallbackPolicy")
                || build != "Build"
                || !none.is_empty()
                || found.fallback.is_some()
            {
                return None;
            }
            let new = |n: Node<'_>| {
                n.kind() == "object_creation_expression"
                    && child(n, "initializer_expression").is_none()
                    && code.text(n) == "new AuthorizationPolicyBuilder()"
            };
            found.fallback = Some(code.chain(builder, &new)?);
            continue;
        }
        let (receiver, add, arguments) = code.call(expression)?;
        let [name, policy] = arguments[..] else {
            return None;
        };
        if code.text(receiver) != options || add != "AddPolicy" {
            return None;
        }
        let name = plain(code.text(name))?.to_ascii_lowercase();
        let (builder, body) = code.lambda(policy)?;
        let needs = code.chain(body, &|n| {
            n.kind() == "identifier" && code.text(n) == builder
        })?;
        if found.named.insert(name, needs).is_some() {
            return None;
        }
    }
    Some(found)
}

/// The policies of the whole project: `AddAuthorization` at most once, on the
/// service collection, as a statement that is always run.
pub(super) fn registered(project: &[&str]) -> Result<Policies, String> {
    let closed = || "`AddAuthorization` is not registered once, in the open".to_owned();
    let count = |word: &str| {
        project
            .iter()
            .map(|t| t.matches(word).count())
            .sum::<usize>()
    };
    for word in [
        "AuthorizationOptions",
        "IAuthorizationPolicyProvider",
        "IAuthorizationHandler",
    ] {
        if count(word) > 0 {
            return Err(format!("the project also uses `{word}`"));
        }
    }
    match count("AddAuthorization") {
        0 => return Ok(Policies::default()),
        1 => {}
        _ => return Err(closed()),
    }
    let code = project
        .iter()
        .find(|t| t.contains("AddAuthorization"))
        .ok_or_else(closed)?;
    let tree = syntax::parse(code).ok_or_else(closed)?;
    if tree.root_node().has_error() {
        return Err(closed());
    }
    let read = Code(code);
    let statement = walk(tree.root_node())
        .into_iter()
        .find_map(|n| {
            let (receiver, name, _) = read.call(n)?;
            let services = matches!(read.text(receiver), "services" | "builder.Services");
            let statement = n.parent()?;
            let outer = statement.parent()?;
            let always = outer.kind() == "global_statement"
                || (outer.kind() == "block" && outer.parent()?.kind() == "method_declaration");
            (name == "AddAuthorization"
                && services
                && statement.kind() == "expression_statement"
                && always)
                .then_some(statement)
        })
        .ok_or_else(closed)?;
    policies(read.text(statement))
}

/// The middleware of the program in order: authentication once, then
/// authorization once. Anything else is closed.
pub(super) fn order(calls: &[&str]) -> Result<(), String> {
    let login: Vec<&str> = calls
        .iter()
        .copied()
        .filter(|c| matches!(*c, "UseAuthentication" | "UseAuthorization"))
        .collect();
    if login == ["UseAuthentication", "UseAuthorization"] {
        return Ok(());
    }
    Err("`UseAuthentication` and `UseAuthorization` are not each called once, in this order".into())
}
