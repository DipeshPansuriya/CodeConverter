use conv_core::llm::shown_to_model;
use conv_core::model::{Hole, SymbolId};
use tree_sitter::{Parser, Tree};

use super::*;

/// Every value here is made up.
const SHAPES: &str = r####"class A {
    const string Head = "x";
    string F(string t, int n) {
        // password is Zz-comment-marker
        var a = "Zz-normal-marker";
        var b = """
            Zz-raw-multi
            second Zz-raw-line
            """;
        var c = @"Zz-verbatim-first
Zz-verbatim-second";
        var d = @"C:\"; var password = "Zz-after-slash";
        var e = @"Zz-say ""Zz-doubled"" end";
        var password =
            "Zz-line-below";
        var passphrase = "correct Zz horse battery";
        var pwd = "Zq9";
        var f = "Zz-con" + "Zz-cat";
        var g = $"Zz-inter {t} Zz-tail{n:N2}";
        var pin = 907531;
        var h = $@"Zz-both ""x"" {t}";
        var i = $"""Zz-rawinter {t}""";
        if (t == """Zz-raw-one""") return "Zz-return";
        #region Zz-region-marker
        #endregion
        /* Zz-block
           marker */
        return t + 'q' + ", " + n.ToString("yyyy-MM-dd") + "" + 100 + "Zz-中文-escape\u0041";
    }
}
"####;

fn parsed(text: &str) -> Tree {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .unwrap();
    parser.parse(text, None).unwrap()
}

fn method<'t>(tree: &'t Tree) -> Node<'t> {
    let mut work = vec![tree.root_node()];
    while let Some(node) = work.pop() {
        if node.kind() == "method_declaration" {
            return node;
        }
        work.extend((0..node.child_count()).rev().filter_map(|i| node.child(i)));
    }
    panic!("no method");
}

fn hole(text: &str) -> Hole {
    let tree = parsed(text);
    let node = method(&tree);
    let (source, literals) = of(
        text,
        lexical::read(text).ok().as_ref(),
        node,
        node.byte_range(),
    )
    .expect("readable");
    Hole {
        symbol: SymbolId::new("A.cs", "A.F", 2),
        source_path: "A.cs".into(),
        output_path: "src/a.rs".into(),
        language: "csharp".into(),
        source,
        signature: "fn f(t: String, n: i32) -> String".into(),
        context: vec![],
        keep_names: vec![],
        rules: vec![],
        facts: Default::default(),
        literals: Some(literals),
    }
}

#[test]
fn no_text_comment_or_secret_number_of_any_shape_reaches_the_prompt() {
    let sent = shown_to_model(&hole(SHAPES), &[]).unwrap();
    for hidden in ["Zz", "Zq9", "correct", "horse", "907531", "C:"] {
        assert!(!sent.contains(hidden), "{hidden}: {sent}");
    }
    for shown in [
        "yyyy-MM-dd",
        "'q'",
        "100",
        ":N2",
        "__SECRET_1__",
        "var passphrase =",
    ] {
        assert!(sent.contains(shown), "{shown}: {sent}");
    }
}

#[test]
fn the_decoded_value_is_what_c_sharp_means() {
    let hole = hole(SHAPES);
    let values: Vec<&str> = hole
        .literals
        .as_ref()
        .unwrap()
        .iter()
        .filter_map(|l| l.value.as_deref())
        .collect();
    for value in [
        "Zz-raw-multi\nsecond Zz-raw-line",
        "Zz-verbatim-first\nZz-verbatim-second",
        "C:\\",
        "Zz-say \"Zz-doubled\" end",
        "Zz-inter ",
        " Zz-tail",
        "Zz-both \"x\" ",
        "Zz-rawinter ",
        "Zz-中文-escapeA",
        "907531",
    ] {
        assert!(values.contains(&value), "{value:?} of {values:?}");
    }
    assert_eq!(number("12_000UL").as_deref(), Some("12000"));
    assert_eq!(number("0x1Fu").as_deref(), Some("0x1f"));
    assert_eq!(number(".5m").as_deref(), Some("0.5"));
    assert_eq!(number("2f").as_deref(), Some("2.0"));
    assert_eq!(unescaped("\\uD83D\\uDE00").as_deref(), Some("\u{1f600}"));
    assert_eq!(unescaped("\\q"), None);
}

#[test]
fn a_comment_for_the_output_holds_no_text_and_says_where_to_read_it() {
    let tree = parsed(SHAPES);
    let node = method(&tree);
    let shown = for_comment(
        SHAPES,
        lexical::read(SHAPES).ok().as_ref(),
        node,
        node.byte_range(),
        "A.cs",
    )
    .unwrap();
    for hidden in ["Zz", "Zq9", "correct", "907531", "yyyy"] {
        assert!(!shown.contains(hidden), "{hidden}: {shown}");
    }
    assert!(
        shown.contains("var a = \"<hidden, see A.cs:5>\";"),
        "{shown}"
    );
    assert!(shown.contains("/* <hidden, see A.cs:4> */"), "{shown}");
    assert!(shown.contains("100"), "{shown}");
    assert!(!shown.contains("__SECRET_"), "{shown}");
}

#[test]
fn a_function_that_cannot_be_read_for_sure_gives_nothing() {
    for text in [
        "class A { void F() { var a = \"open; } }",
        "class A { void F() {\n#if X\nvar a = 1;\n#endif\n} }",
    ] {
        let tree = parsed(text);
        let mut work = vec![tree.root_node()];
        while let Some(node) = work.pop() {
            if node.kind() == "class_declaration" {
                assert!(
                    of(
                        text,
                        lexical::read(text).ok().as_ref(),
                        node,
                        node.byte_range()
                    )
                    .is_none(),
                    "{text}"
                );
            }
            work.extend((0..node.child_count()).filter_map(|i| node.child(i)));
        }
    }
}
