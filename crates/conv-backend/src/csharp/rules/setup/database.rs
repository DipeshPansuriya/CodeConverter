//! The set-up method that registers the database (row 2921, rule book 2.13e).
//! Its shape is read in full: locals taken from the configuration, one `switch`
//! over the provider, and a `default` that stops the start. The new app has one
//! provider; at start it compares the configured one with it and stops when
//! they differ (`start.rs`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::super::behaviours::{Read, child, named_children};
use super::{All, called};

/// What the start check of the new app compares.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Database {
    /// The configuration keys of the provider, in the order of `??`.
    pub(super) keys: Vec<String>,
    pub(super) fallback: String,
    pub(super) trim: bool,
    pub(super) lower: bool,
    /// The `case` of the provider the new app was built for.
    pub(super) label: String,
}

struct Chain {
    keys: Vec<String>,
    fallback: Option<String>,
}

pub(super) const CONNECT: [(&str, &str); 3] = [
    ("sqlite", "UseSqlite"),
    ("postgres", "UseNpgsql"),
    ("sqlserver", "UseSqlServer"),
];

/// Names a method of the project would take over.
pub(super) const TAKEN: &[&str] = &[
    "AddDbContext",
    "AddScoped",
    "UseSqlite",
    "UseNpgsql",
    "UseSqlServer",
    "GetRequiredService",
    "GetConnectionString",
];

/// The text of a plain string literal.
pub(super) fn literal(file: &Read<'_>, node: Node<'_>) -> Option<String> {
    if node.kind() != "string_literal" {
        return None;
    }
    let inner = file.text(node).strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('\\')).then(|| inner.to_owned())
}

/// The expression of each argument, `None` in all when one is named or `ref`.
pub(super) fn arguments<'t>(node: Node<'t>) -> Option<Vec<Node<'t>>> {
    let list = node
        .child_by_field_name("arguments")
        .or_else(|| child(node, "argument_list"))?;
    named_children(list)
        .into_iter()
        .filter(|a| a.kind() != "comment")
        .map(|a| (a.child_count() == 1).then(|| a.named_child(0)).flatten())
        .collect()
}

/// `x => body` with one parameter: its name and the body.
pub(super) fn lambda<'a, 't>(file: &Read<'a>, node: Node<'t>) -> Option<(String, Node<'t>)> {
    if node.kind() != "lambda_expression" || child(node, "modifier").is_some() {
        return None;
    }
    let parameters = file.tight(node.child_by_field_name("parameters")?);
    let name = parameters.trim_start_matches('(').trim_end_matches(')');
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    plain.then(|| (name.to_owned(), node.child_by_field_name("body")?).into())?
}

/// `this IServiceCollection services, IConfiguration configuration`, and the
/// statements of the block.
pub(super) fn set_up<'t>(
    file: &Read<'_>,
    method: Node<'t>,
) -> Option<(String, String, Vec<Node<'t>>)> {
    if method.has_error() || child(method, "attribute_list").is_some() {
        return None;
    }
    let parameters = named_children(method.child_by_field_name("parameters")?);
    let [services, configuration] = parameters.as_slice() else {
        return None;
    };
    if !file
        .tight(*services)
        .starts_with("this IServiceCollection ")
        || file.field(*configuration, "type") != "IConfiguration"
    {
        return None;
    }
    let body = method
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")?;
    let statements = named_children(body)
        .into_iter()
        .filter(|s| s.kind() != "comment")
        .collect();
    Some((
        file.field(*services, "name").to_owned(),
        file.field(*configuration, "name").to_owned(),
        statements,
    ))
}

/// The name and the value of `var x = value;`, `None` for any other statement.
pub(super) fn local<'a, 't>(
    file: &Read<'a>,
    node: Node<'t>,
) -> Option<(&'a str, Option<Node<'t>>)> {
    if node.kind() != "local_declaration_statement" || file.tight(node).starts_with("using") {
        return None;
    }
    let variables = child(node, "variable_declaration")?;
    let declared: Vec<Node<'t>> = named_children(variables)
        .into_iter()
        .filter(|c| c.kind() == "variable_declarator")
        .collect();
    let [one] = declared.as_slice() else {
        return None;
    };
    let name = one.child_by_field_name("name")?;
    let value = named_children(*one)
        .into_iter()
        .find(|c| c.id() != name.id() && c.kind() != "comment");
    Some((file.text(name), value))
}

fn chain(file: &Read<'_>, node: Node<'_>, configuration: &str, out: &mut Chain) -> Option<()> {
    if out.fallback.is_some() {
        return None;
    }
    if node.kind() == "binary_expression" {
        (file.field(node, "operator") == "??").then_some(())?;
        chain(file, node.child_by_field_name("left")?, configuration, out)?;
        return chain(file, node.child_by_field_name("right")?, configuration, out);
    }
    if let Some(found) = literal(file, node) {
        out.fallback = Some(found);
        return Some(());
    }
    if node.kind() == "element_access_expression" {
        (file.field(node, "expression") == configuration).then_some(())?;
        let list = node.child_by_field_name("subscript")?;
        let [key] = named_children(list)[..] else {
            return None;
        };
        out.keys.push(literal(file, key.named_child(0)?)?);
        return Some(());
    }
    let (receiver, method) = called(file, node)?;
    (receiver == configuration && method == "GetConnectionString").then_some(())?;
    let [name] = arguments(node)?[..] else {
        return None;
    };
    out.keys
        .push(format!("ConnectionStrings:{}", literal(file, name)?));
    Some(())
}

/// `throw new InvalidOperationException("..");`, alone or in a block.
pub(super) fn stops(file: &Read<'_>, node: Node<'_>) -> bool {
    let node = match node.kind() {
        "block" => match named_children(node)[..] {
            [one] => one,
            _ => return false,
        },
        _ => node,
    };
    node.kind() == "throw_statement"
        && node.named_child(0).is_some_and(|made| {
            made.kind() == "object_creation_expression"
                && file.field(made, "type") == "InvalidOperationException"
                && child(made, "initializer_expression").is_none()
                && arguments(made).is_some_and(|a| a.len() == 1 && literal(file, a[0]).is_some())
        })
}

/// Whether the class of the project has `base` among its bases, at any depth.
pub(super) fn derives(all: &All<'_>, name: &str, base: &str, depth: usize) -> bool {
    depth < 6
        && all.declared(name).iter().any(|(at, node)| {
            let file = &all.files[*at];
            node.kind() == "class_declaration"
                && child(*node, "base_list").is_some_and(|list| {
                    named_children(list).into_iter().any(|b| {
                        let written = file.text(b);
                        let head = written.split(['<', '(']).next().unwrap_or(written).trim();
                        head == base || derives(all, head, base, depth + 1)
                    })
                })
        })
}

/// The single type argument of `receiver.Name<T>(..)`.
pub(super) fn type_of<'a>(file: &Read<'a>, node: Node<'_>) -> Option<&'a str> {
    let name = file.field(node.child_by_field_name("function")?, "name");
    let inner = name.split_once('<')?.1.strip_suffix('>')?.trim();
    (!inner.contains([',', '<'])).then_some(inner)
}

/// What the start check needs, when every statement of the method is read and
/// the `switch` has one case for `dialect`.
pub(super) fn read(all: &All<'_>, name: &str, dialect: &str) -> Option<Database> {
    let (_, wanted) = CONNECT.iter().find(|(d, _)| *d == dialect)?;
    if TAKEN.iter().any(|n| all.methods.contains_key(n)) {
        return None;
    }
    let (file, method) = all.one(name)?;
    let (on, configuration, statements) = set_up(file, method)?;
    let (last, locals) = statements.split_last()?;
    let mut chains: BTreeMap<&str, Chain> = BTreeMap::new();
    for statement in locals {
        let (variable, value) = local(file, *statement)?;
        let mut found = Chain {
            keys: Vec::new(),
            fallback: None,
        };
        chain(file, value?, &configuration, &mut found)?;
        if found.keys.is_empty() || chains.insert(variable, found).is_some() {
            return None;
        }
    }
    (last.kind() == "switch_statement").then_some(())?;
    let asked = file.tight(last.child_by_field_name("value")?);
    let asked = asked.trim_start_matches('(').trim_end_matches(')');
    // `(x)` is stripped above, so the calls are given their brackets again.
    let (selector, trim, lower) = chains.keys().find_map(|v| {
        [
            (v.to_string(), false, false),
            (format!("{v}.ToLowerInvariant("), false, true),
            (format!("{v}.Trim().ToLowerInvariant("), true, true),
        ]
        .into_iter()
        .find(|(shape, ..)| shape == asked)
        .map(|(_, trim, lower)| (*v, trim, lower))
    })?;
    let fallback = chains[selector].fallback.clone()?;
    let mut label = None;
    let mut defaults = 0;
    for section in named_children(last.child_by_field_name("body")?) {
        if section.kind() == "comment" {
            continue;
        }
        (section.kind() == "switch_section").then_some(())?;
        let parts: Vec<Node<'_>> = named_children(section)
            .into_iter()
            .filter(|p| p.kind() != "comment")
            .collect();
        if file.text(section).starts_with("default") {
            (parts.len() == 1 && stops(file, parts[0])).then_some(())?;
            defaults += 1;
            continue;
        }
        let (first, body) = parts.split_first()?;
        let case = literal(file, *first).or_else(|| literal(file, first.named_child(0)?))?;
        let mut context = None;
        let mut ended = false;
        for statement in body {
            match statement.kind() {
                "break_statement" => ended = true,
                "if_statement" => {
                    let condition = file.tight(statement.child_by_field_name("condition")?);
                    let empty = chains.keys().any(|v| {
                        condition == format!("string.IsNullOrWhiteSpace({v})")
                            || condition == format!("string.IsNullOrEmpty({v})")
                    });
                    let alone = statement.child_by_field_name("alternative").is_none();
                    let then = statement.child_by_field_name("consequence")?;
                    (empty && alone && stops(file, then)).then_some(())?;
                }
                "expression_statement" => {
                    let call = statement.named_child(0)?;
                    let (receiver, method) = called(file, call)?;
                    (receiver == on).then_some(())?;
                    let [given] = arguments(call)?[..] else {
                        return None;
                    };
                    let (parameter, body) = lambda(file, given)?;
                    let of = type_of(file, call)?;
                    match method {
                        "AddDbContext" => {
                            let (receiver, used) = called(file, body)?;
                            (receiver == parameter && context.is_none()).then_some(())?;
                            let [address] = arguments(body)?[..] else {
                                return None;
                            };
                            let written = file.tight(address);
                            let known = chains.keys().any(|v| {
                                written == *v
                                    || (address.kind() == "binary_expression"
                                        && file.field(address, "operator") == "??"
                                        && file.field(address, "left") == *v
                                        && address
                                            .child_by_field_name("right")
                                            .is_some_and(|r| literal(file, r).is_some()))
                            });
                            (known && derives(all, of, "DbContext", 0)).then_some(())?;
                            context = Some(of);
                            if used == *wanted && label.replace(case.clone()).is_some() {
                                return None;
                            }
                            CONNECT.iter().any(|(_, u)| *u == used).then_some(())?;
                        }
                        "AddScoped" => {
                            let made = context?;
                            let expected = format!("{parameter}.GetRequiredService<{made}>()");
                            (file.tight(body) == expected && derives(all, made, of, 0))
                                .then_some(())?;
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        (ended && context.is_some()).then_some(())?;
    }
    (defaults == 1).then_some(())?;
    Some(Database {
        keys: chains.remove(selector)?.keys,
        fallback,
        trim,
        lower,
        label: label?,
    })
}
