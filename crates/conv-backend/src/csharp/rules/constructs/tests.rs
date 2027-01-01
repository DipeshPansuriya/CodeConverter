use conv_core::account::{Checks, Drift, Facts, Order, Shows, check};

use super::*;
use crate::csharp::syntax;

/// The facts of the method or property `name` of a class written as `members`.
fn facts_of(members: &str, name: &str) -> Facts {
    let source = format!("class C {{\n{members}\n}}\n");
    let tree = syntax::parse(&source).unwrap();
    let mut open = vec![tree.root_node()];
    while let Some(node) = open.pop() {
        let named = node
            .child_by_field_name("name")
            .is_some_and(|n| source.get(n.byte_range()) == Some(name));
        if named && matches!(node.kind(), "method_declaration" | "property_declaration") {
            let function = node.child_by_field_name("value").unwrap_or(node);
            let function = if node.kind() == "property_declaration" {
                accessor(node).unwrap_or(function)
            } else {
                function
            };
            return facts(function, &source, &|_, _| None);
        }
        open.extend(node.children(&mut node.walk()));
    }
    panic!("no {name}");
}

/// The `get` of a property that has one.
fn accessor(property: Node<'_>) -> Option<Node<'_>> {
    let list = property.child_by_field_name("accessors")?;
    list.named_child(0)
}

fn drift(facts: &Facts, code: &str) -> Vec<String> {
    check(facts, code).drift
}

const PRODUCT: &str = r#"
    public bool match(string term)
    {
        return Name.Contains(term, StringComparison.OrdinalIgnoreCase)
            || Tags.ContainsKey(term);
    }"#;

const TAG_LIST: &str = r#"
    public string[]? TagList
    {
        get => _tagList;
        set { _tagList = value; }
    }"#;

/// The two wrong bodies of the first real-model run, word for word.
#[test]
fn the_two_wrong_bodies_of_the_baseline_are_flagged() {
    let body = "let name_contains = self.Name.to_lowercase().contains(&term.to_lowercase());
let tags_contains_key = self
    .Tags
    .keys()
    .any(|k| k.to_lowercase() == term.to_lowercase());
Ok(name_contains || tags_contains_key)";
    let found = drift(&facts_of(PRODUCT, "match"), body);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("letter case 4 time(s)"), "{found:?}");

    let body = "let tagList = self._tagList.as_ref().cloned().unwrap_or_default();
let tagList = tagList.into_iter().map(|s| s.to_string()).collect();
Ok(Some(tagList))";
    let found = drift(&facts_of(TAG_LIST, "TagList"), body);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("default"), "{found:?}");
}

/// The bodies of the second run that were judged the same as the C#.
#[test]
fn the_correct_bodies_of_the_second_run_are_not_flagged() {
    for (members, name, body) in [
        (
            "public decimal Total => Lines.Sum(l => l.Subtotal());",
            "Total",
            "self.Lines.iter().try_fold(rust_decimal::Decimal::ZERO, |acc, line| \
             line.Subtotal().map(|sub| acc + sub))",
        ),
        (
            r#"Order Find(Guid id)
            {
                if (!_store.TryGetValue(id, out var order))
                {
                    throw new NotFoundException("order", id);
                }
                return order;
            }"#,
            "Find",
            "if !self._store.contains_key(&id) {
    return Err(NotFoundException::new(\"order\".to_string(), id));
}
let order = self._store.get(&id).unwrap().clone();
Ok(order)",
        ),
        (
            "public List<string> TagList => \
             [.. ArticleTags.Where(x => x.TagId is not null).Select(x => x.TagId!)];",
            "TagList",
            "let article_tags = self.ArticleTags.iter().filter(|tag| \
             tag.TagId.is_some()).map(|tag| \
             tag.TagId.as_ref().unwrap().to_string()).collect::<Vec<String>>();
Ok(article_tags)",
        ),
        (
            r#"private static string ToFieldName(string propertyName)
            {
                var name = propertyName.Split('.')[^1];
                return name.Length == 0 ? name : char.ToLowerInvariant(name[0]) + name[1..];
            }"#,
            "ToFieldName",
            "let name = propertyName.split('.').last().unwrap_or(&propertyName);
if name.is_empty() {
    return Ok(name.to_string());
}
let mut chars = name.chars();
let first = chars.next().unwrap().to_lowercase();
let rest = chars.collect::<String>();
Ok(format!(\"{}{}\", first, rest))",
        ),
        (
            "public DateTime Expiration => IssuedAt.Add(ValidFor);",
            "Expiration",
            "let issued_at = self.IssuedAt()?;
let valid_for = self.ValidFor;
Ok(issued_at + valid_for)",
        ),
    ] {
        let found = drift(&facts_of(members, name), body);
        assert!(found.is_empty(), "{name}: {found:?}");
    }
}

/// The wrong `Delete` of the second run: 200 for `NoContent()`.
#[test]
fn a_204_that_became_200_is_flagged() {
    let delete = r#"
    public IActionResult Delete(Guid id)
    {
        var removed = Products.RemoveAll(p => p.Id == id);
        if (removed == 0)
        {
            throw new NotFoundException("product", id);
        }
        return NoContent();
    }"#;
    let facts = facts_of(delete, "Delete");
    assert_eq!(facts.statuses, [204].into());
    assert!(facts.throws);
    let wrong = "Ok(axum::response::Response::new(axum::body::Body::empty()))";
    assert!(drift(&facts, wrong)[0].contains("204"));
    let right = "Ok(axum::response::IntoResponse::into_response(\
                 axum::http::StatusCode::NO_CONTENT))";
    assert!(drift(&facts, right).is_empty());
}

#[test]
fn statements_are_numbered_in_source_order_with_their_needs() {
    let members = r#"
    int F(int x)
    {
        if (x > 0)
        {
            _logger.LogInformation("seen"); // not part of the text
        }
        else
            throw new InvalidOperationException("no");
        cancellationToken.ThrowIfCancellationRequested();
        return x;
    }"#;
    let facts = facts_of(members, "F");
    let lines: Vec<u32> = facts.statements.iter().map(|s| s.line).collect();
    assert_eq!(lines, [5, 7, 10, 11, 12]);
    let texts: Vec<&str> = facts.statements.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts[1], r#"_logger.LogInformation("seen");"#);
    assert!(texts[0].starts_with("if (x > 0)"));
    let no_code: Vec<bool> = facts.statements.iter().map(|s| s.no_code).collect();
    assert_eq!(no_code, [false, true, false, true, false]);
    let shows =
        |i: usize| -> Vec<Shows> { facts.statements[i].needs.iter().map(|n| n.shows).collect() };
    // An `if` needs only what its own header says.
    assert_eq!(shows(0), [Shows::Branch]);
    assert_eq!(shows(2), [Shows::Throw, Shows::Literal]);
    assert_eq!(shows(4), [Shows::Return]);
}

#[test]
fn each_construct_allows_its_own_behaviour() {
    let members = r#"
    string F(List<Item> items, string a, string? b, double d)
    {
        var x = a.Trim().ToLower();
        var y = items.OrderBy(i => i.Id).ThenBy(i => i.Name).Select(i => i.Id).Distinct();
        var z = b ?? "none";
        var r = Math.Round(d, 2);
        var n = (int)d;
        try { var p = int.Parse(a); } catch { }
        return z;
    }"#;
    let facts = facts_of(members, "F");
    for (kind, n) in [
        (Drift::Trim, 1),
        (Drift::CaseFold, 1),
        (Drift::Sort, 2),
        (Drift::Dedup, 1),
        (Drift::NullDefault, 1),
        (Drift::Rounding, 1),
        (Drift::Cast, 1),
        (Drift::SwallowedError, 1),
    ] {
        assert_eq!(facts.allowed.get(&kind), Some(&n), "{kind:?}");
    }
    assert_eq!(facts_of("int G() => 1;", "G").allowed, [].into());
}

#[test]
fn comments_at_different_depths_of_one_statement_are_all_removed() {
    let members = "int F() { return Add(/* a */ 1, Add(2, /* a long comment at the end */ 3), \
                   /* b */ 4); }";
    let facts = facts_of(members, "F");
    assert_eq!(facts.statements[0].text, "return Add( 1, Add(2,  3),  4);");
}

// The bodies below are the ones the real runs wrote, as they are in the output.

const DELETE: &str = r#"
    public IActionResult Delete(Guid id)
    {
        var removed = Products.RemoveAll(p => p.Id == id);
        if (removed == 0)
        {
            throw new NotFoundException("product", id);
        }
        return NoContent();
    }"#;

const DELETE_204: &str = r#"let mut guard = Products
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
let removed = guard.iter().filter(|p| p.Id == id).count();
if removed == 0 {
    return Err(NotFoundException::new("product".to_string(), id));
}
guard.retain(|p| p.Id != id);
Ok(
    axum::response::IntoResponse::into_response(
        axum::http::StatusCode::NO_CONTENT,
    ),
)"#;

const FIND: &str = r#"
    Order Find(Guid id)
    {
        if (!_store.TryGetValue(id, out var order))
        {
            throw new NotFoundException("order", id);
        }
        return order;
    }"#;

const ARTICLE_TAGS: &str = "public List<string> TagList => \
    [.. ArticleTags.Where(x => x.TagId is not null).Select(x => x.TagId!)];";

const FIELD_NAME: &str = r#"
    private static string ToFieldName(string propertyName)
    {
        var name = propertyName.Split('.')[^1];
        return name.Length == 0 ? name : char.ToLowerInvariant(name[0]) + name[1..];
    }"#;

const EXPIRATION: &str = "public DateTime Expiration => IssuedAt.Add(ValidFor);";

const TOTAL: &str = "public decimal Total => Lines.Sum(l => l.Subtotal());";

#[test]
fn the_correct_bodies_of_the_real_runs_have_nothing_flagged_or_missing() {
    for (members, name, body) in [
        (DELETE, "Delete", DELETE_204),
        (
            FIND,
            "Find",
            r#"if let Some(order) = self._store.get(&id) {
    Ok(order.clone())
} else {
    return Err(NotFoundException::new("order".to_string(), id));
}"#,
        ),
        (
            FIND,
            "Find",
            r#"if !self._store.contains_key(&id) {
    return Err(NotFoundException::new("order".to_string(), id));
}
let order = self._store.get(&id).unwrap().clone();
Ok(order)"#,
        ),
        (
            ARTICLE_TAGS,
            "TagList",
            "let tag_ids = self.ArticleTags.iter().filter(|tag| tag.TagId.is_some())\
             .map(|tag| tag.TagId.as_ref().unwrap().clone()).collect::<Vec<String>>();\nOk(tag_ids)",
        ),
        (
            FIELD_NAME,
            "ToFieldName",
            r#"let name = propertyName.split('.').last().unwrap_or(&propertyName);
if name.is_empty() {
    return Ok(name.to_string());
}
let mut chars = name.chars();
let first = chars.next().unwrap().to_lowercase();
let rest = chars.collect::<String>();
Ok(format!("{}{}", first, rest))"#,
        ),
        (
            FIELD_NAME,
            "ToFieldName",
            r#"let name = propertyName.split('.').last();
let name = match name {
    Some(n) => n,
    None => return Err(AppError::internal("Kind")),
};
let name = if name.is_empty() {
    name.to_string()
} else {
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    let rest = chars.collect::<String>();
    format!("{}{}", first.to_lowercase(), rest)
};
Ok(name)"#,
        ),
        (
            EXPIRATION,
            "Expiration",
            "let issued_at = self.IssuedAt()?;\nlet valid_for = self.ValidFor;\n\
             Ok(issued_at + valid_for)",
        ),
        (
            TOTAL,
            "Total",
            "self.Lines.iter().try_fold(rust_decimal::Decimal::ZERO, |acc, line| \
             line.Subtotal().map(|sub| acc + sub))",
        ),
    ] {
        let found = check(&facts_of(members, name), body);
        assert!(found.drift.is_empty(), "{name}: {:?}", found.drift);
        assert!(found.missing.is_empty(), "{name}: {:?}", found.missing);
    }
}

#[test]
fn errors_added_to_expiration_are_flagged() {
    let body = r#"self.Issuer.as_ref().ok_or(AppError::internal("Issuer is required"))?;
self.Subject.as_ref().ok_or(AppError::internal("Subject is required"))?;
self.Audience.as_ref().ok_or(AppError::internal("Audience is required"))?;
let issued_at = self.IssuedAt()?;
Ok(issued_at + self.ValidFor)"#;
    let found = drift(&facts_of(EXPIRATION, "Expiration"), body);
    assert!(
        found.len() == 1 && found[0].contains("can fail 3 time(s)"),
        "{found:?}"
    );
}

#[test]
fn a_statement_left_out_of_a_body_is_named_missing() {
    let facts = facts_of(DELETE, "Delete");
    let body = DELETE_204.replace("guard.retain(|p| p.Id != id);\n", "");
    let found = check(&facts, &body);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(
        found.missing[0].contains("statement 1") && found.missing[0].contains("`Products`"),
        "{found:?}"
    );
    let body = DELETE_204.replace(
        "if removed == 0 {\n    return Err(NotFoundException::new(\"product\".to_string(), id));\n}\n",
        "",
    );
    let found = check(&facts, &body);
    assert!(
        found.missing.iter().any(|m| m.contains("statement 3")),
        "{found:?}"
    );
}

#[test]
fn the_checks_of_the_source_are_counted() {
    let members = r#"
    bool F(List<Item> items, string a, string b, string? c, int n)
    {
        if (string.IsNullOrWhiteSpace(a) || String.IsNullOrEmpty(b)) return false;
        if (c == null || c is not null) return false;
        if (n < 8 || 20 < n || n >= -1) return false;
        return items.Any(i => i.Ok) && items.All(i => i.Ok) && items.Single() != null;
    }"#;
    let checks = facts_of(members, "F").checks;
    assert_eq!(
        (checks.blank, checks.empty, checks.any, checks.all),
        (1, 1, 1, 1)
    );
    assert!(
        checks.null >= 2 && checks.and && checks.or && checks.single,
        "{checks:?}"
    );
    assert_eq!(
        checks.bounds,
        [(8, Order::Below), (20, Order::Above), (-1, Order::AtLeast)].into()
    );
    assert_eq!(
        facts_of("int G(int a) => a + 1;", "G").checks,
        Checks::default()
    );
}

/// The wrong body of the run of row 2838: a name of blanks passed.
#[test]
fn is_empty_where_the_source_says_white_space_is_flagged() {
    let members = r#"
    public bool Check(Command command)
    {
        if (string.IsNullOrWhiteSpace(command.CustomerName)) return false;
        return command.Lines.Count > 0;
    }"#;
    let facts = facts_of(members, "Check");
    let wrong = "if command.CustomerName.is_empty() { return Ok(false); }\n\
                 Ok(command.Lines.len() > 0)";
    let found = drift(&facts, wrong);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("trim().is_empty()"), "{found:?}");
    let right = "if command.CustomerName.trim().is_empty() { return Ok(false); }\n\
                 Ok(command.Lines.len() > 0)";
    assert!(drift(&facts, right).is_empty());
}
