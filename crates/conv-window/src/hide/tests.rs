use super::*;

/// Every way C# writes a text, and every kind of comment; the keys are made up.
const CSHARP: &str = r####"// FAKEKEY-LINE1
/* FAKEKEY-BLOCK2 " */
#region FAKEKEY-REGION3
class Keys
{
    /// <summary>FAKEKEY-DOC4</summary>
    void M(string name)
    {
        var a = "FAKEKEY-PLAIN5 // not a comment";
        var b = @"FAKEKEY-VERB6 "" FAKEKEY-VERB7";
        var c = """FAKEKEY-RAW8 "inner" FAKEKEY-RAW9""";
        var d = """
            FAKEKEY-RAWLINE10
            """;
        var e = $"FAKEKEY-INT11 {name + "FAKEKEY-HOLE12"} FAKEKEY-INT13";
        var f = $@"FAKEKEY-INTV14 {name} ""FAKEKEY-INTV15""";
        var g = $$"""FAKEKEY-INTR16 {{name}} "FAKEKEY-INTR17" """;
        var h = @$"FAKEKEY-VINT18 {name}";
        var i = "FAKEKEY-UTF19"u8;
        var j = 'Z';
        var apiKey = 987654321;
        var k = name; // FAKEKEY-END20
        var l = x /* FAKEKEY-MID21 */ + 1;
#if false
        FAKEKEY_OFF22();
#endif
    }
}
"####;

#[test]
fn no_text_and_no_comment_of_the_c_sharp_is_shown() {
    let shown = csharp("Keys.cs", CSHARP).expect("the file is readable");
    for key in ["FAKEKEY", "'Z'", "987654321"] {
        assert!(!shown.text.contains(key), "{key} in:\n{}", shown.text);
    }
    assert_eq!(shown.text.lines().count(), CSHARP.lines().count());
    assert!(shown.text.contains("void M(string name)"));
}

#[test]
fn a_file_the_parser_cannot_read_surely_shows_no_code() {
    assert!(csharp("B.cs", "class {{{ var a = \"FAKEKEY-1\"").is_none());
    assert!(csharp("B.cs", "class A { string S = \"FAKEKEY-2; }").is_none());
}

#[test]
fn the_rust_side_hides_the_same_values() {
    let old = csharp("Keys.cs", CSHARP).unwrap();
    let rust = r####"// FAKEKEY-LINE1
/* outer /* FAKEKEY-BLOCK2 */ still */
fn m<'a>(name: &'a str) {
    let a = "FAKEKEY-PLAIN5 \" FAKEKEY-ESC";
    let c = r#"FAKEKEY-RAW8 "inner" FAKEKEY-RAW9"#;
    let d = br"FAKEKEY-BYTES";
    let e = format!("FAKEKEY-INT11 {name}");
    let j = 'Z';
    let q = '\'';
    let api_key = 987654321_i64;
    let port = 80;
}
"####;
    let shown = rust_code(rust, &old.values).expect("readable");
    for key in ["FAKEKEY", "'Z'", "987654321"] {
        assert!(!shown.contains(key), "{key} in:\n{shown}");
    }
    assert!(shown.contains("fn m<'a>(name: &'a str)"));
    assert!(shown.contains("let port = 80;"));
    assert!(rust_code("let a = \"FAKEKEY", &old.values).is_none());
    assert!(rust_code("/* FAKEKEY", &old.values).is_none());
}

/// What the parser passes over without a word: it gives no literal for any
/// branch but the first, and calls the file whole.
#[test]
fn nothing_of_a_conditional_branch_is_shown() {
    for code in [
        "class C { void M() {\n#if A\n var a = \"FAKEKEY1\";\n#elif B\n var b = \"FAKEKEY2\";\n#else\n var c = \"FAKEKEY3\"; // FAKEKEY4\n var apiKey = 123456789;\n#endif\n } }",
        "class C {\n#if A\n string a = \"FAKEKEY1\";\n#else\n string c = \"FAKEKEY3\";\n#endif\n }",
        "class C { void M() {\n#if A\n#if B\n var a = 1;\n#else\n var b = \"FAKEKEY1\";\n#endif\n#else\n var c = \"FAKEKEY2\";\n#endif\n } }",
        "class C { void M() {\n var x =\n#if A\n \"FAKEKEY1\";\n#else\n \"FAKEKEY2\";\n#endif\n } }",
        "class C {\n#if A\n#else\n the FAKEKEY1 is 123456789\n#endif\n }",
        "var a = 1;\n#if A\nvar b = \"FAKEKEY1\";\n#else\nvar c = \"FAKEKEY2\";\n#endif\n",
        "\u{feff}# if A\n# else\nvar c = \"FAKEKEY2\";\n# endif\n",
    ] {
        let Some(shown) = csharp("A.cs", code) else {
            continue;
        };
        for key in ["FAKEKEY", "123456789"] {
            assert!(!shown.text.contains(key), "{key} in:\n{}", shown.text);
        }
        assert_eq!(shown.text.lines().count(), code.lines().count());
    }
    let shown = csharp(
        "A.cs",
        "class C {\n int Kept;\n#if A\n#else\n int Pin = 123456789;\n#endif\n}",
    )
    .expect("readable");
    assert!(shown.text.contains("int Kept;"), "{}", shown.text);
    assert!(shown.text.contains(NOT_SHOWN), "{}", shown.text);
    assert!(shown.values.contains(&"123456789".to_owned()));
}

#[test]
fn a_directive_written_inside_a_text_is_text() {
    let code = "class C {\n string S = \"\"\"\n#if FAKEKEY1\n#else\n FAKEKEY2\n#endif\n \"\"\";\n int Kept;\n}";
    let shown = csharp("A.cs", code).expect("readable");
    assert!(!shown.text.contains("FAKEKEY"), "{}", shown.text);
    assert!(shown.text.contains("int Kept;"), "{}", shown.text);
}

#[test]
fn what_cannot_be_read_twice_the_same_way_shows_no_code() {
    for code in [
        // A text over lines inside a branch: it can swallow the `#endif`.
        "class C {\n#if A\n string s = \"\"\"\n#endif\n FAKEKEY1\n \"\"\";\n}",
        "class C {\n#if A\n#else\n /* FAKEKEY1\n#endif\n }",
        // A line end that is not the usual one can hide a directive.
        "class C {\r#if A\r#else\rFAKEKEY1\r#endif\r}",
        // A hole of a raw text with its own quotes.
        "class C { string s = $\"\"\"\n {$\"\"\"FAKEKEY1\"\"\"} FAKEKEY2\n \"\"\"; }",
        // One parse error.
        "class C { void M( { var a = \"FAKEKEY1\"; } }",
    ] {
        let shown = csharp("A.cs", code).map(|s| s.text);
        assert!(
            shown.as_ref().is_none_or(|t| !t.contains("FAKEKEY")),
            "{shown:?}"
        );
    }
}
