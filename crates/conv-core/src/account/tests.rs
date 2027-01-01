use super::*;

fn statement(line: u32, needs: &[Need]) -> Statement {
    Statement {
        line,
        needs: needs.to_vec(),
        ..Statement::default()
    }
}

fn need(shows: Shows, name: &str, firm: bool) -> Need {
    Need {
        shows,
        what: format!("the {shows:?} {name}"),
        any_of: (!name.is_empty())
            .then(|| name.to_owned())
            .into_iter()
            .collect(),
        firm,
    }
}

fn of(statements: Vec<Statement>) -> Facts {
    Facts {
        statements,
        known: true,
        ..Facts::default()
    }
}

fn facts(n: u32) -> Facts {
    of((1..=n).map(|i| statement(10 + i, &[])).collect())
}

fn drift(facts: &Facts, code: &str) -> Vec<String> {
    check(facts, code).drift
}

/// matched, missing, cannot tell
fn counts(found: &Account) -> (u32, u32, u32) {
    (
        found.matched,
        found.missing_count(),
        found.cannot_tell.len() as u32,
    )
}

#[test]
fn every_sign_of_a_statement_found_is_matched() {
    let source = of(vec![
        statement(11, &[need(Shows::Call, "check", true)]),
        statement(12, &[need(Shows::Write, "Products", true)]),
        statement(13, &[need(Shows::Branch, "", true)]),
        statement(
            14,
            &[
                need(Shows::Throw, "", true),
                need(Shows::Literal, "product", true),
            ],
        ),
        statement(15, &[need(Shows::Return, "", true)]),
    ]);
    let found = check(
        &source,
        "check()?;\nProducts.lock().retain(|p| p.id != id);\nif n == 0 {\n\
         return Err(AppError::new(\"product\"));\n}\nOk(1)",
    );
    assert_eq!(counts(&found), (5, 0, 0), "{found:?}");
    assert!(found.accounted());
}

#[test]
fn a_firm_sign_that_is_nowhere_is_missing_and_named_with_its_line() {
    for (shows, name) in [
        (Shows::Call, "check"),
        (Shows::Literal, "product"),
        (Shows::Throw, ""),
        (Shows::Write, "Products"),
        (Shows::Loop, ""),
        (Shows::Branch, ""),
    ] {
        let found = check(
            &of(vec![statement(42, &[need(shows, name, true)])]),
            "Ok(1)",
        );
        assert_eq!(counts(&found), (0, 1, 0), "{shows:?}: {found:?}");
        assert!(
            found.missing[0].contains("statement 1 (source line 42)"),
            "{found:?}"
        );
        assert!(!found.accounted());
    }
    // A body that ends with `;` and has no `return` gives nothing back.
    let found = check(
        &of(vec![statement(1, &[need(Shows::Return, "", true)])]),
        "a();",
    );
    assert_eq!(counts(&found), (0, 1, 0), "{found:?}");
}

#[test]
fn what_cannot_be_read_is_never_counted_as_accounted() {
    // No sign at all, a soft sign that is absent, and two statements that
    // have one sign in the code between them.
    let source = of(vec![
        statement(1, &[]),
        statement(2, &[need(Shows::Number, "60", false)]),
        statement(3, &[need(Shows::Call, "save", true)]),
        statement(4, &[need(Shows::Call, "save", true)]),
    ]);
    let found = check(&source, "save()?;\nOk(1)");
    assert_eq!(counts(&found), (1, 0, 3), "{found:?}");
    assert_eq!(found.cannot_tell, [1, 2, 4]);
    assert!(!found.accounted());
    assert!(found.findings().next().is_none());
}

#[test]
fn a_statement_that_needs_no_code_is_matched() {
    let mut source = facts(1);
    source.statements[0].no_code = true;
    assert_eq!(counts(&check(&source, "Ok(1)")), (1, 0, 0));
}

#[test]
fn the_long_list_of_missing_statements_is_cut_and_still_counted() {
    let source = of((1..=40)
        .map(|i| statement(i, &[need(Shows::Loop, "", true)]))
        .collect());
    let found = check(&source, "Ok(1)");
    assert_eq!(found.missing_count(), 40);
    assert!(found.missing.len() <= MAX_PROBLEMS + 1);
}

#[test]
fn a_rule_written_body_is_accounted_by_what_was_placed() {
    let found = Account::of_rules(&[(3, true), (4, false)]);
    assert_eq!(counts(&found), (1, 1, 0));
    assert!(found.missing[0].contains("statement 2 (source line 4)"));
}

#[test]
fn an_error_the_source_cannot_raise_is_flagged() {
    for code in [
        "self.a.as_ref().ok_or(AppError::internal(\"a\"))?;\nOk(1)",
        "if a { return Err(AppError::internal(\"k\")); }\nOk(1)",
        "Ok(a.unwrap())",
        "Ok(a.expect(\"a\"))",
        "panic!(\"no\")",
        "assert!(a > 0);\nOk(a)",
        "if x.is_empty() { return Ok(0); }\nOk(other.unwrap())",
    ] {
        let found = drift(&facts(0), code);
        assert!(
            found.len() == 1 && found[0].contains("can fail"),
            "{code}: {found:?}"
        );
    }
}

#[test]
fn errors_of_the_signatures_guards_and_patterns_are_not_added() {
    for code in [
        "let a = self.load()?;\nOk(a)",
        "match f() { Ok(n) => Ok(n), Err(e) => Err(e) }",
        "Ok(a.checked_add_signed(b).ok_or_else(|| AppError::internal(\"OverflowException\"))?)",
        "if !self.map.contains_key(&id) { return Ok(None); }\nOk(self.map.get(&id).unwrap())",
        "Ok(tags.iter().filter(|t| t.id.is_some()).map(|t| t.id.as_ref().unwrap()).count())",
        "if name.is_empty() { return Ok(name); }\nlet mut c = name.chars();\nOk(c.next().unwrap())",
        "Ok(a.split('.').last().unwrap())",
        "Ok(a.unwrap_or(0))",
    ] {
        let found = drift(&facts(0), code);
        assert!(
            !found.iter().any(|f| f.contains("can fail")),
            "{code}: {found:?}"
        );
    }
    let mut source = facts(0);
    source.allowed.insert(Drift::AddedError, 1);
    assert!(drift(&source, "Ok(a.unwrap())").is_empty());
}

#[test]
fn each_drift_is_flagged_when_the_source_has_none() {
    for code in [
        "Ok(a.to_lowercase())",
        "Ok(a.eq_ignore_ascii_case(&b))",
        "Ok(crate::conv_runtime::ordinal_upper(&a))",
        "Ok(a.unwrap_or_default())",
        "Ok(a.unwrap_or(0))",
        "Ok(a.round_dp(2))",
        "Ok(format!(\"{:.2}\", a))",
        "Ok(a.trim().to_string())",
        "v.sort_by_key(|x| x.id);\nOk(v)",
        "Ok(std::collections::BTreeMap::new())",
        "v.dedup();\nOk(v)",
        "Ok(v.into_iter().collect::<std::collections::HashSet<_>>())",
        "Ok(a.parse().ok())",
        "if let Ok(n) = a.parse() { return Ok(n); }\nOk(0)",
        "match f() { Ok(n) => Ok(n), Err(_) => Ok(0) }",
        "let _ = save(a);\nOk(())",
        "Ok(a as i32)",
    ] {
        assert_eq!(drift(&facts(0), code).len(), 1, "{code}");
    }
}

#[test]
fn as_often_as_the_source_and_no_more() {
    let mut facts = facts(0);
    facts.allowed.insert(Drift::CaseFold, 1);
    assert!(drift(&facts, "Ok(a.to_lowercase())").is_empty());
    let twice = drift(&facts, "Ok(a.to_lowercase() == b.to_lowercase())");
    assert!(
        twice[0].contains("2 time(s)") && twice[0].contains("1 time(s)"),
        "{twice:?}"
    );
}

#[test]
fn text_comments_and_plumbing_are_not_drift() {
    for code in [
        "Ok(\"a.to_lowercase() as i32 .trim()\")",
        "// x.sort();\n/* y as u8 /* nested */ .round() */\nOk(1)",
        "Ok(r#\"\".dedup()\"#)",
        "Ok(('\"', 'a', x.trimmed, sort_order))",
        "let _ = name;\nOk(1)",
        "Ok(a.split('.').last().unwrap_or(&a))",
        "Ok(a.map_or(false, |x| x > 0))",
        "let g = M.lock().unwrap_or_else(std::sync::PoisonError::into_inner);\nOk(1)",
        "use crate::a::B as C;\nOk(1)",
    ] {
        assert!(
            drift(&facts(0), code).is_empty(),
            "{code}: {:?}",
            drift(&facts(0), code)
        );
    }
}

#[test]
fn a_stated_status_must_be_answered_and_no_other() {
    let mut facts = facts(0);
    facts.allowed.insert(Drift::AddedError, 1);
    facts.statuses.insert(204);
    let found = drift(&facts, "Ok(Response::new(Body::empty()))");
    assert!(found[0].contains("204"), "{found:?}");
    assert!(drift(&facts, "Ok(StatusCode::NO_CONTENT.into_response())").is_empty());
    assert!(drift(&facts, "Ok(StatusCode::from_u16(204)?)").is_empty());
    let other = drift(
        &facts,
        "if a { return Err(AppError::new(StatusCode::NOT_FOUND)) }\nOk(StatusCode::NO_CONTENT)",
    );
    assert!(other[0].contains("404"), "{other:?}");
    facts.throws = true;
    assert!(
        drift(
            &facts,
            "Err((StatusCode::NOT_FOUND, StatusCode::NO_CONTENT))"
        )
        .is_empty()
    );
}

#[test]
fn nothing_is_said_about_an_unknown_source() {
    let facts = Facts::default();
    let found = check(&facts, "Ok(a.to_lowercase() as i32)");
    assert!(found.accounted() && found.drift.is_empty());
}

#[test]
fn broken_text_does_not_panic() {
    for code in [
        "\"",
        "'",
        "r#\"",
        "/*",
        "//",
        "{:.",
        "é\"é'é",
        "\\",
        "a as",
        ". sort (",
    ] {
        let _ = drift(&facts(1), code);
    }
}

// ---- a weaker or different check of the same value (row 2846) ----

fn checking(checks: Checks) -> Facts {
    let mut facts = facts(0);
    facts.checks = checks;
    // Neither is the subject here.
    facts.allowed.insert(Drift::Trim, 4);
    facts.allowed.insert(Drift::NullDefault, 4);
    facts.allowed.insert(Drift::AddedError, 4);
    facts
}

fn flagged(checks: &Checks, code: &str, part: &str) {
    let found = drift(&checking(checks.clone()), code);
    assert_eq!(found.len(), 1, "{code}: {found:?}");
    assert!(found[0].contains(part), "{code}: {found:?}");
}

fn clean(checks: &Checks, bodies: &[&str]) {
    for code in bodies {
        let found = drift(&checking(checks.clone()), code);
        assert!(found.is_empty(), "{code}: {found:?}");
    }
}

#[test]
fn a_blank_test_is_not_an_empty_test() {
    let one = Checks {
        blank: 1,
        ..Checks::default()
    };
    for code in [
        "Ok(!x.CustomerName.is_empty())",
        "Ok(name.len() == 0)",
        "Ok(name == \"\")",
        "Ok(name.as_deref().map_or(true, str::is_empty))",
        "Ok(name.is_none())",
        "Ok(true)",
    ] {
        flagged(&one, code, "white space");
    }
    clean(
        &one,
        &[
            "Ok(!x.CustomerName.trim().is_empty())",
            "Ok(name.trim().len() == 0)",
            "Ok(name.trim() == \"\")",
            "Ok(name.chars().all(char::is_whitespace))",
            "Ok(name.split_whitespace().next().is_none())",
            "let t = name.trim();\nif t.is_empty() { return Ok(false); }\nOk(true)",
            "Ok(name.as_deref().map_or(true, |s| s.trim().is_empty()))",
            "Ok(name.map(|s| s.trim()).is_none_or(|s| s.is_empty()))",
            "Ok(names.iter().map(|s| s.trim()).any(str::is_empty))",
            "let blank = |s: &str| s.trim().is_empty();\nOk(blank(&a) || blank(&b))",
        ],
    );
    let two = Checks {
        blank: 2,
        ..Checks::default()
    };
    flagged(
        &two,
        "Ok(a.trim().is_empty() || b.is_empty())",
        "white space",
    );
    clean(&two, &["Ok(a.trim().is_empty() || b.trim().is_empty())"]);
    // The source has a plain empty test of its own as well.
    let both = Checks {
        blank: 1,
        empty: 1,
        ..Checks::default()
    };
    clean(&both, &["Ok(a.trim().is_empty() || b.is_empty())"]);
}

#[test]
fn an_empty_test_is_not_a_null_test() {
    let empty = Checks {
        empty: 1,
        ..Checks::default()
    };
    flagged(&empty, "Ok(a.is_none())", "null or empty");
    clean(
        &empty,
        &[
            "Ok(a.is_empty())",
            "Ok(a.as_deref().map_or(true, str::is_empty))",
            "Ok(a.len() > 0)",
            "match a.as_deref() { None | Some(\"\") => Ok(true), _ => Ok(false) }",
            "Ok(a == String::new())",
        ],
    );
    let null = Checks {
        null: 1,
        ..Checks::default()
    };
    flagged(&null, "Ok(a.is_empty())", "only for null");
    flagged(&null, "Ok(a == \"\")", "only for null");
    clean(
        &null,
        &[
            "Ok(a.is_none())",
            "Ok(a.is_some())",
            "Ok(a.unwrap_or(\"\".into()))",
        ],
    );
    // The source looks at the size as well.
    let sized = Checks {
        null: 1,
        size: 1,
        ..Checks::default()
    };
    clean(&sized, &["Ok(a.is_none() || v.is_empty())"]);
    clean(&Checks::default(), &["Ok(a.is_empty())"]);
}

#[test]
fn a_bound_against_a_number_keeps_its_side() {
    // `x < 8` and `x > 20`
    let source = Checks {
        bounds: [(8, Order::Below), (20, Order::Above)].into(),
        ..Checks::default()
    };
    flagged(&source, "Ok(x.len() <= 8 || x.len() > 20)", "8");
    flagged(&source, "Ok(x.len() < 8 || x.len() >= 20)", "20");
    flagged(&source, "Ok(x.len() > 8 || x.len() > 20)", "8");
    flagged(&source, "Ok(8 >= x.len() || x.len() > 20)", "8");
    clean(
        &source,
        &[
            "Ok(x.len() < 8 || x.len() > 20)",
            "Ok(x.len() >= 8 && x.len() <= 20)",
            "Ok(8 > x.len() || 20 < x.len())",
            "Ok(x.len() <= 7 || x.len() >= 21)",
            "Ok((8..=20).contains(&x.len()))",
            "Ok(x < 8i64 || x > 20_i64)",
            "Ok(x < a - 8 || x.len() <= 8 + pad)",
            "let v: Vec<u8> = a.into_iter().map(|c| -> u8 { c << 8 }).collect();\nOk(v)",
            "match x { 0 => 8, _ => 20 }",
        ],
    );
}

#[test]
fn any_is_not_all() {
    let any = Checks {
        any: 1,
        ..Checks::default()
    };
    flagged(&any, "Ok(v.iter().all(|x| x.id == id))", "any");
    clean(
        &any,
        &[
            "Ok(v.iter().any(|x| x.id == id))",
            "Ok(!v.iter().all(|x| x.id != id))",
            "Ok(v.iter().all(|x| x.flag == false))",
            "Ok(name.chars().all(char::is_whitespace))",
            "for x in v { if x.id == id { return Ok(true); } }\nOk(false)",
        ],
    );
    let all = Checks {
        all: 1,
        ..Checks::default()
    };
    flagged(&all, "Ok(v.iter().any(|x| x.ok))", "every");
    clean(
        &all,
        &["Ok(v.iter().all(|x| x.ok))", "Ok(!v.iter().any(|x| !x.ok))"],
    );
}

#[test]
fn and_is_not_or() {
    let and = Checks {
        and: true,
        ..Checks::default()
    };
    flagged(&and, "Ok(a.ok || b.ok)", "&&");
    clean(
        &and,
        &[
            "Ok(a.ok && b.ok)",
            "Ok(!(!a.ok || !b.ok))",
            "Ok(a.unwrap_or_else(|| b))",
            "Ok(v.ok_or_else(move || e)?)",
            "if x.is_none() || y.is_none() { return Ok(false); }\nOk(true)",
            "if x != 1 || y != 2 { return Ok(false); }\nOk(true)",
        ],
    );
    let or = Checks {
        or: true,
        ..Checks::default()
    };
    flagged(&or, "Ok(a.ok && b.ok)", "||");
    clean(&or, &["Ok(a.ok || b.ok)", "f(&&x)"]);
    // `>` inverted to `<=`: the branches were swapped.
    let ordered = Checks {
        and: true,
        bounds: [(0, Order::Above)].into(),
        ..Checks::default()
    };
    clean(
        &ordered,
        &[
            "if a <= 0 || b <= 0 { Ok(false) } else { Ok(true) }",
            "if a == 0 || b == 0 { Ok(false) } else { Ok(true) }",
        ],
    );
    flagged(&ordered, "Ok(a > 0 || b > 0)", "&&");
    let turned = Checks {
        and: true,
        turned: true,
        ..Checks::default()
    };
    clean(&turned, &["if a || b { Ok(false) } else { Ok(true) }"]);
}

#[test]
fn single_is_not_the_first_one() {
    let single = Checks {
        single: true,
        ..Checks::default()
    };
    flagged(
        &single,
        "Ok(v.iter().find(|x| x.id == id).cloned())",
        "second",
    );
    flagged(&single, "Ok(v.first().cloned())", "second");
    clean(
        &single,
        &[
            "let mut it = v.iter().filter(|x| x.id == id);\nlet first = it.next();\nif it.next().is_some() { return Err(e); }\nOk(first)",
            "let m: Vec<_> = v.iter().filter(|x| x.id == id).collect();\nif m.len() > 1 { return Err(e); }\nOk(m.first())",
            "Ok(map.get(&id).cloned())",
        ],
    );
}
