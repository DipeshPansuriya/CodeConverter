//! Whether every handler of a context runs inside one database transaction
//! (row 2920, DECISIONS 24): a Mediator pipeline behaviour, registered for all
//! requests, that begins it before the handler. Read by its whole shape.

use conv_core::model::SourceFile;
use tree_sitter::{Node, Tree};

use super::read::{all, children, text};
use crate::csharp::syntax;

/// The body of `Handle`. A request of the marked kind passes without one.
const HANDLE: &str = "{ if (request is __marker) { return await next(request, cancellationToken); } \
    TResponse? result; \
    try { await context.BeginTransactionAsync(cancellationToken); \
        result = await next(request, cancellationToken); \
        await context.CommitTransactionAsync(cancellationToken); } \
    catch (Exception) { await context.RollbackTransactionAsync(); throw; } \
    return result; }";

/// The context's own begin.
const BEGIN: &str = "{ if (_currentTransaction != null) { return; } \
    if (Database.IsRelational()) { _currentTransaction = await Database.BeginTransactionAsync( \
        Database.IsSqlite() ? IsolationLevel.Serializable : IsolationLevel.ReadCommitted, \
        cancellationToken); } }";

/// A trigger or an interceptor sees the order rows are written in.
const WATCHES: &[&str] = &["hastrigger", "create trigger", "interceptor"];

/// Whether a request that is no marked one is handled inside a transaction of
/// `context`, and nothing of the project watches the order of its writes.
pub(super) fn wraps(context: &str, sources: &[&SourceFile]) -> bool {
    let watched = sources.iter().any(|f| {
        let lower = f.text.to_ascii_lowercase();
        WATCHES.iter().any(|w| lower.contains(w))
    });
    let trees: Vec<(&str, Tree)> = sources
        .iter()
        .filter_map(|f| Some((f.text.as_str(), syntax::parse(&f.text)?)))
        .collect();
    !watched && begins(context, &trees) && behaviours(context, &trees).len() == 1
}

fn named(node: Node<'_>, source: &str) -> String {
    node.child_by_field_name("name")
        .map_or_else(String::new, |n| syntax::bare(text(n, source)))
}

fn method<'t>(class: Node<'t>, source: &str, name: &str) -> Option<Node<'t>> {
    let found: Vec<Node<'t>> = class
        .child_by_field_name("body")
        .map(children)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.kind() == "method_declaration" && named(*m, source) == name)
        .collect();
    match found[..] {
        [one] => one.child_by_field_name("body"),
        _ => None,
    }
}

/// Whether the block is the shape, `__marker` standing for any one token.
fn same(block: Node<'_>, source: &str, shape: &str) -> bool {
    let code: Vec<(String, usize)> = syntax::tokens(block, source)
        .into_iter()
        .map(|(t, line)| (t.to_owned(), line))
        .collect();
    syntax::shaped(&code, shape)
        .is_some_and(|found| found.values().all(|(marker, _)| marker != "IRequest"))
}

fn classes<'t>(trees: &'t [(&'t str, Tree)]) -> impl Iterator<Item = (&'t str, Node<'t>)> {
    trees.iter().flat_map(|(source, tree)| {
        all(tree.root_node())
            .into_iter()
            .filter(|n| n.kind() == "class_declaration")
            .map(|n| (*source, n))
    })
}

fn begins(context: &str, trees: &[(&str, Tree)]) -> bool {
    let found: Vec<bool> = classes(trees)
        .filter(|(source, class)| named(*class, source) == context)
        .filter_map(|(source, class)| {
            method(class, source, "BeginTransactionAsync").map(|b| same(b, source, BEGIN))
        })
        .collect();
    found == [true]
}

/// The registered behaviours that open the transaction of `context`.
fn behaviours(context: &str, trees: &[(&str, Tree)]) -> Vec<String> {
    classes(trees)
        .filter(|(source, class)| {
            let written = syntax::canonical(*class, source);
            let head = written.split('{').next().unwrap_or_default();
            head.contains(":IPipelineBehavior<TRequest,TResponse>")
                && head.contains(&format!("({context} context"))
                && method(*class, source, "Handle").is_some_and(|b| same(b, source, HANDLE))
        })
        .map(|(source, class)| named(class, source))
        .filter(|name| registered(name, trees))
        .collect()
}

/// `x.AddScoped(typeof(IPipelineBehavior<,>), typeof(name<,>));`, or `name` in
/// the one list of behaviours that `AddMediator` is given, that no condition or
/// loop stands around.
fn registered(name: &str, trees: &[(&str, Tree)]) -> bool {
    let calls = ["AddScoped", "AddTransient"]
        .map(|add| format!(".{add}(typeof(IPipelineBehavior<,>),typeof({name}<,>));"));
    trees.iter().any(|(source, tree)| {
        all(tree.root_node())
            .into_iter()
            .filter(|n| n.kind() == "expression_statement")
            .any(|statement| {
                let written = syntax::canonical(statement, source);
                calls.iter().any(|c| written.ends_with(c.as_str())) && unconditional(statement)
            })
    }) || listed(name, trees)
}

fn unconditional(statement: Node<'_>) -> bool {
    statement.parent().is_some_and(|up| {
        up.kind() == "global_statement"
            || up.kind() == "block"
                && up.parent().is_some_and(|m| {
                    matches!(m.kind(), "method_declaration" | "local_function_statement")
                })
    })
}

/// `x.AddMediator(o => { o.PipelineBehaviors = [typeof(name<,>)]; });` where
/// the project names the list nowhere else.
fn listed(name: &str, trees: &[(&str, Tree)]) -> bool {
    let named: usize = trees
        .iter()
        .map(|(source, _)| source.matches("PipelineBehaviors").count())
        .sum();
    let item = format!("typeof({name}<,>)");
    named == 1
        && trees.iter().any(|(source, tree)| {
            all(tree.root_node())
                .into_iter()
                .filter(|n| n.kind() == "assignment_expression")
                .any(|node| {
                    let written = syntax::canonical(node, source);
                    let Some((left, list)) = written.split_once("=[") else {
                        return false;
                    };
                    left.ends_with(".PipelineBehaviors")
                        && list
                            .trim_end_matches(']')
                            .split_inclusive("<,>)")
                            .any(|one| one.trim_start_matches(',') == item)
                        && given_to_mediator(node, source)
                })
        })
}

fn up<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    node.parent().filter(|p| p.kind() == kind)
}

/// Whether the assignment is a statement of the lambda of an `AddMediator` call
/// that always runs.
fn given_to_mediator(node: Node<'_>, source: &str) -> bool {
    let call = up(node, "expression_statement")
        .and_then(|n| up(n, "block"))
        .and_then(|n| up(n, "lambda_expression"))
        .and_then(|n| up(n, "argument"))
        .and_then(|n| up(n, "argument_list"))
        .and_then(|n| up(n, "invocation_expression"));
    call.is_some_and(|call| {
        call.child_by_field_name("function")
            .is_some_and(|f| syntax::canonical(f, source).ends_with(".AddMediator"))
            && up(call, "expression_statement").is_some_and(unconditional)
    })
}

/// The members the declarations of `class` ask of an object, as `x.Label` in a
/// computed property does. A pattern counts as asking for everything (`*`).
pub(super) fn asked(class: &str, sources: &[&SourceFile]) -> Vec<String> {
    let mut found = Vec::new();
    for source in sources {
        let Some(tree) = syntax::parse(&source.text) else {
            continue;
        };
        let declared = all(tree.root_node()).into_iter().filter(|n| {
            matches!(n.kind(), "class_declaration" | "record_declaration")
                && named(*n, &source.text) == class
        });
        for node in declared.flat_map(all) {
            match node.kind() {
                "member_access_expression" | "member_binding_expression" => {
                    found.push(named(node, &source.text));
                }
                "subpattern" => found.push("*".to_owned()),
                _ => {}
            }
        }
    }
    found.sort();
    found.dedup();
    found
}
