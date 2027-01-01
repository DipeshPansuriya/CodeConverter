//! The hang-up rule (row 2983): ASP.NET cancels the request's token when the
//! caller goes away, and only code that was given the token stops. A request
//! ends with its caller when the action takes the token and every step from it
//! is given it; anything else runs to its end.

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::AROUND;
use super::world::{Member, World, all, child, has_modifier, kids, text};

impl<'t> World<'t> {
    /// Whether `member` gives its own token to every step it takes.
    pub(super) fn keeps_token(
        &self,
        member: Member<'t>,
        seen: &mut BTreeSet<(usize, usize)>,
    ) -> bool {
        let file = self.types[member.owner].file;
        let node = member.node;
        if !seen.insert((file, node.start_byte())) {
            return true;
        }
        let tokens: Vec<&str> = child(node, "parameter_list")
            .map(kids)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                p.child_by_field_name("type")
                    .is_some_and(|t| text(self, file, t).ends_with("CancellationToken"))
            })
            .filter_map(|p| p.child_by_field_name("name"))
            .map(|n| text(self, file, n))
            .collect();
        let [token] = tokens[..] else { return false };
        let body = node
            .child_by_field_name("body")
            .or_else(|| child(node, "arrow_expression_clause"));
        let Some(body) = body else { return false };
        let given = |call: Node<'_>| {
            call.child_by_field_name("arguments")
                .map(kids)
                .unwrap_or_default()
                .iter()
                .filter_map(|a| kids(*a).last().copied())
                .any(|v| v.kind() == "identifier" && text(self, file, v) == token)
        };
        let mut calls = Vec::new();
        for n in all(body) {
            match n.kind() {
                "assignment_expression"
                    if n.child_by_field_name("left")
                        .is_some_and(|l| text(self, file, l) == token) =>
                {
                    return false;
                }
                // `await foreach` and `await using` are not followed.
                "foreach_statement" | "using_statement" | "local_declaration_statement"
                    if kids(n).iter().any(|c| text(self, file, *c) == "await") =>
                {
                    return false;
                }
                "await_expression" if !cleans_up(n, body) => {
                    let Some(mut awaited) = kids(n).last().copied() else {
                        return false;
                    };
                    if awaited.kind() == "invocation_expression"
                        && let Some(f) = awaited.child_by_field_name("function")
                        && f.child_by_field_name("name")
                            .is_some_and(|x| text(self, file, x) == "ConfigureAwait")
                        && let Some(inner) = f.child_by_field_name("expression")
                    {
                        awaited = inner;
                    }
                    if awaited.kind() != "invocation_expression" || !given(awaited) {
                        return false;
                    }
                }
                "invocation_expression" if given(n) => calls.push(n),
                _ => {}
            }
        }
        // A task handed back without `await` must have been given it too.
        let returns = node.child_by_field_name("returns");
        let task = returns.is_some_and(|r| text(self, file, r).contains("Task"));
        if task && !has_modifier(self, file, node, "async") {
            let mut handed: Vec<Node<'t>> = all(body)
                .into_iter()
                .filter(|n| n.kind() == "return_statement")
                .filter_map(|n| kids(n).first().copied())
                .collect();
            if body.kind() == "arrow_expression_clause" {
                handed.extend(kids(body).first().copied());
            }
            let all_given = handed
                .iter()
                .all(|v| v.kind() == "invocation_expression" && given(*v));
            if handed.is_empty() || !all_given {
                return false;
            }
        }
        !calls.is_empty()
            && calls
                .into_iter()
                .all(|c| self.keeps_on(member.owner, c, seen))
    }

    /// What a call that is given the token runs in the project.
    fn keeps_on(&self, owner: usize, call: Node<'t>, seen: &mut BTreeSet<(usize, usize)>) -> bool {
        let file = self.types[owner].file;
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        let name = function.child_by_field_name("name").unwrap_or(function);
        let name = text(self, file, name);
        let name = name.split('<').next().unwrap_or(name);
        let targets: Vec<Member<'t>> = match name {
            "Publish" | "CreateStream" => return false,
            "Send" => {
                let value = call
                    .child_by_field_name("arguments")
                    .and_then(|a| kids(a).first().copied())
                    .and_then(|a| kids(a).last().copied());
                let handler = value
                    .and_then(|v| self.request_of(owner, v))
                    .and_then(|request| self.handler_of(request));
                let Some(handler) = handler else { return false };
                let handle: Vec<Member<'t>> = self
                    .methods
                    .get("Handle")
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|m| m.owner == handler)
                    .collect();
                if handle.len() != 1 {
                    return false;
                }
                handle
            }
            _ => self
                .methods
                .get(name)
                .into_iter()
                .flatten()
                .copied()
                // Without a token of its own it is not the one called.
                .filter(|m| {
                    child(m.node, "parameter_list").is_some_and(|p| {
                        text(self, self.types[m.owner].file, p).contains("CancellationToken")
                    })
                })
                // A declaration without code: what implements it is listed too.
                .filter(|m| {
                    m.node.child_by_field_name("body").is_some()
                        || child(m.node, "arrow_expression_clause").is_some()
                })
                .collect(),
        };
        targets.into_iter().all(|m| self.keeps_token(m, seen))
    }

    /// The whole way of an action: its own code and the behaviours around
    /// what it sends.
    pub(super) fn ends_with_caller(&self, action: Member<'t>) -> bool {
        let mut seen = BTreeSet::new();
        self.keeps_token(action, &mut seen)
            && self
                .methods
                .get("Handle")
                .into_iter()
                .flatten()
                .copied()
                .filter(|m| self.based_on(m.owner, AROUND))
                .all(|m| self.keeps_token(m, &mut seen))
    }
}

/// In a `catch` or `finally`: what runs once the request has already failed or
/// ended.
fn cleans_up(node: Node<'_>, body: Node<'_>) -> bool {
    let mut at = node.parent();
    while let Some(up) = at.filter(|u| *u != body) {
        if matches!(up.kind(), "catch_clause" | "finally_clause") {
            return true;
        }
        at = up.parent();
    }
    false
}
