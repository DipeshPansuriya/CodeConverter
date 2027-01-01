//! A project's extension method on a `DbSet` or an `IQueryable` whose body is
//! a query chain known here (row 2919): the queries read its steps in place.
//! Only steps that take no value are known.

use std::collections::BTreeMap;

use tree_sitter::Node;

use super::query::{Chain, Changer};
use super::read::{Code, children, text};
use crate::csharp::syntax;

/// The chains of the project. A name that two extension methods have is left
/// out: the compiler picks by types this tool does not compare.
pub(super) fn of(code: &Code<'_>) -> Vec<Chain> {
    let mut found: BTreeMap<String, Vec<Option<Chain>>> = BTreeMap::new();
    for (file, tree) in &code.files {
        let mut work = vec![tree.root_node()];
        while let Some(node) = work.pop() {
            work.extend(children(node));
            if node.kind() != "method_declaration" {
                continue;
            }
            let Some(name) = node.child_by_field_name("name") else {
                continue;
            };
            let Some(parameters) = node.child_by_field_name("parameters") else {
                continue;
            };
            let parameters = children(parameters);
            let Some(first) = parameters.first() else {
                continue;
            };
            if !syntax::takes_this(*first, &file.text) {
                continue;
            }
            let name = syntax::bare(text(name, &file.text));
            let chain = (parameters.len() == 1)
                .then(|| chain(node, *first, &name, &file.text))
                .flatten();
            found.entry(name).or_default().push(chain);
        }
    }
    found
        .into_values()
        .filter_map(|mut all| match all.len() {
            1 => all.pop().flatten(),
            _ => None,
        })
        .collect()
}

fn chain(method: Node<'_>, receiver: Node<'_>, name: &str, source: &str) -> Option<Chain> {
    // `this` and nothing else before the type.
    let modifiers = children(receiver)
        .iter()
        .filter(|c| c.kind() == "modifier")
        .count();
    (modifiers == 1).then_some(())?;
    let parameter = text(receiver.child_by_field_name("name")?, source);
    let written = text(receiver.child_by_field_name("type")?, source);
    let (holder, element) = written.strip_suffix('>')?.split_once('<')?;
    let set_only = match holder {
        "DbSet" => true,
        "IQueryable" => false,
        _ => return None,
    };
    method
        .child_by_field_name("type_parameters")
        .is_none()
        .then_some(())?;
    // It gives the query on, of the same element.
    let returns = method.child_by_field_name("returns")?;
    (text(returns, source) == format!("IQueryable<{element}>")).then_some(())?;
    let body = method.child_by_field_name("body")?;
    let value = match body.kind() {
        "arrow_expression_clause" => *children(body).first()?,
        "block" => match children(body).as_slice() {
            [only] if only.kind() == "return_statement" => *children(*only).first()?,
            _ => return None,
        },
        _ => return None,
    };
    let mut steps = Vec::new();
    let mut node = value;
    while node.kind() == "invocation_expression" {
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let step = text(function.child_by_field_name("name")?, source);
        let arguments = children(node.child_by_field_name("arguments")?);
        let property = match (step, arguments.as_slice()) {
            ("AsNoTracking", []) => None,
            (
                "Include" | "ThenInclude" | "OrderBy" | "OrderByDescending" | "ThenBy"
                | "ThenByDescending",
                [only],
            ) => Some(member_of(*children(*only).first()?, source)?),
            _ => return None,
        };
        steps.push((step.to_owned(), property));
        node = function.child_by_field_name("expression")?;
    }
    (text(node, source) == parameter).then_some(())?;
    steps.reverse();
    Some(Chain {
        name: name.to_owned(),
        element: element.trim().to_owned(),
        set_only,
        steps,
    })
}

/// `static void M(this IEnumerable<E> list, ..) { foreach (var x in list) {
/// x.Member = ..; } }`: a method that changes the objects of the list given to
/// it. A name two extension methods have is left out.
pub(super) fn changers(code: &Code<'_>) -> Vec<Changer> {
    let mut found: BTreeMap<String, Vec<Option<Changer>>> = BTreeMap::new();
    for (file, tree) in &code.files {
        let mut work = vec![tree.root_node()];
        while let Some(node) = work.pop() {
            work.extend(children(node));
            if node.kind() != "method_declaration" {
                continue;
            }
            let Some(name) = node.child_by_field_name("name") else {
                continue;
            };
            let name = syntax::bare(text(name, &file.text));
            let parameters = node.child_by_field_name("parameters").map(children);
            let extension = parameters
                .as_ref()
                .and_then(|p| p.first())
                .is_some_and(|first| syntax::takes_this(*first, &file.text));
            if !extension {
                continue;
            }
            found
                .entry(name.clone())
                .or_default()
                .push(changer(node, &name, &file.text));
        }
    }
    found
        .into_values()
        .filter_map(|mut all| match all.len() {
            1 => all.pop().flatten(),
            _ => None,
        })
        .collect()
}

fn changer(method: Node<'_>, name: &str, source: &str) -> Option<Changer> {
    let parameters = children(method.child_by_field_name("parameters")?);
    let first = *parameters.first()?;
    let written = text(first.child_by_field_name("type")?, source);
    let (holder, element) = written.strip_suffix('>')?.split_once('<')?;
    matches!(holder, "IEnumerable" | "List" | "IList" | "ICollection").then_some(())?;
    let list = text(first.child_by_field_name("name")?, source);
    (text(method.child_by_field_name("returns")?, source) == "void").then_some(())?;
    method
        .child_by_field_name("type_parameters")
        .is_none()
        .then_some(())?;
    let [only] = children(method.child_by_field_name("body")?)[..] else {
        return None;
    };
    (only.kind() == "foreach_statement").then_some(())?;
    (text(only.child_by_field_name("right")?, source) == list).then_some(())?;
    let item = text(only.child_by_field_name("left")?, source);
    let inside = only.child_by_field_name("body")?;
    (inside.kind() == "block").then_some(())?;
    for statement in children(inside) {
        (statement.kind() == "expression_statement").then_some(())?;
        let set = *children(statement).first()?;
        (set.kind() == "assignment_expression").then_some(())?;
        let left = set.child_by_field_name("left")?;
        (left.kind() == "member_access_expression").then_some(())?;
        (text(left.child_by_field_name("expression")?, source) == item).then_some(())?;
        // The list itself is not read again while its objects change.
        let right = text(set.child_by_field_name("right")?, source);
        (!right
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == list))
        .then_some(())?;
    }
    let mut owner = method.parent();
    while owner.is_some_and(|n| n.kind() != "class_declaration") {
        owner = owner.and_then(|n| n.parent());
    }
    Some(Changer {
        class: text(owner?.child_by_field_name("name")?, source).to_owned(),
        name: name.to_owned(),
        element: element.to_owned(),
        values: parameters.len() - 1,
    })
}

/// `Name` of `x => x.Name`.
pub(super) fn member_of(lambda: Node<'_>, source: &str) -> Option<String> {
    (lambda.kind() == "lambda_expression").then_some(())?;
    let written = text(lambda, source);
    let (of, body) = written.split_once("=>")?;
    let of = of
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    let name = body.trim().strip_prefix(of)?.strip_prefix('.')?;
    name.chars()
        .all(|c| c.is_alphanumeric() || c == '_')
        .then(|| name.to_owned())
}
