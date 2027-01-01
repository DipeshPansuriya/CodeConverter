//! `OnTokenValidated` of one exact shape (rule book 2.17): two claim checks and
//! the question whether the user is still there. Names and literals are the
//! project's own; every other difference leaves login closed.

use tree_sitter::Node;

use super::super::super::behaviours::{named_children, walk};
use super::{Block, is_shape};
use crate::csharp::syntax;

/// What the event asks of a token that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Validated {
    /// The claim `PREFIX<number>`, once.
    pub(crate) subject: String,
    pub(crate) prefix: String,
    /// A second claim, once, with this value.
    pub(crate) revision: String,
    pub(crate) wanted: String,
    /// The `DbContext`, its set and the key property compared with the number.
    pub(crate) context: String,
    pub(crate) set: String,
    pub(crate) key: String,
}

const SHAPE: &str = "{ var Z0ID = Z0CTX.Principal?.Identity as ClaimsIdentity; \
    var Z0SUB = Z0ID?.FindFirst(Z0L0); \
    if (Z0SUB is null || Z0ID!.FindAll(Z0L0).Count() != 1 || Z0ID.FindAll(Z0L2).Count() != 1 \
    || Z0ID.FindFirst(Z0L2)?.Value != Z0L4 \
    || !Z0SUB.Value.StartsWith(Z0L5, StringComparison.Ordinal) \
    || !int.TryParse(Z0SUB.Value[Z0LEN..], NumberStyles.None, CultureInfo.InvariantCulture, \
    out var Z0NUM) || Z0NUM <= 0) { Z0CTX.Fail(Z0L6); return; } \
    var Z0DB = Z0CTX.HttpContext.RequestServices.GetRequiredService<Z0TYPE>(); \
    if (!await Z0DB.Z0SET.AnyAsync(Z0X => Z0X.Z0KEY == Z0NUM, Z0CTX.HttpContext.RequestAborted)) \
    { Z0CTX.Fail(Z0L7); return; } }";

/// Names the event means by the framework, which the project may not take over.
const TYPES: &[&str] = &[
    "ClaimsIdentity",
    "NumberStyles",
    "CultureInfo",
    "StringComparison",
];
const METHODS: &[&str] = &[
    "FindFirst",
    "FindAll",
    "Count",
    "StartsWith",
    "Fail",
    "AnyAsync",
    "GetRequiredService",
];

/// Whether no file declares one of the types, or an extension of one of the
/// method names.
fn untaken(project: &[&str]) -> bool {
    project
        .iter()
        .filter(|text| TYPES.iter().chain(METHODS).any(|w| text.contains(w)))
        .all(|text| {
            let Some(tree) = syntax::parse(text) else {
                return false;
            };
            if tree.root_node().has_error() {
                return false;
            }
            walk(tree.root_node()).into_iter().all(|node| {
                let name = node
                    .child_by_field_name("name")
                    .and_then(|n| text.get(n.byte_range()))
                    .unwrap_or_default()
                    .trim_start_matches('@');
                match node.kind() {
                    "class_declaration" | "struct_declaration" | "record_declaration" => {
                        !TYPES.contains(&name)
                    }
                    // C# 14 `extension(..)` blocks write no `this`.
                    "extension_declaration" => false,
                    "method_declaration" if METHODS.contains(&name) => {
                        !node.child_by_field_name("parameters").is_some_and(|list| {
                            named_children(list)
                                .into_iter()
                                .any(|p| syntax::takes_this(p, text))
                        })
                    }
                    _ => true,
                }
            })
        })
}

pub(super) fn read<'t>(
    block: &Block<'t, '_>,
    node: Node<'t>,
    project: &[&str],
) -> Option<Validated> {
    if node.kind() != "lambda_expression" || !untaken(project) {
        return None;
    }
    let written = block.text(node).split("=>").next()?.trim();
    let context = written
        .strip_prefix("async ")?
        .trim()
        .trim_matches(['(', ')']);
    let body = node.child_by_field_name("body")?;
    let of = |kind: &str| -> Vec<Node<'t>> {
        walk(body)
            .into_iter()
            .filter(|n| n.kind() == kind)
            .collect()
    };
    let name = |n: Node<'t>| block.field(n, "name");
    let [identity, subject, store] = of("variable_declarator")[..] else {
        return None;
    };
    let [number] = of("declaration_expression")[..] else {
        return None;
    };
    let strings = of("string_literal");
    let [l0, _, l2, _, l4, l5, l6, l7] = strings[..] else {
        return None;
    };
    // Claim types and values: plain ASCII with no escape.
    let plain = |n: Node<'t>| -> Option<String> {
        let value = block.literal(n)?;
        (value.chars().all(|c| c == ' ' || c.is_ascii_graphic()) && !block.text(n).contains('\\'))
            .then_some(value)
    };
    let (claim, revision, wanted) = (plain(l0)?, plain(l2)?, plain(l4)?);
    let prefix = plain(l5)?;
    let calls = of("invocation_expression");
    let (on, _, arguments) = calls
        .into_iter()
        .filter_map(|c| block.call(c))
        .find(|(_, method, _)| *method == "AnyAsync")?;
    let [asked, _] = arguments[..] else {
        return None;
    };
    let compared = asked.child_by_field_name("body")?;
    let property = compared.child_by_field_name("left")?;
    let parameter = property.child_by_field_name("expression")?;
    let (set, key) = (name(on), name(property));
    let service = of("generic_name")
        .into_iter()
        .find(|g| block.text(*g).starts_with("GetRequiredService<"))?;
    let kind = block
        .text(service)
        .strip_prefix("GetRequiredService<")?
        .strip_suffix('>')?;
    let simple = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    if ![context, set, key, kind].iter().all(|s| simple(s)) {
        return None;
    }
    let length = prefix.len().to_string();
    // The placeholders start with a mark no name of the source may have.
    if block.text(body).contains("Z0") {
        return None;
    }
    let names = [
        ("Z0CTX", context),
        ("Z0ID", name(identity)),
        ("Z0SUB", name(subject)),
        ("Z0DB", name(store)),
        ("Z0NUM", name(number)),
        ("Z0X", block.text(parameter)),
        ("Z0TYPE", kind),
        ("Z0SET", set),
        ("Z0KEY", key),
        ("Z0LEN", length.as_str()),
        ("Z0L0", block.text(l0)),
        ("Z0L2", block.text(l2)),
        ("Z0L4", block.text(l4)),
        ("Z0L5", block.text(l5)),
        ("Z0L6", block.text(l6)),
        ("Z0L7", block.text(l7)),
    ];
    is_shape(body, block.code, SHAPE, &names).then(|| Validated {
        subject: claim,
        prefix,
        revision,
        wanted,
        context: kind.to_owned(),
        set: set.to_owned(),
        key: key.to_owned(),
    })
}

/// `services.Configure<T>(o => { o.Name = value; .. })` for the token writer,
/// where `T` only keeps what it is given: how often it names each local.
pub(super) fn keeps<'a>(
    block: &Block<'_, 'a>,
    statement: Node<'_>,
    project: &[&str],
) -> Vec<&'a str> {
    let text = block.text(statement);
    let found = (|| {
        let call = statement.named_child(0)?;
        let (on, _, arguments) = block.call(call)?;
        let function = call.child_by_field_name("function")?;
        let generic = block.field(function, "name");
        let kind = generic.strip_prefix("Configure<")?.strip_suffix('>')?;
        let [lambda] = arguments[..] else { return None };
        let (parameter, body) = block.lambda(lambda)?;
        matches!(block.text(on), "services" | "builder.Services").then_some(())?;
        let mut kept = Vec::new();
        for line in named_children(body) {
            let assigned = line.named_child(0)?;
            let right = assigned.child_by_field_name("right")?;
            let member = block
                .field(assigned, "left")
                .strip_prefix(parameter)?
                .strip_prefix('.')?;
            let plain = matches!(right.kind(), "identifier" | "string_literal");
            (assigned.kind() == "assignment_expression" && plain).then_some(())?;
            if member == "SigningCredentials" {
                stores(kind, project).then_some(())?;
                kept.push(block.text(right));
            }
        }
        Some(kept)
    })();
    match found {
        Some(kept) if text.contains("Configure<") => kept,
        _ => Vec::new(),
    }
}

/// Whether the one class `kind` has `SigningCredentials` as an auto-property.
fn stores(kind: &str, project: &[&str]) -> bool {
    let mut classes = 0;
    let mut plain = false;
    for text in project.iter().filter(|t| t.contains(kind)) {
        let Some(tree) = syntax::parse(text) else {
            return false;
        };
        for class in walk(tree.root_node()) {
            let named = class
                .child_by_field_name("name")
                .and_then(|n| text.get(n.byte_range()));
            if class.kind() != "class_declaration" || named != Some(kind) {
                continue;
            }
            classes += 1;
            plain = walk(class)
                .into_iter()
                .filter(|p| p.kind() == "property_declaration")
                .map(|p| syntax::canonical(p, text))
                .any(|p| {
                    let kind = "public SigningCredentials";
                    ["?SigningCredentials", " SigningCredentials"]
                        .iter()
                        .any(|name| p == format!("{kind}{name}{{get;set;}}"))
                });
        }
    }
    classes == 1 && plain
}

#[cfg(test)]
mod tests {
    use super::untaken;

    fn declares(method: &str) -> String {
        format!("public static class X {{ {method} }}\n")
    }

    /// Security review M1: an extension of a framework name is one however
    /// its `this` is written, and the check of the user stays closed.
    #[test]
    fn an_extension_is_one_however_its_this_is_written() {
        for parameter in [
            "this IQueryable<Person> q",
            "this\nIQueryable<Person> q",
            "this\tIQueryable<Person> q",
            "this/**/IQueryable<Person> q",
            "/**/this IQueryable<Person> q",
            "[NotNull] this IQueryable<Person> q",
            "ref this Person q",
        ] {
            let text = declares(&format!(
                "public static Task<bool> AnyAsync({parameter}) => Task.FromResult(false);"
            ));
            assert!(!untaken(&[&text]), "{parameter}");
        }
        let escaped = declares("public static int @Count(this Person p) => 0;");
        assert!(!untaken(&[&escaped]), "@Count");
        let block = declares(
            "extension(IQueryable<Person> q) { public Task<bool> AnyAsync() => Task.FromResult(false); }",
        );
        assert!(!untaken(&[&block]), "extension block");
        // A method of that name that extends nothing takes no name.
        let own = declares("public static Task<bool> AnyAsync(IQueryable<Person> q) => null;");
        assert!(untaken(&[&own]));
    }
}
