//! What one C# function does, for the statement account and the drift check of
//! `conv_core::account`: its statements, what their lines must hold, and which
//! C# construct allows which behaviour in the Rust. This table is C#'s; the
//! check is not.

use conv_core::account::{Account, Checks, Drift, Facts, Need, Order, Shows, Statement};
use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::items::File;
use crate::csharp::{index, syntax};
use crate::rustgen::ident;

/// What the project knows about a name: the output name of a method that the
/// source calls as `name(..)`, `this.name(..)` or `Type.name(..)` (the second
/// argument is `Type`).
pub(super) type Own<'a> = dyn Fn(&str, Option<&str>) -> Option<String> + 'a;

pub(super) fn facts(function: Node<'_>, source: &str, own: &Own<'_>) -> Facts {
    let text = |node: Node<'_>| source.get(node.byte_range()).unwrap_or("");
    let mut facts = Facts {
        known: true,
        ..Facts::default()
    };
    for node in below(function, |_| true) {
        if can_fail(node, source) {
            allow(&mut facts, Drift::AddedError, 1);
        }
        match node.kind() {
            "invocation_expression" => {
                let (name, receiver) = callee(node, source);
                for &kind in allowed_by(name) {
                    allow(&mut facts, kind, 1);
                }
                if receiver == Some("Convert") {
                    allow(&mut facts, Drift::Cast, 1);
                }
                if name == "ToString" && number_format(node, source) {
                    allow(&mut facts, Drift::Rounding, 1);
                }
                let helper = matches!(receiver, None | Some("Results" | "TypedResults"));
                if helper && own(name, None).is_none() {
                    facts.statuses.extend(answered(node, name, source));
                }
            }
            // A comparison that ignores case folds both of its sides.
            "identifier" if text(node).ends_with("IgnoreCase") => {
                allow(&mut facts, Drift::CaseFold, 2);
            }
            "identifier" => match text(node) {
                "SortedDictionary" | "SortedList" => allow(&mut facts, Drift::Sort, 1),
                "SortedSet" => {
                    allow(&mut facts, Drift::Sort, 1);
                    allow(&mut facts, Drift::Dedup, 1);
                }
                "HashSet" => allow(&mut facts, Drift::Dedup, 1),
                _ => {}
            },
            "member_access_expression" => {
                let of = node.child_by_field_name("expression").map_or("", text);
                let name = node.child_by_field_name("name").map_or("", text);
                // `len()` is a `usize`, and these are `int`.
                if matches!(name, "Count" | "Length") {
                    allow(&mut facts, Drift::Cast, 1);
                }
                match of {
                    "StatusCodes" => facts.statuses.extend(digits(name)),
                    "HttpStatusCode" => facts.statuses.extend(named_status(name)),
                    _ => {}
                }
            }
            "cast_expression" | "as_expression" => allow(&mut facts, Drift::Cast, 1),
            "binary_expression" if syntax::operator_token(node) == "??" => {
                allow(&mut facts, Drift::NullDefault, 1);
            }
            "assignment_expression" if operator(node, source) == "??=" => {
                allow(&mut facts, Drift::NullDefault, 1);
            }
            "conditional_access_expression" => allow(&mut facts, Drift::NullDefault, 1),
            "catch_clause" => allow(&mut facts, Drift::SwallowedError, 1),
            "interpolation_format_clause" => allow(&mut facts, Drift::Rounding, 1),
            "throw_statement" | "throw_expression" => facts.throws = true,
            _ => {}
        }
    }
    facts.checks = checks(function, source);
    let body = function
        .child_by_field_name("body")
        .or_else(|| (function.kind() == "arrow_expression_clause").then_some(function));
    let locals = locals(function, source);
    facts.statements = body
        .map(index::statements)
        .unwrap_or_default()
        .into_iter()
        .map(|node| statement(node, source, own, &locals))
        .collect();
    facts
}

/// The tests the function makes, for a body that makes a weaker one.
pub(super) fn checks(function: Node<'_>, source: &str) -> Checks {
    let text = |node: Node<'_>| source.get(node.byte_range()).unwrap_or("");
    let mut found = Checks::default();
    let (mut single, mut first) = (false, false);
    for node in below(function, |_| true) {
        match node.kind() {
            // As a call, or passed on: `Where(string.IsNullOrEmpty)`.
            "identifier" => match text(node) {
                "IsNullOrWhiteSpace" => found.blank += 1,
                "IsNullOrEmpty" => found.empty += 1,
                "Count" | "Length" | "Empty" => found.size += 1,
                _ => {}
            },
            "element_access_expression" => found.size += 1,
            "string_literal" if syntax::string_value(node, source).as_deref() == Some("") => {
                found.size += 1;
            }
            "null_literal" => {
                let compared = node.parent().is_some_and(|p| match p.kind() {
                    "binary_expression" => matches!(syntax::operator_token(p), "==" | "!="),
                    kind => kind.ends_with("pattern"),
                });
                found.null += u32::from(compared);
            }
            "boolean_literal" => {
                found.turned |= node.parent().is_some_and(|p| {
                    p.kind().ends_with("pattern") || p.kind() == "binary_expression"
                });
            }
            "is_expression" | "is_pattern_expression" | "switch_expression" => found.turned = true,
            "prefix_unary_expression" => found.turned |= text(node).starts_with('!'),
            "binary_expression" => match syntax::operator_token(node) {
                "&&" => found.and = true,
                "||" => found.or = true,
                "!=" | "^" => found.turned = true,
                operator @ ("<" | "<=" | ">" | ">=") => match bound(node, operator, source) {
                    Some(bound) => {
                        found.bounds.insert(bound);
                    }
                    None => found.turned = true,
                },
                _ => {}
            },
            "invocation_expression" => {
                let name = callee(node, source).0;
                let name = name.strip_suffix("Async").unwrap_or(name);
                match name {
                    "Any" | "Exists" => found.any += 1,
                    "All" | "TrueForAll" => found.all += 1,
                    "Contains" | "ContainsKey" => found.contains = true,
                    "Single" | "SingleOrDefault" => single = true,
                    "First" | "FirstOrDefault" | "Find" => first = true,
                    _ => {}
                }
                if matches!(
                    name,
                    "Any"
                        | "Single"
                        | "SingleOrDefault"
                        | "First"
                        | "FirstOrDefault"
                        | "Last"
                        | "LastOrDefault"
                        | "Max"
                        | "Min"
                        | "Average"
                        | "Aggregate"
                        | "ElementAt"
                        | "Dequeue"
                        | "Pop"
                        | "Peek"
                ) {
                    found.size += 1;
                }
            }
            _ => {}
        }
    }
    found.single = single && !first;
    found
}

/// `x < 8`, `8 > x`: the number and the side it is on.
fn bound(comparison: Node<'_>, operator: &str, source: &str) -> Option<(i64, Order)> {
    let number = |field: &str| -> Option<i64> {
        let node = comparison.child_by_field_name(field)?;
        let written = source.get(node.byte_range())?.replace('_', "");
        written.trim_end_matches(['L', 'l', 'u', 'U']).parse().ok()
    };
    let (less, equal) = (operator.starts_with('<'), operator.ends_with('='));
    let (n, less) = match number("right") {
        Some(n) => (n, less),
        None => (number("left")?, !less),
    };
    let order = match (less, equal) {
        (true, false) => Order::Below,
        (true, true) => Order::AtMost,
        (false, false) => Order::Above,
        (false, true) => Order::AtLeast,
    };
    Some((n, order))
}

/// The facts of a function of the file.
pub(super) fn of(file: &File<'_, '_>, owner: &Symbol, function: Node<'_>) -> Facts {
    let project = &file.project;
    facts(function, &file.source.text, &|name, receiver| {
        let class = match receiver {
            None => owner,
            Some(written) => project.find(written, Some(owner))?,
        };
        let method = project
            .members(&class.id)
            .iter()
            .find(|m| m.kind == SymbolKind::Method && m.name == name)?;
        Some(
            project
                .layout
                .placed(&method.id)
                .map_or_else(|| ident(&method.name), |p| p.name.clone()),
        )
    })
}

/// What a body written by rule accounts for. `written` holds the text made for
/// each statement, by its start byte; `whole` is set where all of `lines`
/// comes from the body at once, as for a getter or a constructor.
pub(super) fn recorded(
    body: Option<Node<'_>>,
    written: &[(usize, String)],
    lines: &str,
    whole: bool,
) -> Account {
    let mut from = 0;
    let placed: Vec<(u32, bool)> = body
        .map(index::statements)
        .unwrap_or_default()
        .into_iter()
        .map(|node| {
            let found = written
                .iter()
                .find(|(start, _)| *start == node.start_byte())
                .and_then(|(_, text)| Some(from + lines.get(from..)?.find(text.as_str())?));
            // A statement inside this one begins after it.
            if let Some(found) = found {
                from = found + 1;
            }
            (line_of(node), found.is_some() || whole)
        })
        .collect();
    Account::of_rules(&placed)
}

fn line_of(node: Node<'_>) -> u32 {
    u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX)
}

/// The node and what is below it, without going into what `into` refuses.
fn below<'t>(root: Node<'t>, into: impl Fn(Node<'t>) -> bool) -> Vec<Node<'t>> {
    let mut all = vec![root];
    let mut at = 0;
    while let Some(&node) = all.get(at) {
        all.extend(node.children(&mut node.walk()).filter(|&c| into(c)));
        at += 1;
    }
    all
}

fn nested(node: Node<'_>) -> bool {
    node.kind() == "block" || (node.is_named() && node.kind().ends_with("_statement"))
}

/// The method of a call and what it is called on, both as written.
fn callee<'a>(call: Node<'_>, source: &'a str) -> (&'a str, Option<&'a str>) {
    let text = |node: Node<'_>| source.get(node.byte_range()).unwrap_or("");
    let plain = |node: Node<'_>| match node.kind() {
        "generic_name" => node.named_child(0).map_or("", text),
        _ => text(node),
    };
    let Some(function) = call.child_by_field_name("function") else {
        return ("", None);
    };
    match function.kind() {
        "member_access_expression" => (
            function.child_by_field_name("name").map_or("", plain),
            function.child_by_field_name("expression").map(text),
        ),
        // `a?.B()`
        "conditional_access_expression" => {
            let written = text(function);
            let name = written.rsplit('.').next().unwrap_or(written);
            (name, Some(""))
        }
        _ => (plain(function), None),
    }
}

fn operator<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    node.child_by_field_name("operator")
        .and_then(|o| source.get(o.byte_range()))
        .unwrap_or("")
}

fn allow(facts: &mut Facts, kind: Drift, times: u32) {
    let n = facts.allowed.entry(kind).or_default();
    *n = n.saturating_add(times);
}

/// The behaviour a method of .NET brings with it, by its name.
fn allowed_by(method: &str) -> &'static [Drift] {
    use Drift::{CaseFold, Cast, Dedup, NullDefault, Rounding, Sort, SwallowedError, Trim};
    match method {
        "ToLower" | "ToUpper" | "ToLowerInvariant" | "ToUpperInvariant" => &[CaseFold],
        "Trim" | "TrimStart" | "TrimEnd" => &[Trim],
        "IsNullOrWhiteSpace" => &[Trim, NullDefault],
        "IsNullOrEmpty" | "GetValueOrDefault" | "FirstOrDefault" | "LastOrDefault"
        | "SingleOrDefault" => &[NullDefault],
        "OrderBy" | "OrderByDescending" | "ThenBy" | "ThenByDescending" | "Order"
        | "OrderDescending" | "Sort" | "GroupBy" => &[Sort],
        "Distinct" | "DistinctBy" | "Union" | "Intersect" | "Except" | "ToHashSet" => &[Dedup],
        "Round" | "Floor" | "Ceiling" | "Truncate" => &[Rounding],
        "TryGetValue" => &[SwallowedError, NullDefault],
        "TryParse" | "TryParseExact" | "TryAdd" | "TryRemove" => &[SwallowedError],
        "Count" | "LongCount" => &[Cast],
        _ => &[],
    }
}

/// `ToString("F2")`, `ToString("0.00")`: the number is rounded as it is printed.
fn number_format(call: Node<'_>, source: &str) -> bool {
    let arguments = call.child_by_field_name("arguments");
    arguments.is_some_and(|a| {
        below(a, |_| true).into_iter().any(|n| {
            syntax::string_value(n, source)
                .is_some_and(|v| v.starts_with(['F', 'f', 'N', 'n', '0', '#']))
        })
    })
}

const STATUSES: &[(&str, u16)] = &[
    ("OK", 200),
    ("Created", 201),
    ("Accepted", 202),
    ("NoContent", 204),
    ("BadRequest", 400),
    ("Unauthorized", 401),
    ("Forbidden", 403),
    ("NotFound", 404),
    ("Conflict", 409),
    ("Gone", 410),
    ("UnprocessableEntity", 422),
    ("InternalServerError", 500),
];

fn named_status(name: &str) -> Option<u16> {
    STATUSES.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// The number of `Status404NotFound`.
fn digits(name: &str) -> Option<u16> {
    name.strip_prefix("Status")?.get(..3)?.parse().ok()
}

/// The status a response helper of ASP.NET answers with. `Ok` is not listed:
/// 200 needs no saying.
fn answered(call: Node<'_>, name: &str, source: &str) -> Option<u16> {
    match name {
        "CreatedAtAction" | "CreatedAtRoute" => Some(201),
        "Forbid" => Some(403),
        "Ok" => None,
        "StatusCode" => {
            let first = call.child_by_field_name("arguments")?.named_child(0)?;
            source.get(first.byte_range())?.parse().ok()
        }
        _ => named_status(name),
    }
}

fn statement(node: Node<'_>, source: &str, own: &Own<'_>, locals: &[&str]) -> Statement {
    // What the statement itself says: nested statements speak for themselves.
    let parts = below(node, |c| !nested(c));
    let end = node
        .children(&mut node.walk())
        .find(|&c| nested(c))
        .map_or(node.end_byte(), |c| c.start_byte());
    let mut written = source.get(node.start_byte()..end).unwrap_or("").to_owned();
    // The last first, so that the places of the others stay.
    let mut comments = below(node, |c| c.start_byte() < end);
    comments.retain(|n| n.kind() == "comment" && n.end_byte() <= end);
    comments.sort_by_key(|n| std::cmp::Reverse(n.start_byte()));
    for comment in comments {
        let from = comment.start_byte() - node.start_byte();
        written.replace_range(from..comment.end_byte() - node.start_byte(), "");
    }
    let written: Vec<&str> = written
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    let mut needs: Vec<Need> = Vec::new();
    let mut need = |shows: Shows, what: String, any_of: Vec<String>, firm: bool| {
        if !needs.iter().any(|n| n.shows == shows && n.any_of == any_of) {
            needs.push(Need {
                shows,
                what,
                any_of,
                firm,
            });
        }
    };
    match node.kind() {
        "return_statement" => need(Shows::Return, "the return".into(), vec![], true),
        "if_statement" | "switch_statement" => {
            need(Shows::Branch, "the branch".into(), vec![], true);
        }
        "for_statement" | "foreach_statement" | "for_each_statement" | "while_statement"
        | "do_statement" => need(Shows::Loop, "the loop".into(), vec![], true),
        _ => {}
    }
    // `=> value` gives the value back, unless it changes something instead.
    if node
        .parent()
        .is_some_and(|p| p.kind() == "arrow_expression_clause")
    {
        need(Shows::Return, "the value".into(), vec![], false);
    }
    let text = |n: Node<'_>| source.get(n.byte_range()).unwrap_or("");
    let write = |target: Option<Node<'_>>| {
        let (name, lasting) = target.map_or(("", false), |t| written_to(t, source, locals));
        let any_of: Vec<String> = lasting
            .then(|| name.trim_start_matches('@').to_owned())
            .into_iter()
            .collect();
        let what = match any_of.first() {
            Some(name) => format!("the write of `{name}`"),
            None => "a write".to_owned(),
        };
        (what, any_of, lasting)
    };
    for &part in &parts {
        match part.kind() {
            "string_literal" => {
                // Only a text that reads the same in Rust.
                if let Some(value) = syntax::string_value(part, source)
                    && value.len() > 1
                    && !value.contains(['\\', '"', '{', '}', '\n', '\r', '\t', '\0'])
                {
                    need(
                        Shows::Literal,
                        "a string literal of it".into(),
                        vec![value],
                        true,
                    );
                }
            }
            "integer_literal" => {
                let digits = text(part);
                if digits.parse::<u64>().is_ok_and(|n| n > 1) {
                    need(
                        Shows::Number,
                        "a number of it".into(),
                        vec![digits.into()],
                        false,
                    );
                }
            }
            "invocation_expression" => {
                let (name, receiver) = callee(part, source);
                let receiver = receiver.filter(|&r| r != "this");
                if let Some(rust) = own(name, receiver) {
                    let rust = rust.trim_start_matches("r#").to_owned();
                    need(
                        Shows::Call,
                        format!("the call of `{rust}`"),
                        vec![rust],
                        true,
                    );
                } else if matches!(
                    name,
                    "Where" | "Select" | "SelectMany" | "Sum" | "Aggregate" | "ForEach"
                ) {
                    need(Shows::Loop, format!("the pass of `{name}`"), vec![], true);
                } else if changes(part, name) {
                    let of = part
                        .child_by_field_name("function")
                        .and_then(|f| f.child_by_field_name("expression"));
                    if of.is_some() {
                        let (what, any_of, firm) = write(of);
                        need(Shows::Write, what, any_of, firm);
                    }
                }
            }
            // `new T { A = 1 }` builds a value; it changes nothing.
            "assignment_expression"
                if part
                    .parent()
                    .is_none_or(|p| p.kind() != "initializer_expression") =>
            {
                let (what, any_of, firm) = write(part.child_by_field_name("left"));
                need(Shows::Write, what, any_of, firm);
            }
            "postfix_unary_expression" | "prefix_unary_expression"
                if text(part).starts_with("++")
                    || text(part).starts_with("--")
                    || text(part).ends_with("++")
                    || text(part).ends_with("--") =>
            {
                let (what, any_of, firm) = write(part.named_child(0));
                need(Shows::Write, what, any_of, firm);
            }
            "conditional_expression" | "switch_expression" => {
                need(Shows::Branch, "the choice".into(), vec![], true);
            }
            "throw_statement" | "throw_expression" => {
                need(Shows::Throw, "the error it throws".into(), vec![], true);
            }
            _ => {}
        }
    }
    Statement {
        line: line_of(node),
        text: written.join(" "),
        needs,
        no_code: needs_no_code(node, source),
    }
}

/// The names declared inside the function: a change to one of them alone may
/// be written in another way.
fn locals<'a>(function: Node<'_>, source: &'a str) -> Vec<&'a str> {
    below(function, |_| true)
        .into_iter()
        .filter_map(|n| match n.kind() {
            "variable_declarator" => n.child_by_field_name("name").or_else(|| n.named_child(0)),
            "parameter" => n.child_by_field_name("name"),
            "foreach_statement" | "for_each_statement" => n.child_by_field_name("left"),
            "declaration_expression" | "declaration_pattern" => n.child_by_field_name("name"),
            _ => None,
        })
        .filter_map(|n| source.get(n.byte_range()))
        .collect()
}

/// The name of what an assignment or a changing call changes, and whether the
/// change outlives the function.
fn written_to<'a>(target: Node<'_>, source: &'a str, locals: &[&str]) -> (&'a str, bool) {
    let text = |n: Node<'_>| source.get(n.byte_range()).unwrap_or("");
    match target.kind() {
        "identifier" => (text(target), !locals.contains(&text(target))),
        "member_access_expression" => {
            let name = target.child_by_field_name("name").map_or("", text);
            let mut root = target;
            while let Some(inner) = root.child_by_field_name("expression") {
                root = inner;
            }
            // A member of a local object may be set where it is built.
            let lasting = !locals.contains(&text(root)) || is_parameter(root, source);
            (name, lasting)
        }
        "element_access_expression" => target
            .child_by_field_name("expression")
            .map_or(("", false), |of| written_to(of, source, locals)),
        _ => ("", false),
    }
}

/// Whether the name is a parameter of the function around it.
fn is_parameter(name: Node<'_>, source: &str) -> bool {
    let wanted = source.get(name.byte_range());
    let mut at = name;
    while let Some(parent) = at.parent() {
        at = parent;
        if let Some(parameters) = at.child_by_field_name("parameters") {
            return below(parameters, |_| true)
                .into_iter()
                .filter(|n| n.kind() == "parameter")
                .filter_map(|n| n.child_by_field_name("name"))
                .any(|n| source.get(n.byte_range()) == wanted);
        }
    }
    false
}

/// A call that changes the collection it is made on. The short names are also
/// used by values that do not change (`DateTime.Add`), so for those the result
/// must be left unused.
fn changes(call: Node<'_>, method: &str) -> bool {
    match method {
        "RemoveAll" | "RemoveWhere" => true,
        "Add" | "AddRange" | "Remove" | "RemoveAt" | "Clear" | "Insert" | "Enqueue" | "Push" => {
            call.parent()
                .is_some_and(|p| p.kind() == "expression_statement")
        }
        _ => false,
    }
}

/// Whether C# can raise an error at this place.
fn can_fail(node: Node<'_>, source: &str) -> bool {
    let text = |n: Node<'_>| source.get(n.byte_range()).unwrap_or("");
    match node.kind() {
        "throw_statement"
        | "throw_expression"
        | "cast_expression"
        | "element_access_expression"
        | "element_binding_expression"
        | "checked_expression"
        | "checked_statement" => true,
        "binary_expression" => matches!(syntax::operator_token(node), "/" | "%"),
        "assignment_expression" => matches!(operator(node, source), "/=" | "%="),
        "member_access_expression" => node
            .child_by_field_name("name")
            .is_some_and(|n| text(n) == "Value"),
        "object_creation_expression" => node
            .child_by_field_name("type")
            .is_some_and(|t| matches!(text(t), "Guid" | "DateTime" | "Uri" | "Regex")),
        "invocation_expression" => {
            let (name, receiver) = callee(node, source);
            receiver == Some("Convert")
                || matches!(
                    name,
                    "Parse"
                        | "ParseExact"
                        | "First"
                        | "Single"
                        | "SingleOrDefault"
                        | "Last"
                        | "ElementAt"
                        | "Min"
                        | "Max"
                        | "Average"
                        | "ToDictionary"
                        | "ThrowIfNull"
                )
        }
        _ => false,
    }
}

/// A statement that only does what the output does without code: a log call,
/// a cancellation check, a call that only the .NET runtime needs.
fn needs_no_code(node: Node<'_>, source: &str) -> bool {
    if node.kind() != "expression_statement" {
        return false;
    }
    let call = node.named_child(0).and_then(|c| match c.kind() {
        "await_expression" => c.named_child(0),
        _ => Some(c),
    });
    let Some(call) = call.filter(|c| c.kind() == "invocation_expression") else {
        return false;
    };
    let (name, receiver) = callee(call, source);
    let receiver = receiver.unwrap_or("");
    let on = receiver
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let logs = on.ends_with("logger")
        || matches!(on.as_str(), "log" | "_log" | "console" | "debug" | "trace")
        || name
            .strip_prefix("Log")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()));
    let framework = matches!(
        (receiver, name),
        ("GC", "SuppressFinalize") | ("Task", "Yield") | ("ArgumentNullException", "ThrowIfNull")
    );
    logs || framework || name == "ThrowIfCancellationRequested"
}

#[cfg(test)]
mod tests;
