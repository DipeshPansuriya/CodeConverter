//! Fluent configuration (`OnModelCreating`, `IEntityTypeConfiguration<T>`)
//! read as chains of calls: `root.A(..).B<T>(..)`.

use tree_sitter::Node;

use super::read::{all, children, short_type, string_of, text};
use crate::csharp::syntax;

#[derive(Debug, Clone)]
pub(super) struct Call<'t> {
    pub name: String,
    pub generics: Vec<String>,
    pub args: Vec<Node<'t>>,
}

/// The receiver a chain starts from, and its calls in the order they run.
pub(super) fn chain<'t>(node: Node<'t>, source: &str) -> Option<(String, Vec<Call<'t>>)> {
    let mut calls = Vec::new();
    let mut at = node;
    while at.kind() == "invocation_expression" {
        let function = at.child_by_field_name("function")?;
        let arguments = at.child_by_field_name("arguments")?;
        let args = children(arguments)
            .into_iter()
            .filter_map(|a| children(a).pop())
            .collect();
        let (receiver, name) = match function.kind() {
            "member_access_expression" => (
                function.child_by_field_name("expression")?,
                function.child_by_field_name("name")?,
            ),
            // `navigation?.SetPropertyAccessMode(..)` and plain calls.
            _ => return None,
        };
        let full = text(name, source);
        let (head, generics) = match full.split_once('<') {
            Some((head, rest)) => (
                head,
                rest.trim_end_matches('>')
                    .split(',')
                    .map(short_type)
                    .collect(),
            ),
            None => (full, Vec::new()),
        };
        calls.push(Call {
            name: head.to_owned(),
            generics,
            args,
        });
        at = receiver;
    }
    calls.reverse();
    Some((text(at, source).to_owned(), calls))
}

/// The expression statements of a lambda or block body. Anything else is
/// returned as the second list, for the caller to doubt.
pub(super) fn statements(body: Node<'_>) -> (Vec<Node<'_>>, Vec<Node<'_>>) {
    let mut good = Vec::new();
    let mut other = Vec::new();
    match body.kind() {
        "block" => {
            for statement in children(body) {
                match statement.kind() {
                    "expression_statement" => good.extend(children(statement).into_iter().next()),
                    _ => other.push(statement),
                }
            }
        }
        "arrow_expression_clause" => good.extend(children(body).into_iter().next()),
        _ => good.push(body),
    }
    (good, other)
}

/// `b => ...`: the parameter's name and the body.
pub(super) fn lambda<'t>(node: Node<'t>, source: &str) -> Option<(String, Node<'t>)> {
    if node.kind() != "lambda_expression" {
        return None;
    }
    let body = node.child_by_field_name("body")?;
    let head = source.get(node.start_byte()..body.start_byte())?;
    let name = head
        .split("=>")
        .next()?
        .trim()
        .trim_matches(['(', ')'])
        .rsplit(' ')
        .next()?;
    Some((name.to_owned(), body))
}

/// The property names of `x => x.A`, `x => new { x.A, x.B }`, `"A", "B"` or `nameof(A)`.
pub(super) fn names(args: &[Node<'_>], source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match lambda(*arg, source) {
            Some((parameter, body)) => {
                for node in all(*arg) {
                    if node.kind() == "member_access_expression"
                        && node.start_byte() >= body.start_byte()
                        && node
                            .child_by_field_name("expression")
                            .is_some_and(|e| text(e, source) == parameter)
                        && let Some(name) = node.child_by_field_name("name")
                    {
                        out.push(syntax::bare(text(name, source)));
                    }
                }
            }
            None => out.extend(string_of(*arg, source)),
        }
    }
    out
}
