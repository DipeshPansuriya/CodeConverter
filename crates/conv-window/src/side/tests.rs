use conv_core::model::SymbolId;

use super::*;

const SOURCE: &str = "namespace Shop;\nclass Orders\n{\n    public int One() => 1;\n\n\n\n\n\n\n\n\n    public int Two(int n)\n    {\n        var key = \"FAKEKEY-1\";\n        return n;\n    }\n}\n";
const RUST: &str = "pub struct Orders;\nimpl Orders {\n    pub fn one() -> i32 {\n        1\n    }\n\n\n\n\n\n\n\n    pub fn two(n: i32) -> i32 {\n        // BE-X002: not converted. source: Orders.cs:13-17\n        // | var key = <hidden>;\n        unimplemented!(\"FAKEKEY-2 {\")\n    }\n}\n";

fn app(dir: &Path) -> Left {
    std::fs::write(dir.join("Orders.cs"), SOURCE).unwrap();
    std::fs::write(dir.join("orders.rs"), RUST).unwrap();
    std::fs::create_dir_all(dir.join(".converter")).unwrap();
    let symbol = CSharp
        .index(&SourceFile::new("Orders.cs", SOURCE))
        .value
        .symbols
        .into_iter()
        .find(|s| s.name == "Two")
        .unwrap()
        .id;
    let entry = NameEntry {
        source_path: "Orders.cs".into(),
        symbol: Some(SymbolId(symbol.0.clone())),
        source_name: "Two".into(),
        kind: conv_core::model::SymbolKind::Method,
        output_path: "orders.rs".into(),
        output_module: Vec::new(),
        output_name: "two".into(),
        rule: conv_core::model::Code::new("BE-N001"),
        reason: None,
    };
    let map = NameMap {
        entries: vec![entry],
    };
    std::fs::write(
        dir.join(".converter/name-map.json"),
        serde_json::to_string(&map).unwrap(),
    )
    .unwrap();
    Left {
        name: "Orders.Two".into(),
        symbol: symbol.0,
        source_path: "Orders.cs".into(),
        output_path: "orders.rs".into(),
        written: false,
        title: "Database code",
        what: "Your database stays as it is.",
    }
}

fn marked(side: &Side) -> String {
    side.lines[side.mark.clone()].join("\n")
}

#[test]
fn both_sides_open_at_the_function_mark_it_and_say_why_it_is_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let left = app(tmp.path());
    let (old, values) = old(tmp.path(), &left);
    assert!(old.first > Some(1), "opens at the function, not at the top");
    assert!(
        marked(&old).starts_with("    public int Two"),
        "{}",
        marked(&old)
    );
    assert!(marked(&old).ends_with('}'));
    let new = new(tmp.path(), &left, &values);
    assert!(
        marked(&new).starts_with("    pub fn two"),
        "{}",
        marked(&new)
    );
    assert!(marked(&new).contains("// Not written yet: Database code."));
    assert!(
        new.note
            .as_deref()
            .unwrap()
            .starts_with("Not written yet: Database code.")
    );
    assert_eq!(
        new.mark.len(),
        4,
        "no gap where comments stood: {}",
        marked(&new)
    );
    for line in old.lines.iter().chain(&new.lines) {
        assert!(!line.contains("FAKEKEY"), "{line}");
    }
}

#[test]
fn a_file_that_cannot_be_read_surely_shows_no_code_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let left = app(tmp.path());
    std::fs::write(tmp.path().join("Orders.cs"), "class {{{ \"FAKEKEY-1\"").unwrap();
    let (old, _) = old(tmp.path(), &left);
    assert!(old.lines.is_empty());
    assert!(old.note.unwrap().contains("none of its code is shown"));
}

#[test]
fn real_code_is_not_called_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let left = app(tmp.path());
    std::fs::write(
        tmp.path().join("orders.rs"),
        "pub struct Orders;\nimpl Orders {\n    pub fn two(n: i32) -> i32 {\n        n\n    }\n}\n",
    )
    .unwrap();
    let new = new(tmp.path(), &left, &[]);
    let said = format!("{}\n{}", new.note.unwrap(), new.lines.join("\n"));
    assert!(!said.contains("Not written yet"), "{said}");
    assert!(said.contains("Left for you"), "{said}");
}
