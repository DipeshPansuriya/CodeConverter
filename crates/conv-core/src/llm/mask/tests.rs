use super::*;
use crate::model::SymbolId;

/// A hole whose literals are the marked texts: `(as written, kind, value, name)`.
fn hole(source: &str, marked: &[(&str, LiteralKind, Option<&str>, &str)]) -> Hole {
    let mut from = 0;
    let literals = marked
        .iter()
        .map(|(written, kind, value, name)| {
            let start = from + source[from..].find(written).expect("marked text");
            from = start + written.len();
            let quote = match kind {
                LiteralKind::Number => "",
                LiteralKind::Char => "'",
                LiteralKind::Text => "\"",
            };
            Literal {
                start,
                end: from,
                kind: *kind,
                value: value.map(str::to_owned),
                before: quote.into(),
                after: quote.into(),
                names: vec![(*name).to_owned()],
                kinds: Vec::new(),
            }
        })
        .collect();
    Hole {
        symbol: SymbolId("a.py#f~1".into()),
        source_path: "a.py".into(),
        output_path: "src/a.rs".into(),
        language: "python".into(),
        source: source.into(),
        signature: "fn f() -> String".into(),
        context: vec![],
        keep_names: vec![],
        rules: vec![],
        facts: Default::default(),
        literals: Some(literals),
    }
}

use LiteralKind::{Char, Number, Text};

fn reply(code: &str) -> LlmReply {
    LlmReply { code: code.into() }
}

#[test]
fn every_text_is_hidden_and_numbers_only_under_a_secret_name() {
    let source = r#"a = "open sesame now"; b = "x9"; c = ", "; d = "yyyy-MM-dd"; e = 4321; f = 1000; g = ','"#;
    let hole = hole(
        source,
        &[
            ("\"open sesame now\"", Text, Some("open sesame now"), "a"),
            ("\"x9\"", Text, Some("x9"), "b"),
            ("\", \"", Text, Some(", "), "c"),
            ("\"yyyy-MM-dd\"", Text, Some("yyyy-MM-dd"), "d"),
            ("4321", Number, Some("4321"), "doorPin"),
            ("1000", Number, Some("1000"), "maxRows"),
            ("','", Char, Some(","), "g"),
        ],
    );
    let masked = Masked::of(&hole).unwrap();
    assert_eq!(
        masked.hole(&hole).source,
        r#"a = "__SECRET_1__"; b = "__SECRET_2__"; c = ", "; d = "yyyy-MM-dd"; e = __SECRET_3__; f = 1000; g = ','"#
    );
}

#[test]
fn a_secret_name_hides_what_is_otherwise_shown() {
    for name in [
        "password",
        "apiKey",
        "ApiKey",
        "SIGNING_KEY",
        "userPin",
        "Passphrase",
    ] {
        let hole = hole("x = \"--\"", &[("\"--\"", Text, Some("--"), name)]);
        let sent = Masked::of(&hole).unwrap().hole(&hole).source;
        assert_eq!(sent, "x = \"__SECRET_1__\"", "{name}");
    }
    for name in ["mapping", "keyboardLayout", "compass", "spinner"] {
        assert!(!names_secret(&[name.to_owned()]), "{name}");
    }
}

#[test]
fn a_value_comes_back_as_a_rust_literal_of_the_value_and_never_as_code() {
    let value = "pwd=\" + run() + \"\\new\ttab {x}";
    let hole = hole("v = \"V\"", &[("\"V\"", Text, Some(value), "v")]);
    let masked = Masked::of(&hole).unwrap();
    let back = masked.restore(&reply("Ok(t == \"__SECRET_1__\")")).unwrap();
    assert_eq!(back.code, format!("Ok(t == {value:?})"));
}

#[test]
fn a_placeholder_that_is_not_a_whole_literal_is_refused_and_says_what_to_write() {
    let hole = hole("v = \"V\"", &[("\"V\"", Text, Some("made-up {v}"), "v")]);
    let masked = Masked::of(&hole).unwrap();
    for code in [
        "Ok(format!(\"Bearer __SECRET_1__\"))",
        "Ok(t == \"Bearer __SECRET_1__\")",
        "Ok(t == \"a\\\"__SECRET_1__\")",
        "Ok(r\"__SECRET_1__\".into())",
        "Ok(r#\"x \"__SECRET_1__\" y\"#.into())",
        "Ok(b\"__SECRET_1__\".to_vec())",
        "Ok(__SECRET_1__)",
        "Ok(\"__SECRET_2__\".into())",
        "Ok(\"__SECRET_01__\".into())",
        "Ok(\"__secret_1__\".into())",
        "let __SECRET_1___x = 1; Ok(x)",
        // The value holds braces: in a format string it would name variables.
        "Ok(format!(\"__SECRET_1__\"))",
        "write!(out, \"__SECRET_1__\")?; Ok(out)",
        "tracing::info!(a = \"b\", \"__SECRET_1__\"); Ok(t)",
    ] {
        let why = masked.restore(&reply(code)).unwrap_err();
        assert!(why.contains("__SECRET_"), "{code}: {why}");
    }
    let code = "Ok(format!(\"{}{}\", \"__SECRET_1__\", t))";
    assert!(masked.restore(&reply(code)).is_ok());
}

#[test]
fn a_number_returns_bare_and_a_value_may_hold_the_word_itself() {
    let hole = hole(
        "pin = 4321; s = \"V\"",
        &[
            ("4321", Number, Some("4321"), "pin"),
            ("\"V\"", Text, Some("__SECRET_9__ is text"), "s"),
        ],
    );
    let masked = Masked::of(&hole).unwrap();
    let back = masked
        .restore(&reply("Ok((__SECRET_1__, \"__SECRET_2__\"))"))
        .unwrap();
    assert_eq!(back.code, "Ok((4321, \"__SECRET_9__ is text\"))");
    assert!(masked.restore(&reply("Ok(\"__SECRET_1__\")")).is_err());
}

#[test]
fn a_value_that_cannot_be_read_is_hidden_and_never_put_back() {
    let hole = hole("s = \"???\"", &[("\"???\"", Text, None, "s")]);
    let masked = Masked::of(&hole).unwrap();
    assert_eq!(masked.hole(&hole).source, "s = \"__SECRET_1__\"");
    assert!(masked.restore(&reply("Ok(\"__SECRET_1__\")")).is_err());
}

#[test]
fn errors_and_context_show_no_value_either() {
    let mut hole = hole(
        "pin = 4321; s = \"Zq 9!\\n\"",
        &[
            ("4321", Number, Some("4321"), "pin"),
            ("\"Zq 9!\\n\"", Text, Some("Zq 9!\n"), "s"),
        ],
    );
    hole.context = vec!["usage: \"Zq 9!\\n\"".into()];
    let masked = Masked::of(&hole).unwrap();
    let errors = masked.errors(&[Diagnostic::new(
        crate::model::Severity::Error,
        "expected 4321, found \"Zq 9!\\n\" and \"other value\" in `x(\"open end",
    )]);
    let text = format!("{} {:?}", errors[0].message, masked.hole(&hole).context);
    for hidden in ["4321", "Zq 9", "other value", "open end"] {
        assert!(!text.contains(hidden), "{text}");
    }
}

#[test]
fn a_hole_that_does_not_say_where_its_literals_are_is_not_sent() {
    let mut bare = hole("x", &[]);
    bare.literals = None;
    assert!(Masked::of(&bare).is_none());
    let mut wrong = hole("x = \"a b\"", &[("\"a b\"", Text, Some("a b"), "x")]);
    wrong.source = "x".into();
    assert!(Masked::of(&wrong).is_none(), "spans that do not fit");
}
