//! The one `SaveChangesAsync` override that is converted (row 2920): it calls
//! the base and answers a known unique index with the project's own error.
//! Anything that differs from this shape by one token is not it.

use conv_core::model::SourceFile;
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Tree};

use super::read::{all, children, text};
use crate::csharp::syntax;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Conflict {
    /// The names looked for, in order: the first one found is the field.
    pub fields: Vec<String>,
    /// What stands before a name in the database's message.
    pub prefixes: Vec<String>,
    pub exception: String,
    /// The `HttpStatusCode` member.
    pub status: String,
    pub message: String,
}

/// The override, one `||` test of the lambda replaced by `__tests`.
const SHAPE: &str = "class C { public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default) { \
    try { return await base.SaveChangesAsync(cancellationToken); } \
    catch (DbUpdateException exception) when (exception.InnerException is \
        SqliteException { SqliteExtendedErrorCode: 2067 or 1555 } or SqlException { Number: 2601 or 2627 }) \
    { var detail = exception.InnerException.Message; \
      var field = __list.FirstOrDefault(name => __tests); \
      if (field == null) { throw; } \
      throw new __exception(HttpStatusCode.__status, field.ToLowerInvariant(), __class.__constant); } } }";

/// One test: the message names what stands before a field, then the field.
const TEST: &str = "detail.Contains(__text, StringComparison.Ordinal);";

/// The override of `context`, if it is that shape.
pub(super) fn of(context: &str, sources: &[&SourceFile]) -> Option<Conflict> {
    let trees: Vec<(&str, Tree)> = sources
        .iter()
        .filter_map(|f| Some((f.text.as_str(), syntax::parse(&f.text)?)))
        .collect();
    let (source, class, method) = trees.iter().find_map(|(source, tree)| {
        classes(tree, source, context)
            .into_iter()
            .find_map(|class| {
                members(class, "method_declaration")
                    .into_iter()
                    .find(|m| named(*m, source) == "SaveChangesAsync" && !m.has_error())
                    .map(|m| (*source, class, m))
            })
    })?;
    let lambdas: Vec<Node<'_>> = all(method)
        .into_iter()
        .filter(|n| n.kind() == "lambda_expression")
        .collect();
    let [lambda] = lambdas[..] else { return None };
    let tests = lambda.child_by_field_name("body")?;
    // The method with its tests as one name.
    let as_code = |token: &str| (token.to_owned(), 0);
    let mut code: Vec<(String, usize)> = ["class", "C", "{"].map(as_code).to_vec();
    let mut inside = false;
    for (token, line) in syntax::tokens(method, source) {
        let at = token.as_ptr() as usize - source.as_ptr() as usize;
        if !tests.byte_range().contains(&at) {
            code.push((token.to_owned(), line));
        } else if !inside {
            code.push(("__tests".to_owned(), line));
            inside = true;
        }
    }
    code.push(as_code("}"));
    let found = syntax::shaped(&code, SHAPE)?;
    let part = |name: &str| found.get(name).map(|(value, _)| value.as_str());
    let (list, exception, status) = (part("__list")?, part("__exception")?, part("__status")?);
    let mut either = Vec::new();
    let mut work = vec![tests];
    while let Some(node) = work.pop() {
        if node.kind() == "binary_expression" && syntax::operator_token(node) == "||" {
            work.push(node.child_by_field_name("right")?);
            work.push(node.child_by_field_name("left")?);
        } else {
            either.push(node);
        }
    }
    let prefixes = either
        .into_iter()
        .map(|test| {
            let mut code: Vec<(String, usize)> = syntax::tokens(test, source)
                .into_iter()
                .map(|(t, line)| (t.to_owned(), line))
                .collect();
            code.push((";".to_owned(), 0));
            syntax::shaped(&code, TEST)?
                .remove("__text")?
                .0
                .strip_prefix("$\"")?
                .strip_suffix("{name}\"")
                .filter(|p| {
                    p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_.".contains(c))
                })
                .map(str::to_owned)
        })
        .collect::<Option<Vec<_>>>()?;
    // The list is declared once, used here and nowhere else in the file.
    let used: usize = syntax::tokens(tree_of(class), source)
        .iter()
        .map(|(t, _)| t.matches(list).count())
        .sum();
    (word(list) && word(exception) && word(status) && used == 2).then_some(())?;
    Some(Conflict {
        fields: listed(class, source, list)?,
        prefixes,
        exception: exception.to_owned(),
        status: status.to_owned(),
        message: constant(part("__class")?, part("__constant")?, &trees)?,
    })
}

fn tree_of(mut node: Node<'_>) -> Node<'_> {
    while let Some(up) = node.parent() {
        node = up;
    }
    node
}

fn named(node: Node<'_>, source: &str) -> String {
    node.child_by_field_name("name")
        .map_or_else(String::new, |n| syntax::bare(text(n, source)))
}

fn classes<'t>(tree: &'t Tree, source: &str, name: &str) -> Vec<Node<'t>> {
    all(tree.root_node())
        .into_iter()
        .filter(|n| n.kind() == "class_declaration" && named(*n, source) == name)
        .collect()
}

fn members<'t>(class: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    class
        .child_by_field_name("body")
        .map(children)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.kind() == kind)
        .collect()
}

/// The declarator `name` of a field of the class, and the field.
fn field<'t>(class: Node<'t>, source: &str, name: &str) -> Option<(Node<'t>, Node<'t>)> {
    members(class, "field_declaration")
        .into_iter()
        .find_map(|member| {
            all(member)
                .into_iter()
                .find(|n| n.kind() == "variable_declarator" && named(*n, source) == name)
                .map(|one| (member, one))
        })
}

/// The words of `private static readonly string[] name = [..];`.
fn listed(class: Node<'_>, source: &str, name: &str) -> Option<Vec<String>> {
    let (member, _) = field(class, source, name)?;
    let written = syntax::canonical(member, source);
    let inner = written
        .strip_prefix(&format!("private static readonly string[]{name}=["))?
        .strip_suffix("];")?;
    inner
        .split(',')
        .map(|f| {
            f.strip_prefix('"')?
                .strip_suffix('"')
                .filter(|f| word(f))
                .map(str::to_owned)
        })
        .collect()
}

fn word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The text of `Class.NAME`, declared once as a plain literal.
fn constant(class: &str, name: &str, trees: &[(&str, Tree)]) -> Option<String> {
    (word(class) && word(name)).then_some(())?;
    let mut found = Vec::new();
    for (source, tree) in trees {
        for class in classes(tree, source, class) {
            if children(class).iter().any(|c| c.kind() == "base_list") {
                continue;
            }
            if let Some((member, one)) = field(class, source, name) {
                let written = syntax::canonical(member, source);
                let value = children(one).pop()?;
                let plain = value.kind() == "string_literal"
                    && written.contains("const string ")
                    && !text(value, source).contains('\\');
                found.push(plain.then(|| syntax::string_value(value, source)).flatten());
            }
        }
    }
    match found.as_slice() {
        [Some(value)] if !value.contains('"') => Some(value.clone()),
        _ => None,
    }
}
