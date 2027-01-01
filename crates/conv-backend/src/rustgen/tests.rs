use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use conv_core::convert::Converter;
use conv_core::fsio::OutputFolder;
use conv_core::model::{
    CheckCommand, CommandOutput, FileIndex, FunctionResult, NameMap, Options, Outcome, OutputFile,
    Part, Plan, Severity, SourceFile, Status, Symbol, SymbolId, SymbolKind,
};
use conv_core::verify::{CHECK_TIMEOUT, Check, Verified, Verify, verify};

use super::*;
use crate::csharp::CSharp;
use crate::rustgen::routes::routes_file_with;

fn options() -> Options {
    Options {
        name: "shop-rs".into(),
        llm: false,
    }
}

fn parse(sources: &[(&str, &str)]) -> Vec<FileIndex> {
    sources
        .iter()
        .map(|(path, text)| CSharp.index(&SourceFile::new(*path, *text)).value)
        .collect()
}

fn planned(sources: &[(&str, &str)]) -> Outcome<Plan> {
    plan(&parse(sources), &options())
}

/// Every case of the brief in one project.
const HARD: &[(&str, &str)] = &[
    (
        "Program.cs",
        "var builder = 1;\npublic partial class Program { }",
    ),
    (
        "Tools/Program.cs",
        "class Program { static void Main() { } }",
    ),
    (
        "type.cs",
        "public class Type2 { public int type; public void match() { } public void self() { } public void @ref() { } }",
    ),
    ("self.cs", "public class Selfish { }"),
    ("Startup.Auth.cs", "public class StartupAuth { }"),
    ("Startup_Auth.cs", "public class Startup_Auth2 { }"),
    ("2fa.cs", "public class TwoFactor { }"),
    (
        "Überweisung.cs",
        "public class Überweisung { public void Prüfen() { } }",
    ),
    ("User.cs", "public class User { }"),
    ("user.cs", "public class user_lower { }"),
    ("user_2.cs", "public class Real2 { }"),
    ("mod.cs", "public class Mod { }"),
    ("Main.cs", "public class MainThing { }"),
    ("conv_runtime.cs", "public class Mine { }"),
    ("Folder.cs", "public class Folder { }"),
    ("Folder/Inner.cs", "public class Inner { }"),
    ("Folder/Helper.Text.cs", "public class HelperText { }"),
    ("Case.cs", "public class Case { }"),
    ("case/Deep.cs", "public class Deep { }"),
    ("Models/A.cs", "public class A { }"),
    ("models/B.cs", "public class B { }"),
    ("serde/S.cs", "public class S { }"),
    ("My.Lib/2x/Z.cs", "public class Z { }"),
    (
        "Create.cs",
        "public class Create { public record Command(string Name); public class Handler { public void Handle(Command c) { } private static class Validator { public static void Check() { } } } }",
    ),
    ("Create/Command.cs", "public class Command { }"),
    (
        "Tools2.cs",
        "public class Tools { public class Inner { } }\npublic class Box2 { public int Size; public class Lid { } }",
    ),
    (
        "Over.cs",
        "public class Over { public Over() { } public Over(int a) { } public void Add() { } public void Add(int a) { } public void Add_2() { } public static Over operator +(Over a, Over b) => a; public static Over operator -(Over a, Over b) => a; public static implicit operator int(Over o) => 0; ~Over() { } public int this[int i] => i; }",
    ),
    (
        "Parts/Big.cs",
        "public partial class Big { public void Run() { } }",
    ),
    (
        "Parts/Big.Extra.cs",
        "public partial class Big { public void Run(int x) { } }",
    ),
    (
        "Same.cs",
        "public class Result { } public class Result<T> { }",
    ),
    (
        "Ref/One.cs",
        "public class One { public Two Next() => null; }",
    ),
    (
        "Ref/Two.cs",
        "public class Two { public One Back; public Three Down; }",
    ),
    ("Ref/Three.cs", "public class Three { }"),
    (
        "Ref/Four.cs",
        "public class Four { public List<One> Items; }",
    ),
    (
        "Kinds.cs",
        "public interface IRepo { void Find(); }\npublic enum Color { Red, Self }",
    ),
];

fn entry<'a>(plan: &'a Plan, path: &str, symbol: &str) -> &'a conv_core::model::NameEntry {
    plan.names
        .entries
        .iter()
        .find(|e| {
            e.source_path == path
                && match &e.symbol {
                    None => symbol.is_empty(),
                    Some(id) => id.0 == format!("{path}#{symbol}"),
                }
        })
        .unwrap_or_else(|| panic!("no entry {path}#{symbol}"))
}

fn file_of<'a>(plan: &'a Plan, path: &str) -> &'a str {
    &entry(plan, path, "").output_path
}

/// No two files on one path of a case-blind disk, and no two symbols on one
/// name. Parts of a partial class are one type.
fn assert_no_clash(plan: &Plan) {
    let mut files = BTreeSet::new();
    for e in plan.names.entries.iter().filter(|e| e.symbol.is_none()) {
        assert!(
            files.insert(e.output_path.to_lowercase()),
            "two files at {}",
            e.output_path
        );
    }
    let layout = Layout::new(plan);
    let mut seen = BTreeMap::new();
    for file in &plan.files {
        for symbol in &file.symbols {
            let e = entry(plan, &file.path, symbol.id.0.rsplit_once('#').unwrap().1);
            if symbol.kind == SymbolKind::Accessor && symbol.name == "get" {
                continue;
            }
            let owner = symbol
                .parent
                .as_ref()
                .filter(|_| symbol.kind != SymbolKind::Endpoint)
                .map(|p| layout.type_path(p).unwrap());
            let key = (
                owner.clone().unwrap_or_else(|| e.output_path.clone()),
                if owner.is_some() {
                    Vec::new()
                } else {
                    e.output_module.clone()
                },
                e.output_name.clone(),
            );
            if let Some(other) = seen.insert(key, symbol.id.clone()) {
                assert!(
                    symbol.modifiers.iter().any(|m| m == "partial"),
                    "{} and {} both become {}",
                    other.0,
                    symbol.id.0,
                    e.output_name
                );
            }
        }
    }
    let mut names = BTreeSet::new();
    assert!(plan.names.unexplained_renames().is_empty());
    for e in &plan.names.entries {
        assert!(names.insert((e.source_path.clone(), e.symbol.clone())));
    }
}

#[test]
fn files_get_safe_and_distinct_names() {
    let plan = planned(HARD).value;
    assert_no_clash(&plan);
    for (source, output) in [
        ("Program.cs", "src/main.rs"),
        ("Tools/Program.cs", "src/Tools/Program.rs"),
        ("type.cs", "src/type.rs"),
        ("Startup.Auth.cs", "src/Startup.Auth.rs"),
        ("2fa.cs", "src/2fa.rs"),
        ("Überweisung.cs", "src/Überweisung.rs"),
        ("User.cs", "src/User.rs"),
        ("user.cs", "src/user_3.rs"),
        ("user_2.cs", "src/user_2.rs"),
        ("mod.cs", "src/mod_.rs"),
        ("Main.cs", "src/Main_2.rs"),
        ("conv_runtime.cs", "src/conv_runtime_2.rs"),
        ("models/B.cs", "src/models_2/B.rs"),
    ] {
        assert_eq!(file_of(&plan, source), output, "{source}");
    }
    let renamed = entry(&plan, "user.cs", "");
    assert_eq!(renamed.output_name, "user_3");
    assert_eq!(renamed.rule.0, "BE-W001");
    assert!(renamed.reason.is_some());
}

#[test]
fn modules_are_declared_where_rust_looks_for_them() {
    let plan = planned(HARD).value;
    let layout = Layout::new(&plan);
    let main = layout.mod_lines("src/main.rs");
    for line in [
        "pub mod r#type;\n",
        "#[path = \"self.rs\"]\npub mod self_;\n",
        "#[path = \"Startup.Auth.rs\"]\npub mod Startup_Auth_2;\n",
        "#[path = \"2fa.rs\"]\npub mod _2fa;\n",
        "#[path = \"Überweisung.rs\"]\npub mod Überweisung;\n",
        "#[path = \"serde/mod.rs\"]\npub mod serde_2;\n",
        "#[path = \"My.Lib/mod.rs\"]\npub mod My_Lib;\n",
        "#[path = \"case/mod.rs\"]\npub mod case;\n",
        "#[path = \"Case.rs\"]\npub mod Case;\n",
    ] {
        assert!(main.contains(line), "{line} not in\n{main}");
    }
    // `Folder.cs` declares what is in `Folder/`, from the folder it is in.
    let folder = layout.mod_lines("src/Folder.rs");
    assert!(folder.contains("#[path = \"Folder/Helper.Text.rs\"]\npub mod Helper_Text;\n"));
    assert!(folder.contains("#[path = \"Folder/Inner.rs\"]\npub mod Inner;\n"));
    // A child module may not take the name of a type in the same file.
    let create = layout.mod_lines("src/Create.rs");
    assert!(create.contains("#[path = \"Create/Command.rs\"]\npub mod Command_2;\n"));
    assert!(layout.mod_lines("src/Ref/One.rs").is_empty());
}

#[test]
fn symbols_get_safe_names_with_reasons() {
    let out = planned(HARD);
    let plan = out.value;
    let name = |path: &str, symbol: &str| entry(&plan, path, symbol).output_name.clone();
    assert_eq!(name("type.cs", "Type2.type~1"), "r#type");
    assert_eq!(name("type.cs", "Type2.match~1"), "r#match");
    assert_eq!(name("type.cs", "Type2.self~1"), "self_");
    assert_eq!(name("type.cs", "Type2.@ref~1"), "r#ref");
    assert_eq!(name("Überweisung.cs", "Überweisung.Prüfen~1"), "Prüfen");
    assert_eq!(name("Kinds.cs", "Color.Self~1"), "Self_");
    assert_eq!(name("Over.cs", "Over.Over~1"), "new");
    assert_eq!(name("Over.cs", "Over.Over~2"), "new_2");
    assert_eq!(name("Over.cs", "Over.Add~1"), "Add");
    // `Add_2` is taken by a real method, so the overload moves on.
    assert_eq!(name("Over.cs", "Over.Add_2~1"), "Add_2");
    assert_eq!(name("Over.cs", "Over.Add~2"), "Add_3");
    assert_eq!(name("Over.cs", "Over.operator +~1"), "operator__");
    assert_eq!(name("Over.cs", "Over.operator -~1"), "operator___2");
    assert_eq!(
        name("Over.cs", "Over.implicit operator int~1"),
        "implicit_operator_int"
    );
    assert_eq!(name("Over.cs", "Over.~Over~1"), "_Over");
    assert_eq!(name("Over.cs", "Over.this[]~1"), "this__");
    assert_eq!(name("Parts/Big.cs", "Big.Run~1"), "Run");
    assert_eq!(name("Parts/Big.Extra.cs", "Big.Run~1"), "Run_2");
    assert_eq!(name("Same.cs", "Result~1"), "Result");
    assert_eq!(name("Same.cs", "Result~2"), "Result_2");
    let w001 = out
        .diagnostics
        .iter()
        .filter(|d| d.code.as_ref().is_some_and(|c| c.0 == "BE-W001"));
    assert!(w001.clone().any(|d| {
        d.symbol
            .as_ref()
            .is_some_and(|s| s.0 == "Over.cs#Over.Add~2")
    }));
    assert!(w001.clone().all(|d| d.location.is_some()));
}

#[test]
fn nested_classes_follow_rule_2_3() {
    let plan = planned(HARD).value;
    let place = |path: &str, symbol: &str| {
        let e = entry(&plan, path, symbol);
        (e.output_module.join("::"), e.output_name.clone())
    };
    let at = |module: &str, name: &str| (module.to_owned(), name.to_owned());
    assert_eq!(place("Create.cs", "Create.Command~1"), at("", "Command"));
    assert_eq!(place("Create.cs", "Create.Handler~1"), at("", "Handler"));
    assert_eq!(
        place("Create.cs", "Create.Handler.Validator~1"),
        at("Handler_nested", "Validator")
    );
    assert_eq!(
        place("Create.cs", "Create.Handler.Validator.Check~1"),
        at("Handler_nested", "Check")
    );
    assert_eq!(place("Tools2.cs", "Tools.Inner~1"), at("Tools", "Inner"));
    assert_eq!(place("Tools2.cs", "Box2.Lid~1"), at("Box2_nested", "Lid"));

    let layout = Layout::new(&plan);
    let id = |s: &str| SymbolId(s.into());
    assert!(!layout.writes_struct(&id("Create.cs#Create~1")));
    assert!(!layout.writes_struct(&id("Tools2.cs#Tools~1")));
    assert!(layout.writes_struct(&id("Tools2.cs#Box2~1")));
    assert_eq!(
        layout.type_path(&id("Create.cs#Create.Handler.Validator~1")),
        Some("crate::Create::Handler_nested::Validator".into())
    );
}

#[test]
fn use_paths_between_files() {
    let plan = planned(HARD).value;
    let layout = Layout::new(&plan);
    let id = |s: &str| SymbolId(s.into());
    assert_eq!(
        layout.uses(
            "src/Ref/Four.rs",
            &[
                id("Ref/One.cs#One~1"),
                id("Ref/Four.cs#Four~1"),
                id("Ref/One.cs#One~1")
            ]
        ),
        ["use crate::Ref::One::One;"]
    );
    // The home of a partial class is the file with its name.
    assert_eq!(
        layout.type_path(&id("Parts/Big.Extra.cs#Big~1")),
        Some("crate::Parts::Big::Big".into())
    );
    assert_eq!(
        layout.handler_name(&id("Over.cs#Over.Add~2")),
        Some("route_Over_Add_3")
    );
    // A short name that is taken, here or twice, gets no `use`.
    assert!(
        layout
            .uses("src/Create.rs", &[id("Create/Command.cs#Command~1")])
            .is_empty()
    );
}

#[test]
fn batches_put_dependencies_first_and_survive_cycles() {
    let plan = planned(HARD).value;
    let level = |path: &str| {
        plan.batches
            .iter()
            .position(|b| b.iter().any(|p| p == path))
            .unwrap_or_else(|| panic!("{path} is in no batch"))
    };
    assert!(level("Ref/Three.cs") < level("Ref/Two.cs"));
    assert_eq!(level("Ref/One.cs"), level("Ref/Two.cs"));
    assert!(level("Ref/Two.cs") < level("Ref/Four.cs"));
    assert!(level("Parts/Big.cs") < level("Parts/Big.Extra.cs"));
    assert_eq!(plan.batches.iter().flatten().count(), plan.files.len());
}

#[test]
fn a_long_chain_of_files_does_not_overflow() {
    let sources: Vec<(String, String)> = (0..20_000)
        .map(|i| {
            (
                format!("C{i:05}.cs"),
                format!("class C{i} {{ C{} next; }}", i + 1),
            )
        })
        .collect();
    let borrowed: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    assert_eq!(planned(&borrowed).value.batches.len(), 20_000);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let mut files = parse(HARD);
    let first = plan(&files, &options()).value;
    files.reverse();
    let second = plan(&files, &options()).value;
    assert_eq!(first.names, second.names);
    assert_eq!(first.batches, second.batches);
    assert_eq!(scaffold(&first).value, scaffold(&second).value);
}

fn text_of<'a>(files: &'a [OutputFile], path: &str) -> &'a str {
    &files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("no {path}"))
        .parts[0]
        .text
}

#[test]
fn scaffold_of_the_mini_fixture() {
    let plan = plan(&mini_fixture(), &options()).value;
    assert_no_clash(&plan);
    let files = scaffold(&plan).value;
    insta::assert_snapshot!("cargo_toml", text_of(&files, "Cargo.toml"));
    insta::assert_snapshot!("main_rs", text_of(&files, "src/main.rs"));
    insta::assert_snapshot!(
        "conv_routes_rs",
        files
            .iter()
            .find(|f| f.path == "src/conv_routes.rs")
            .unwrap()
            .render()
            .text
    );
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    insta::assert_snapshot!("paths", paths.join("\n"));
}

/// Rule book section 6: the runtime is copied exactly; the JSON writer follows.
#[test]
fn the_runtime_is_the_one_in_the_rule_book() {
    let book = include_str!("../../../../docs/CONVERSION_RULES.md");
    let start = book.find("use axum::Json;").unwrap();
    let end = start + book[start..].find("\n```").unwrap() + 1;
    let plan = planned(&[]).value;
    assert_eq!(
        text_of(&scaffold(&plan).value, "src/conv_runtime.rs"),
        format!(
            "{}{}",
            &book[start..end],
            include_str!("templates/conv_json.rs")
        )
    );
}

#[test]
fn a_project_name_cargo_refuses_is_changed() {
    let files = parse(&[]);
    for (given, used) in [
        ("My Shop.Api-rs", "My-Shop-Api-rs"),
        ("2fa-rs", "app-2fa-rs"),
        ("test", "test-app"),
        ("axum", "axum-app"),
        ("", "app"),
    ] {
        let plan = plan(
            &files,
            &Options {
                name: given.into(),
                llm: false,
            },
        )
        .value;
        let out = scaffold(&plan);
        assert!(text_of(&out.value, "Cargo.toml").contains(&format!("name = \"{used}\"\n")));
        assert_eq!(out.diagnostics.len(), 1, "{given}");
    }
}

const TYPES: &str = r#"var app = 1;
app.MapGet("/todos", () => new Todo(1, "a"));
app.Run();
record Todo(int Id, string Title);
public partial class Program { }
class Store { public Store() { } public void Add() { } public int Count { get => 1; } class Key { void Use() { } } }
class Tools { public class Deeper { public class Inner { void Run() { } } } }
enum Color { Red, Green }
interface IClock { void Now(); }
"#;

#[test]
fn types_of_the_entry_file_go_to_their_own_file() {
    let out = planned(&[("Program.cs", TYPES)]);
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    let plan = out.value;
    for symbol in [
        "Todo~1",
        "Program~1",
        "Store~1",
        "Store.Add~1",
        "Color.Red~1",
    ] {
        assert_eq!(
            entry(&plan, "Program.cs", symbol).output_path,
            "src/Program_types.rs",
            "{symbol}"
        );
    }
    assert_eq!(file_of(&plan, "Program.cs"), "src/main.rs");
    let files = scaffold(&plan).value;
    assert!(text_of(&files, "src/main.rs").contains("pub mod Program_types;\n"));
    assert_eq!(
        Layout::new(&plan).type_path(&SymbolId("Program.cs#Todo~1".into())),
        Some("crate::Program_types::Todo".into())
    );
    // A source file of that name keeps it.
    let taken = planned(&[
        ("Program.cs", TYPES),
        ("Program_types.cs", "class Mine { }"),
    ])
    .value;
    assert_eq!(file_of(&taken, "Program_types.cs"), "src/Program_types.rs");
    assert_eq!(
        entry(&taken, "Program.cs", "Todo~1").output_path,
        "src/Program_types_2.rs"
    );
}

#[test]
fn stub_text_follows_rule_book_section_4() {
    let text = "class UserService {\n    public string Report(int month) {\n\tlock (_gate) { return Build(month); } // \u{202E}x\r\n    }\n}\n";
    let file = SourceFile::new("Services/UserService.cs", text);
    let index = CSharp.index(&file).value;
    let span = index.symbols[1].span;
    let stub = stub(
        "BE-X001",
        "pub fn Report(&self, month: i32) -> AppResult<String>",
        "UserService.Report{}",
        &file,
        &span,
        &text[span.start_byte..span.end_byte],
        4,
    );
    assert_eq!(
        stub,
        concat!(
            "    pub fn Report(&self, month: i32) -> AppResult<String> {\n",
            "        // BE-X001: not converted. source: Services/UserService.cs:2-4\n",
            "        // | public string Report(int month) {\n",
            "        // | \tlock (_gate) { return Build(month); } // \\u{202e}x\n",
            "        // |     }\n",
            "        unimplemented!(\"BE-X001: UserService.Report{{}} not converted\")\n",
            "    }\n",
        )
    );
}

fn route(path: &str, verb: Verb, handler: &str) -> Route {
    Route {
        path: path.into(),
        verb,
        handler: handler.into(),
        part: Part::function(
            SymbolId(format!("A.cs#C.{handler}~1")),
            format!("async fn {handler}() {{}}\n"),
            format!("async fn {handler}() {{ unimplemented!() }}\n"),
        ),
    }
}

fn sample_routes() -> Vec<Route> {
    vec![
        route("/api/Users/{p2}", Verb::Delete, "remove"),
        route("/api/Users/{p2}", Verb::Get, "one"),
        route("/api/Users/{p2}", Verb::Get, "slug"),
        route("/api/Users", Verb::Any, "rest"),
        route("/api/Users", Verb::Post, "add"),
        route("/files/{p1}", Verb::Get, "file"),
        route("/files/{*p1}", Verb::Get, "tree"),
        route("/docs/{*p1}", Verb::Get, "docs"),
        route("/docs/index", Verb::Get, "index"),
        route("/", Verb::Get, "root"),
        route("/", Verb::Head, "head"),
    ]
}

#[test]
fn routes_are_merged_into_one_router() {
    let out = routes_file(&[], sample_routes());
    let text = out.value.render().text;
    insta::assert_snapshot!("merged_routes", text);
    let codes: Vec<&str> = out
        .diagnostics
        .iter()
        .filter_map(|d| d.code.as_ref().map(|c| c.0.as_str()))
        .collect();
    assert_eq!(codes, ["BE-X009", "BE-X009", "BE-X009"]);
    assert!(!text.contains("/files/{*p1}"));
}

fn message(level: &str, text: &str, spans: serde_json::Value) -> String {
    serde_json::json!({
        "reason": "compiler-message",
        "message": {
            "level": level,
            "message": text,
            "code": {"code": "E0308"},
            "spans": spans,
            "children": [],
        }
    })
    .to_string()
}

#[test]
fn cargo_messages_become_located_errors() {
    let span = |file: &str, line: u32, primary: bool| {
        serde_json::json!({
            "file_name": file, "line_start": line, "column_start": 5,
            "is_primary": primary, "label": "found `String`", "expansion": null
        })
    };
    let mut from_macro = span("/rustc/abc/library/core/src/macros/mod.rs", 3, true);
    from_macro["expansion"] = serde_json::json!({"span": span("src/a.rs", 7, false)});
    let stdout = [
        message(
            "error",
            "mismatched types",
            serde_json::json!([span("src/x.rs", 1, false), span("src/a.rs", 2, true)]),
        ),
        message("error", "in a macro", serde_json::json!([from_macro])),
        message("error", "nowhere", serde_json::json!([])),
        message(
            "error",
            "aborting due to 3 previous errors",
            serde_json::json!([]),
        ),
        message(
            "warning",
            "unused",
            serde_json::json!([span("src/a.rs", 9, true)]),
        ),
        message("warning", "1 warning emitted", serde_json::json!([])),
        "{\"reason\":\"build-finished\",\"success\":false}".into(),
        "not json".into(),
    ]
    .join("\n");
    let output = CommandOutput {
        name: "cargo check".into(),
        exit_code: Some(101),
        stdout,
        stderr: String::new(),
        timed_out: false,
    };
    let plan = planned(&[]).value;
    let found = diagnostics(&output, &plan);
    let at: Vec<Option<(&str, u32, u32)>> = found
        .iter()
        .map(|d| {
            d.location
                .as_ref()
                .map(|l| (l.path.as_str(), l.line, l.column))
        })
        .collect();
    assert_eq!(
        at,
        [
            Some(("src/a.rs", 2, 5)),
            Some(("src/a.rs", 7, 5)),
            None,
            Some(("src/a.rs", 9, 5))
        ]
    );
    assert!(found.iter().all(|d| d.code.is_none()));
    let warnings: Vec<&str> = found
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(warnings, ["warning[E0308]: unused: found `String`"]);
    assert_eq!(
        found[0].message,
        "error[E0308]: mismatched types: found `String`"
    );
}

#[test]
fn check_commands() {
    let commands = checks(Path::new("/tmp/out"));
    let [fetch, check] = &commands[..] else {
        panic!("{commands:?}");
    };
    assert_eq!((fetch.program.as_str(), fetch.network), ("cargo", true));
    assert_eq!(fetch.args, ["fetch", "--color=never"]);
    assert_eq!((check.program.as_str(), check.network), ("cargo", false));
    assert_eq!(
        check.args[..4],
        [
            "check",
            "--offline",
            "--message-format=json",
            "--color=never"
        ]
    );
    for command in &commands {
        assert_eq!(command.cwd, PathBuf::from("/tmp/out"));
        assert_eq!(command.guard, check.guard);
    }
}

// ---- the written project is built for real ----

/// A test that runs the check command itself removes its build output; the
/// core never learns of it.
fn remove_build_output(command: &CheckCommand) {
    let dir = command.guard.build_output.as_ref().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

fn mini_fixture() -> Vec<FileIndex> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/csharp/mini");
    sources_under(&root)
        .iter()
        .map(|(path, text)| {
            CSharp
                .index(&SourceFile::new(path.as_str(), text.as_str()))
                .value
        })
        .collect()
}

/// The `.cs` files of a folder, `bin` and `obj` left out.
fn sources_under(root: &Path) -> Vec<(String, String)> {
    let mut work = vec![root.to_path_buf()];
    let mut found = Vec::new();
    while let Some(folder) = work.pop() {
        for item in std::fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "bin" && name != "obj" {
                    work.push(path);
                }
            } else if name.ends_with(".cs") {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.push((relative, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// What step 7 will do, at its simplest: every type and every function of the
/// name map written as a stub, with the helpers of this module.
fn source_outputs(plan: &Plan, texts: &BTreeMap<String, SourceFile>) -> Vec<OutputFile> {
    let layout = Layout::new(plan);
    let is_type = |k: SymbolKind| {
        use SymbolKind::{Class, Enum, Interface, Record, Struct};
        matches!(k, Class | Record | Struct | Interface | Enum)
    };
    let mut files = Vec::new();
    for index in &plan.files {
        let path = layout.output_path(&index.path).unwrap().to_owned();
        if path == "src/main.rs" {
            continue;
        }
        // Items per inline module.
        let mut scopes: BTreeMap<Vec<String>, Vec<Part>> = BTreeMap::new();
        for symbol in &index.symbols {
            if !is_type(symbol.kind) || !layout.writes_struct(&symbol.id) {
                continue;
            }
            let placed = layout.placed(&symbol.id).unwrap();
            let members: Vec<&Symbol> = index
                .symbols
                .iter()
                .filter(|s| s.parent.as_ref() == Some(&symbol.id) && !is_type(s.kind))
                .collect();
            let name = &placed.name;
            let out = scopes.entry(placed.module.clone()).or_default();
            let mut open = String::new();
            if let Some(allow) = allow_type_lint(name) {
                open.push_str(allow);
            }
            let home = layout.type_path(&symbol.id).unwrap();
            let is_home = layout.is_home(&symbol.id);
            match symbol.kind {
                SymbolKind::Enum if is_home => {
                    open.push_str(&format!("pub enum {name} {{\n"));
                    for member in &members {
                        let name = &layout.placed(&member.id).unwrap().name;
                        open.push_str(allow_type_lint(name).unwrap_or_default());
                        open.push_str(&format!("    {name},\n"));
                    }
                    open.push_str("}\n");
                    out.push(Part::fixed(open));
                }
                SymbolKind::Interface if is_home => {
                    open.push_str(&format!("pub trait {name} {{}}\n"));
                    out.push(Part::fixed(open));
                }
                SymbolKind::Enum | SymbolKind::Interface => {}
                _ => {
                    if is_home {
                        open.push_str(&format!("pub struct {name};\n"));
                    }
                    open.push_str(&format!("impl {home} {{\n"));
                    out.push(Part::fixed(open));
                    for member in members {
                        out.extend(stubbed(&layout, &texts[&index.path], member, 4));
                    }
                    out.push(Part::fixed("}\n"));
                }
            }
        }
        let mut text = layout.mod_lines(&path);
        // Every type of the project, imported where the helper allows it.
        let ids: Vec<SymbolId> = plan
            .files
            .iter()
            .flat_map(|f| &f.symbols)
            .filter(|s| is_type(s.kind) && layout.writes_struct(&s.id))
            .map(|s| s.id.clone())
            .collect();
        for line in layout.uses(&path, &ids) {
            text.push_str(&line);
            text.push('\n');
        }
        let mut parts = vec![Part::fixed(text)];
        for (module, items) in scopes {
            for name in &module {
                let allow = allow_lint(name).unwrap_or_default();
                parts.push(Part::fixed(format!("{allow}pub mod {name} {{\n")));
            }
            parts.extend(items);
            parts.extend(module.iter().map(|_| Part::fixed("}\n")));
        }
        for symbol in index.symbols.iter().filter(|s| s.parent.is_none()) {
            parts.extend(stubbed(&layout, &texts[&index.path], symbol, 0));
        }
        files.push(OutputFile { path, parts });
    }
    files
}

/// The stub part of a function that is written with its source file.
fn stubbed(layout: &Layout, text: &SourceFile, symbol: &Symbol, indent: usize) -> Option<Part> {
    use SymbolKind::{Accessor, Constructor, Function, Method};
    if !matches!(symbol.kind, Method | Constructor | Accessor | Function) {
        return None;
    }
    let name = &layout.placed(&symbol.id).unwrap().name;
    let allow = allow_lint(name).unwrap_or_default();
    let signature = format!("{allow}pub fn {name}() -> crate::conv_runtime::AppResult<()>");
    let stub = stub(
        "BE-X001",
        &signature,
        &symbol.name,
        text,
        &symbol.span,
        text.text
            .get(symbol.span.start_byte..symbol.span.end_byte)
            .unwrap_or(""),
        indent,
    );
    Some(Part::function(symbol.id.clone(), stub.clone(), stub))
}

/// Build output stays inside the project: every test project has the same
/// package name, and cargo takes one's build for the other's. Downloaded
/// crates are shared (`CARGO_HOME`), and the folder goes with the project.
fn cargo(folder: &Path, args: &[&str]) {
    let target = folder.join("target");
    let out = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(folder)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_BUILD_BUILD_DIR", &target)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo {args:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write_project(folder: &Path, sources: &[(String, String)]) -> Plan {
    let texts: BTreeMap<String, SourceFile> = sources
        .iter()
        .map(|(p, t)| (p.clone(), SourceFile::new(p.as_str(), t.as_str())))
        .collect();
    let indexes: Vec<FileIndex> = texts.values().map(|f| CSharp.index(f).value).collect();
    let plan = plan(&indexes, &options()).value;
    let mut files = scaffold(&plan).value;
    files.extend(source_outputs(&plan, &texts));
    // Every function has exactly one part, and no other symbol has one. A
    // method of an interface is a bodiless line of its trait: no part.
    let interfaces: BTreeSet<&SymbolId> = plan
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| s.kind == SymbolKind::Interface)
        .map(|s| &s.id)
        .collect();
    let mut parts: Vec<&str> = files
        .iter()
        .flat_map(|f| &f.parts)
        .filter_map(|p| p.symbol.as_ref().map(|s| s.0.as_str()))
        .collect();
    parts.sort_unstable();
    let mut functions: Vec<&str> = plan
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| {
            use SymbolKind::{Accessor, Constructor, Endpoint, Function, Method};
            matches!(
                s.kind,
                Method | Constructor | Accessor | Function | Endpoint
            ) && !s.parent.as_ref().is_some_and(|p| interfaces.contains(p))
        })
        .map(|s| s.id.0.as_str())
        .collect();
    functions.sort_unstable();
    assert_eq!(parts, functions);
    let mut paths = BTreeSet::new();
    for file in files {
        assert!(
            paths.insert(file.path.to_lowercase()),
            "two files at {}",
            file.path
        );
        let path = folder.join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert!(!path.exists(), "{} is written twice", file.path);
        std::fs::write(path, file.render().text).unwrap();
    }
    plan
}

#[test]
fn a_project_with_types_in_the_entry_file_builds() {
    let folder = tempfile::tempdir().unwrap();
    write_project(folder.path(), &owned(&[("Program.cs", TYPES)]));
    assert_eq!(reached(folder.path()), written(folder.path()));
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--", "-D", "warnings"],
    );
}

/// Every `.rs` file the module tree reaches from `main.rs`, found the way
/// rustc does, but with exact case.
fn reached(folder: &Path) -> BTreeSet<PathBuf> {
    fn visit(file: PathBuf, mod_rs: bool, found: &mut BTreeSet<PathBuf>) {
        let text = std::fs::read_to_string(&file).unwrap();
        let above = file.parent().unwrap().to_path_buf();
        found.insert(file.clone());
        for item in syn::parse_file(&text).unwrap().items {
            let syn::Item::Mod(module) = item else {
                continue;
            };
            if module.content.is_some() {
                continue;
            }
            let path = module.attrs.iter().find_map(|a| match &a.meta {
                syn::Meta::NameValue(n) if n.path.is_ident("path") => match &n.value {
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(s),
                        ..
                    }) => Some(s.value()),
                    _ => None,
                },
                _ => None,
            });
            match path {
                Some(path) => visit(above.join(path), true, found),
                None => {
                    let name = module.ident.to_string();
                    let name = name.strip_prefix("r#").unwrap_or(&name);
                    let base = if mod_rs {
                        above.clone()
                    } else {
                        above.join(file.file_stem().unwrap())
                    };
                    let beside = base.join(format!("{name}.rs"));
                    if beside.is_file() {
                        visit(beside, false, found);
                    } else {
                        visit(base.join(name).join("mod.rs"), true, found);
                    }
                }
            }
        }
    }
    let mut found = BTreeSet::new();
    visit(folder.join("src/main.rs"), true, &mut found);
    found
}

fn written(folder: &Path) -> BTreeSet<PathBuf> {
    let mut work = vec![folder.join("src")];
    let mut found = BTreeSet::new();
    while let Some(next) = work.pop() {
        for item in std::fs::read_dir(&next).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                work.push(path);
            } else {
                found.insert(path);
            }
        }
    }
    found
}

#[test]
fn every_written_rs_file_is_in_the_module_tree() {
    let folder = tempfile::tempdir().unwrap();
    let mut sources = owned(HARD);
    sources.extend(owned(&[
        ("x.cs", "class X1 { }"),
        ("x.rs/Y.cs", "class Y { }"),
        ("Web/Program.cs", "class P2 { }"),
        ("Web/Web.cs", "class Web { }"),
        ("folder.cs", "class FolderLower { }"),
    ]));
    write_project(folder.path(), &sources);
    assert_eq!(reached(folder.path()), written(folder.path()));
}

fn owned(sources: &[(&str, &str)]) -> Vec<(String, String)> {
    sources
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
        .collect()
}

#[test]
fn the_written_project_builds_and_passes_clippy() {
    let folder = tempfile::tempdir().unwrap();
    let mut sources = owned(HARD);
    sources.retain(|(path, _)| path != "Program.cs");
    sources.extend(owned(LOGIC));
    write_project(folder.path(), &sources);
    // Routes too: a router that Axum refuses panics when it is built.
    let routes = routes_file(&[], sample_routes()).value.render().text;
    let mut routes = routes.replace("async fn ", "pub async fn ");
    routes.push_str("\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn starts() {\n        let _ = super::router();\n    }\n}\n");
    std::fs::write(folder.path().join("src/conv_routes.rs"), routes).unwrap();
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--", "-D", "warnings"],
    );
    cargo(folder.path(), &["test", "--quiet"]);
}

#[test]
fn the_mini_fixture_project_builds() {
    let folder = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/csharp/mini");
    write_project(folder.path(), &sources_under(&root));
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--", "-D", "warnings"],
    );
}

/// A broken function is reported on the line that `render` gives it.
#[test]
fn real_cargo_errors_map_to_their_function() {
    let folder = tempfile::tempdir().unwrap();
    let plan = write_project(folder.path(), &[]);
    let broken = OutputFile {
        path: "src/conv_routes.rs".into(),
        parts: vec![
            Part::fixed("pub fn router() -> axum::Router {\n    axum::Router::new()\n}\n"),
            Part::function(
                SymbolId("a".into()),
                "fn a() -> i32 {\n    \"text\"\n}\n",
                "",
            ),
            Part::function(
                SymbolId("b".into()),
                "fn b() -> String {\n    format!(\"{}\", missing)\n}\n",
                "",
            ),
        ],
    };
    let rendered = broken.render();
    std::fs::write(folder.path().join(&broken.path), &rendered.text).unwrap();
    cargo(folder.path(), &["fetch", "--quiet"]);
    let command = &checks(folder.path())[1];
    let out = Command::new(env!("CARGO"))
        .args(&command.args)
        .current_dir(&command.cwd)
        .output()
        .unwrap();
    remove_build_output(command);
    let found = diagnostics(
        &CommandOutput {
            name: command.name.clone(),
            exit_code: out.status.code(),
            stdout: String::from_utf8(out.stdout).unwrap(),
            stderr: String::new(),
            timed_out: false,
        },
        &plan,
    );
    let blamed: BTreeSet<String> = found
        .iter()
        .filter_map(|d| d.location.as_ref())
        .filter(|l| l.path == broken.path)
        .filter_map(|l| rendered.symbol_at(l.line))
        .map(|s| s.0.clone())
        .collect();
    assert_eq!(
        blamed,
        BTreeSet::from(["a".to_owned(), "b".to_owned()]),
        "{found:?}"
    );
}

/// Two projects with one package name and shared build output: cargo calls the
/// second one fresh and replays the messages of the first, so a broken project
/// passes. Neither the environment nor a cargo config may cause that.
#[test]
fn the_check_command_never_shares_a_target_directory() {
    for from_config in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let project = |folder: &str, main: &str| {
            let path = root.path().join(folder);
            std::fs::create_dir_all(path.join("src")).unwrap();
            std::fs::write(
                path.join("Cargo.toml"),
                "[package]\nname = \"shop-rs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
            )
            .unwrap();
            std::fs::write(path.join("src/main.rs"), main).unwrap();
            path
        };
        // Written first, so its sources are older than the other one's build.
        let broken = project("broken", "fn main() {\n    let _: i32 = \"text\";\n}\n");
        let good = project("good", "fn main() {}\n");
        if from_config {
            std::fs::create_dir(root.path().join(".cargo")).unwrap();
            let dir = format!("'{}'", shared.display());
            std::fs::write(
                root.path().join(".cargo/config.toml"),
                format!("[build]\ntarget-dir = {dir}\nbuild-dir = {dir}\n"),
            )
            .unwrap();
        }
        let passes = |folder: &Path| {
            let check = &checks(folder)[1];
            let mut command = Command::new(env!("CARGO"));
            command.args(&check.args).current_dir(&check.cwd);
            for name in ["CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"] {
                if from_config {
                    command.env_remove(name);
                } else {
                    command.env(name, &shared);
                }
            }
            let passed = command.output().unwrap().status.success();
            remove_build_output(check);
            passed
        };
        assert!(passes(&good), "from config: {from_config}");
        assert!(!passes(&broken), "false green, from config: {from_config}");
    }
}

/// The POC sample, when it has been cloned (PLAN 8.3). Not part of CI.
#[test]
#[ignore = "needs fixtures/cache"]
fn the_sample_project_plans_without_a_clash_and_builds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cache/aspnetcore-realworld-example-app");
    let sources = sources_under(&root);
    let folder = tempfile::tempdir().unwrap();
    let plan = write_project(folder.path(), &sources);
    assert_no_clash(&plan);
    println!(
        "sample: {} files, {} names, {} batches",
        plan.files.len(),
        plan.names.entries.len(),
        plan.batches.len()
    );
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--", "-D", "warnings"],
    );
}

#[test]
fn names_that_rust_cannot_take_are_mapped() {
    assert_eq!(ident("@event"), "event");
    assert_eq!(ident("move"), "r#move");
    assert_eq!(ident("_"), "__");
    assert_eq!(ident("crate"), "crate_");
    assert_eq!(ident("a.b c"), "a_b_c");
}

// ---- accessors, route mappings, top-level functions ----

const LOGIC: &[(&str, &str)] = &[
    (
        "Program.cs",
        r#"var app = 1;
var todos = app.MapGroup("/todos");
todos.MapGet("/", () => 1);
todos.MapGet("/{id:int}", (int id) => id);
todos.MapPost("/", () => 1);
app.MapGet("/", () => 1);
app.MapGet("/todos/{id}", (int id) => id);
app.MapDelete(pattern, () => 1);
void Seed() { }
void main() { }
#if A
void Log() { }
#else
void Log() { }
#endif
"#,
    ),
    (
        "Person.cs",
        r#"class Person {
    public string Name { get => n; set { n = value; } }
    public string Full => Name;
    public string @type { get => n; init { n = value; } }
    public void set_Age() { }
    public int Age { get { return 1; } set { } }
    public int this[int i] { get => i; }
#if A
    public int Size => 1;
    public void Run() { }
#else
    public int Size => 2;
    public void Run() { }
#endif
    static class Routes { static void Map(object app) { app.MapGet("/todos", () => 1); } }
}
static class Words {
    extension(string s) { public int Twice() => 2; public bool Empty => true; }
    public static int Twice(string s) => 1;
}
"#,
    ),
];

fn named(plan: &Plan, path: &str, symbol: &str) -> (String, String) {
    let e = entry(plan, path, symbol);
    if e.output_name != e.source_name {
        assert!(e.reason.is_some(), "{symbol}");
    }
    (e.output_name.clone(), e.rule.0.clone())
}

#[test]
fn accessors_are_named_after_their_property() {
    let out = planned(LOGIC);
    let plan = out.value;
    assert_no_clash(&plan);
    for (symbol, name, rule) in [
        ("Person.Name~1", "Name", "BE-R007"),
        ("Person.Name.get~1", "Name", "BE-R007"),
        ("Person.Name.set~1", "set_Name", "BE-W001"),
        ("Person.Full.get~1", "Full", "BE-R007"),
        ("Person.@type.get~1", "r#type", "BE-R007"),
        ("Person.@type.set~1", "set_type", "BE-W001"),
        ("Person.set_Age~1", "set_Age", "BE-R005"),
        ("Person.Age.set~1", "set_Age_2", "BE-W001"),
        ("Person.this[].get~1", "this__", "BE-W001"),
        ("Person.Size.get~1", "Size", "BE-R007"),
        ("Person.Size~2", "Size_2", "BE-W001"),
        ("Person.Size.get~2", "Size_2", "BE-R007"),
        ("Person.Run~2", "Run_2", "BE-W001"),
    ] {
        let found = named(&plan, "Person.cs", symbol);
        assert_eq!(found.0, name, "{symbol}");
        // `this[]` is renamed, so its accessor is amber too.
        if !symbol.starts_with("Person.this") {
            assert_eq!(found.1, rule, "{symbol}");
        }
    }
    // The unmarked declaration wins over the extension member before it.
    assert_eq!(named(&plan, "Person.cs", "Words.Twice~2").0, "Twice");
    assert_eq!(named(&plan, "Person.cs", "Words.Twice~1").0, "Twice_2");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.starts_with("Name.set is written as set_Name"))
    );
}

#[test]
fn route_mappings_and_top_level_functions_get_names() {
    let plan = planned(LOGIC).value;
    let layout = Layout::new(&plan);
    let mut handlers = BTreeSet::new();
    let endpoints = plan
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| s.kind == SymbolKind::Endpoint);
    for symbol in endpoints {
        let placed = layout.placed(&symbol.id).unwrap();
        assert_eq!(placed.output_path, "src/conv_routes.rs");
        assert_eq!(layout.handler_name(&symbol.id), Some(placed.name.as_str()));
        assert!(handlers.insert(placed.name.clone()), "{}", placed.name);
    }
    assert_eq!(
        Vec::from_iter(handlers),
        [
            "map_delete_pattern",
            "map_get_root",
            "map_get_todos",
            "map_get_todos_2",
            "map_get_todos_id",
            "map_get_todos_id_int",
            "map_post_todos",
        ]
    );
    let get = named(&plan, "Program.cs", r#"MapGet "/{id:int}"~1"#);
    assert_eq!(get, ("map_get_todos_id_int".into(), "BE-X013".into()));
    for (symbol, name) in [
        ("Seed~1", "Seed"),
        ("main~1", "main_2"),
        ("Log~1", "Log"),
        ("Log~2", "Log_2"),
    ] {
        assert_eq!(named(&plan, "Program.cs", symbol).0, name, "{symbol}");
    }
}

const MINIMAL: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
var todos = app.MapGroup("/Todos");
todos.MapGet("/", () => Results.Ok());
todos.MapGet("/{id:int}", (int id) => id).WithName("one");
todos.MapGet("/{slug}", (string slug) => slug);
todos.MapPost("/", (string title) => title);
app.MapPut("/files/{**path}", (string path) => path);
app.MapDelete("/page/{n?}", (int? n) => n);
app.MapPatch("/{name}.json", () => 1);
app.MapGet(pattern, () => 1);
app.MapGet("/open", () => Secret());
#if DEBUG
app.MapGet("/env", () => 1);
#else
app.MapGet("/env", () => 2);
#endif
app.Run();
string Secret() => "s";
"#;

fn minimal() -> (Plan, Outcome<Vec<OutputFile>>) {
    let plan = planned(&[("Program.cs", MINIMAL)]).value;
    let files = scaffold(&plan);
    (plan, files)
}

#[test]
fn route_mappings_and_entry_functions_are_stubbed_in_the_scaffold() {
    let (_, out) = minimal();
    let text = |path: &str| {
        out.value
            .iter()
            .find(|f| f.path == path)
            .unwrap()
            .render()
            .text
    };
    let routes = text("src/conv_routes.rs");
    for line in [
        r#".route("/Todos", axum::routing::get(map_get_Todos).post(map_post_Todos))"#,
        r#".route("/todos", axum::routing::get(map_get_Todos).post(map_post_Todos))"#,
        // Two mappings of one shape: one handler that says so.
        r#".route("/Todos/{p1}", axum::routing::get(route_conv_conflict))"#,
        r#".route("/files/{*p1}", axum::routing::put(map_put_files_path))"#,
        r#".route("/files", axum::routing::put(map_put_files_path))"#,
        r#".route("/page", axum::routing::delete(map_delete_page_n))"#,
        r#".route("/env", axum::routing::get(map_get_env))"#,
        "// | MapGroup(\"...\") MapGet \"...\"",
        // Not routed, but kept.
        "async fn map_patch_name_json()",
        "async fn map_get_pattern()",
    ] {
        assert!(routes.contains(line), "{line}\n{routes}");
    }
    assert!(!routes.contains(".route(\"/{"), "{routes}");
    let main = text("src/main.rs");
    assert!(
        main.contains("// BE-X014: not converted. source: Program.cs:"),
        "{main}"
    );
    assert!(main.contains("pub fn Secret() -> crate::conv_runtime::AppResult<()> {"));
    let mut x009: Vec<&str> = out
        .diagnostics
        .iter()
        .filter(|d| d.code.as_ref().is_some_and(|c| c.0 == "BE-X009"))
        .map(|d| d.symbol.as_ref().unwrap().0.as_str())
        .collect();
    x009.sort_unstable();
    assert_eq!(
        x009,
        [
            r#"Program.cs#MapGet "/{id:int}"~1"#,
            r#"Program.cs#MapGet "/{slug}"~1"#,
            r#"Program.cs#MapGet pattern~1"#,
            r#"Program.cs#MapPatch "/{name}.json"~1"#,
        ]
    );
}

/// The helper for the C# rules keeps both sets of routes.
#[test]
fn controller_routes_join_the_route_mappings() {
    let (plan, _) = minimal();
    let out = router_file(
        &plan,
        &["use crate::x;".into()],
        vec![
            route("/api/Users", Verb::Get, "users"),
            // The same shape as a mapping: neither answers for the other.
            route("/open", Verb::Get, "open"),
        ],
    );
    let text = out.value.render().text;
    assert!(text.starts_with("use crate::x;\n"));
    assert!(text.contains("axum::routing::get(users)"));
    assert!(text.contains(r#".route("/open", axum::routing::get(route_conv_conflict))"#));
    assert!(text.contains("async fn map_get_open()"));
    assert!(text.contains("async fn open()"));
}

/// Called over HTTP in the generated project: registered and answering 501.
#[test]
fn a_route_mapping_answers_501_in_the_written_project() {
    let folder = tempfile::tempdir().unwrap();
    write_project(folder.path(), &owned(&[("Program.cs", MINIMAL)]));
    let test = r#"
#[cfg(test)]
mod http {
    use std::io::{Read, Write};

    #[tokio::test(flavor = "multi_thread")]
    async fn answers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, super::router()).await });
        let calls = [
            ("GET /Todos", 501), ("GET /todos", 501), ("POST /todos", 501),
            ("GET /Todos/1", 501), ("GET /todos/a", 501),
            ("PUT /files/a/b", 501), ("PUT /files", 501),
            ("DELETE /page", 501), ("DELETE /page/2", 501),
            ("GET /open", 501), ("GET /env", 501),
            ("PATCH /a.json", 404), ("GET /none", 404), ("DELETE /open", 405),
        ];
        tokio::task::spawn_blocking(move || {
            for (call, status) in calls {
                let mut stream = std::net::TcpStream::connect(address).unwrap();
                write!(stream, "{call} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
                let mut reply = String::new();
                stream.read_to_string(&mut reply).unwrap();
                assert_eq!(reply.split(' ').nth(1), Some(status.to_string().as_str()), "{call}: {reply}");
            }
        })
        .await
        .unwrap();
    }
}
"#;
    let routes = folder.path().join("src/conv_routes.rs");
    let text = std::fs::read_to_string(&routes).unwrap();
    std::fs::write(&routes, text + test).unwrap();
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--all-targets", "--", "-D", "warnings"],
    );
    cargo(folder.path(), &["test", "--quiet"]);
}

/// The host filtering of `AllowedHosts`, routes found as
/// ASP.NET finds them and route values as it gives them. Each expected answer
/// was recorded from ASP.NET 10.
#[test]
fn a_written_project_takes_a_request_as_aspnet_does() {
    let route = |path: &str, verb: Verb, handler: &str, answer: &str| {
        let (given, value) = match answer.contains('{') {
            true => (
                "p: Option<axum::extract::Path<std::collections::HashMap<String, String>>>",
                format!(
                    "format!({answer:?}, p.and_then(|p| p.0.into_values().next()).unwrap_or_default())"
                ),
            ),
            false => ("", format!("{answer:?}.to_owned()")),
        };
        Route {
            path: path.into(),
            verb,
            handler: handler.into(),
            part: Part::fixed(format!(
                "pub async fn {handler}({given}) -> String {{\n    {value}\n}}\n"
            )),
        }
    };
    let routes = vec![
        route("/t/ping", Verb::Get, "ping", "pong"),
        route("/t/n/{p2}", Verb::Get, "name", "[{}]"),
        route("/t/f/{*p2}", Verb::Get, "rest", "[{}]"),
        route("/t/f", Verb::Get, "rest", "[{}]"),
        route("/t/Items/New", Verb::Get, "fresh", "new"),
        route("/t/items/{p2}", Verb::Get, "item", "item {}"),
        route("/t/twice", Verb::Post, "once", "once"),
        route("/t/Twice", Verb::Post, "again", "again"),
    ];
    let hosts: Vec<String> = ["only.example", "*.sub.example", "[::1]"]
        .iter()
        .map(|h| (*h).to_owned())
        .collect();
    let folder = tempfile::tempdir().unwrap();
    write_project(folder.path(), &owned(&[("A.cs", "public class A { }")]));
    let written = routes_file_with(&[], routes, false, &hosts)
        .value
        .render()
        .text;
    std::fs::write(folder.path().join("src/conv_routes.rs"), written).unwrap();
    // The route table needs the runtime only.
    let main = folder.path().join("src/main.rs");
    let text = std::fs::read_to_string(&main).unwrap();
    if !text.contains("mod conv_routes;") {
        std::fs::write(&main, format!("mod conv_routes;\n{text}")).unwrap();
    }
    let test = r##"
#[cfg(test)]
mod http {
    use std::io::{Read, Write};

    #[tokio::test(flavor = "multi_thread")]
    async fn answers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, super::router()).await });
        // Request line, headers, status, end of the body.
        let calls = [
            ("GET /t/ping", "Host: only.example", 200, "pong"),
            ("GET /t/ping", "Host: ONLY.example:80", 200, "pong"),
            ("GET /t/ping", "Host: a.b.sub.example", 200, "pong"),
            ("GET /t/ping", "Host: [::1]:5000", 200, "pong"),
            ("GET /t/ping", "Host: ", 200, "pong"),
            ("GET /t/ping", "Host: evil.test", 400, "</BODY></HTML>"),
            ("GET /zzz", "Host: evil.test", 400, "</BODY></HTML>"),
            ("GET /t/ping", "Host: sub.example", 400, "</BODY></HTML>"),
            ("GET /t/ping", "Host: only.example.", 400, "</BODY></HTML>"),
            ("GET /t/ping", "Host: only.example:", 400, "</BODY></HTML>"),
            ("GET /t/ping", "Host: ::1", 400, "</BODY></HTML>"),
            ("GET /t/ping", "Host: only.example\r\nHost: only.example", 400, ""),
            ("GET /t/ping", "Accept: */*", 400, ""),
            ("GET http://evil.test/t/ping", "Host: only.example", 400, ""),
            ("GET /T/PING/", "Host: only.example", 200, "pong"),
            ("GET /t/p%69ng", "Host: only.example", 200, "pong"),
            ("GET /t/ping//", "Host: only.example", 404, ""),
            ("GET //t/ping", "Host: only.example", 404, ""),
            ("GET /t/n/.", "Host: only.example", 404, ""),
            ("GET /t/n/%2e%2E", "Host: only.example", 404, ""),
            ("GET /t/f/a/../b", "Host: only.example", 404, ""),
            ("GET /t/n/a%2Fb", "Host: only.example", 200, "[a%2Fb]"),
            ("GET /t/n/a%2fb", "Host: only.example", 200, "[a%2fb]"),
            ("GET /t/n/a%252Fb", "Host: only.example", 200, "[a%2Fb]"),
            ("GET /t/n/%ff%41", "Host: only.example", 200, "[%ffA]"),
            ("GET /t/n/%zz%4", "Host: only.example", 200, "[%zz%4]"),
            ("GET /T/n/Ab/", "Host: only.example", 200, "[Ab]"),
            ("GET /t/n/a%00b", "Host: only.example", 400, ""),
            ("GET /t/f/", "Host: only.example", 200, "[]"),
            ("GET /t/F/A/b/", "Host: only.example", 200, "[A/b/]"),
            ("GET /t/items/NEW", "Host: only.example", 200, "new"),
            ("GET /T/Items/Abc/", "Host: only.example", 200, "item Abc"),
            // Two actions on one address: ASP.NET answers 500.
            ("POST /t/twice", "Host: only.example", 501, ""),
            ("POST /t/TWICE/", "Host: only.example", 501, ""),
        ];
        tokio::task::spawn_blocking(move || {
            for (line, head, status, end) in calls {
                let mut stream = std::net::TcpStream::connect(address).unwrap();
                write!(stream, "{line} HTTP/1.1\r\n{head}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
                let mut reply = String::new();
                stream.read_to_string(&mut reply).unwrap();
                assert_eq!(reply.split(' ').nth(1), Some(status.to_string().as_str()), "{line} {head}: {reply}");
                assert!(reply.ends_with(end), "{line} {head}: {reply}");
            }
        })
        .await
        .unwrap();
    }
}
"##;
    let routes = folder.path().join("src/conv_routes.rs");
    let text = std::fs::read_to_string(&routes).unwrap();
    std::fs::write(&routes, text + test).unwrap();
    cargo(
        folder.path(),
        &["clippy", "--quiet", "--all-targets", "--", "-D", "warnings"],
    );
    cargo(folder.path(), &["test", "--quiet"]);
}

/// The licence gate of this repository takes a generated project.
///
/// It needs `.tools/bin/cargo-deny` (see `CONTRIBUTING.md`) and the network:
/// the project's newest crates are resolved and downloaded, so the result can
/// change when a crate is published. CI runs it in the `backend` test group.
#[test]
fn a_written_project_passes_the_licence_check() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let deny = repository.join(".tools/bin/cargo-deny");
    assert!(deny.is_file(), "install cargo-deny as CONTRIBUTING.md says");
    let folder = tempfile::tempdir().unwrap();
    write_project(folder.path(), &[]);
    // Online: a computer that built nothing yet has none of these crates.
    cargo(folder.path(), &["generate-lockfile", "--quiet"]);
    let out = Command::new(deny)
        .arg("--manifest-path")
        .arg(folder.path().join("Cargo.toml"))
        .arg("--config")
        .arg(repository.join("deny.toml"))
        .args(["check", "licenses", "bans", "sources"])
        .env("CARGO", env!("CARGO"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `new` is the instance constructor even where the source declares none.
#[test]
fn a_static_constructor_is_never_new_and_is_reported() {
    let out = planned(&[(
        "A.cs",
        "class Only { static Only() { } }\nclass Both { static Both() { } public Both() { } }",
    )]);
    let plan = out.value;
    assert_eq!(entry(&plan, "A.cs", "Only.Only~1").output_name, "new_2");
    assert_eq!(entry(&plan, "A.cs", "Both.Both~2").output_name, "new");
    assert_eq!(entry(&plan, "A.cs", "Both.Both~1").output_name, "new_2");
    let warned: Vec<&str> = out
        .diagnostics
        .iter()
        .filter(|d| d.code.as_ref().is_some_and(|c| c.0 == "BE-W021"))
        .map(|d| d.symbol.as_ref().unwrap().0.as_str())
        .collect();
    assert_eq!(warned, ["A.cs#Only.Only~1", "A.cs#Both.Both~1"]);
}

/// Through the verify loop and a real `cargo check`: a lint that matters makes
/// its function Needs review, one about unused code or style does not.
#[test]
fn a_compiler_warning_makes_its_function_need_review() {
    let source = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let plan = planned(&[]).value;
    let mut files = scaffold(&plan).value;
    let main = files.iter_mut().find(|f| f.path == "src/main.rs").unwrap();
    let mut functions = Vec::new();
    for (name, body) in [("loses", "\"1\".parse::<i32>();"), ("tidy", "let a = (1);")] {
        let symbol = SymbolId(format!("A.cs#{name}~1"));
        let text = format!("fn {name}() {{\n    {body}\n}}\n");
        main.parts
            .push(Part::function(symbol.clone(), text.clone(), text));
        let mut function = FunctionResult::stubbed(symbol, "A.cs", "src/main.rs");
        function.status = Status::Converted;
        functions.push(function);
    }
    let store = OutputFolder::open(source.path(), out.path()).unwrap();
    let done = verify(
        &Verify {
            converter: &CSharp,
            llm: None,
            store: &store,
            plan: &plan,
            out: out.path(),
            timeout: CHECK_TIMEOUT,
            cancel: &AtomicBool::new(false),
        },
        files,
        &[],
        functions,
    )
    .unwrap();
    assert_eq!(done.check, Check::Passed, "{:?}", done.diagnostics);
    let status: Vec<Status> = done.functions.iter().map(|f| f.status).collect();
    assert_eq!(status, [Status::NeedsReview, Status::Converted]);
    assert!(done.functions.iter().all(|f| f.checked));
    assert!(
        done.diagnostics
            .iter()
            .any(|d| d.message.starts_with("warning[unused_must_use]: ")),
        "{:?}",
        done.diagnostics
    );
}

// ---- build files the tool did not write (security retest, N1) ----

/// A source folder and an output folder side by side, inside one more folder
/// that a test can plant files in.
struct Planted {
    _tmp: tempfile::TempDir,
    above: PathBuf,
    source: PathBuf,
    out: PathBuf,
}

impl Planted {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let above = tmp.path().canonicalize().unwrap();
        let source = above.join("source");
        std::fs::create_dir(&source).unwrap();
        Self {
            out: above.join("out"),
            _tmp: tmp,
            above,
            source,
        }
    }

    /// One run of the tool: writes a small project and checks it.
    fn run(&self) -> Verified {
        let store = OutputFolder::open(&self.source, &self.out).unwrap();
        let plan = Plan {
            options: Options {
                name: "planted".into(),
                llm: false,
            },
            files: vec![],
            names: NameMap { entries: vec![] },
            batches: vec![],
        };
        let files = vec![
            OutputFile::text(
                "Cargo.toml",
                "[package]\nname = \"planted\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
            ),
            OutputFile::text("src/main.rs", "fn main() {}\n"),
        ];
        let input = Verify {
            converter: &CSharp,
            llm: None,
            store: &store,
            plan: &plan,
            out: store.root(),
            timeout: CHECK_TIMEOUT,
            cancel: &AtomicBool::new(false),
        };
        verify(&input, files, &[], vec![]).unwrap()
    }

    /// A config that runs a program in place of the compiler. The program
    /// leaves `marker` behind.
    fn wrapper_config(&self) -> String {
        let script = self.above.join("wrap.sh");
        let marker = self.above.join("marker");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho ran >> '{}'\nexec \"$@\"\n",
                marker.display()
            ),
        )
        .unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&script, mode).unwrap();
        format!("[build]\nrustc-wrapper = '{}'\n", script.display())
    }

    fn ran(&self) -> bool {
        self.above.join("marker").exists()
    }
}

fn plant(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The check did not run, the reason names the file, and nothing planted ran.
fn assert_refused(project: &Planted, file: &Path) {
    let done = project.run();
    assert!(!project.ran(), "a planted program ran ({})", file.display());
    let Check::NotRun(why) = &done.check else {
        panic!("{} gave {:?}", file.display(), done.check);
    };
    assert!(why.contains(&file.display().to_string()), "{why}");
}

#[test]
fn a_second_run_into_the_same_folder_is_checked_again() {
    let project = Planted::new();
    for run in 1..=2 {
        let done = project.run();
        assert_eq!(
            done.check,
            Check::Passed,
            "run {run}: {:?}",
            done.diagnostics
        );
    }
    // Source edited by the user is kept and still built.
    plant(
        &project.out.join("src/main.rs"),
        "fn main() { let _ = 1; }\n",
    );
    let done = project.run();
    assert_eq!(done.check, Check::Passed, "{:?}", done.diagnostics);
    assert_eq!(done.kept, ["src/main.rs"]);
}

#[test]
fn a_planted_cargo_config_runs_nothing() {
    for name in [".cargo/config.toml", ".cargo/config"] {
        let project = Planted::new();
        assert_eq!(project.run().check, Check::Passed);
        let config = project.wrapper_config();
        plant(&project.out.join(name), &config);
        assert_refused(&project, &project.out.join(".cargo"));
    }
}

#[test]
fn a_cargo_config_in_a_parent_folder_runs_nothing() {
    for name in [".cargo/config.toml", ".cargo/config"] {
        let project = Planted::new();
        let config = project.wrapper_config();
        plant(&project.above.join(name), &config);
        assert_refused(&project, &project.above.join(name));
    }
}

#[test]
fn planted_build_scripts_and_toolchain_files_are_refused() {
    for name in ["build.rs", "rust-toolchain", "rust-toolchain.toml"] {
        let project = Planted::new();
        assert_eq!(project.run().check, Check::Passed);
        let marker = project.above.join("marker");
        let text = if name == "build.rs" {
            format!("fn main() {{ std::fs::write({marker:?}, \"ran\").unwrap(); }}\n")
        } else {
            "[toolchain]\nchannel = \"stable\"\n".into()
        };
        plant(&project.out.join(name), &text);
        assert_refused(&project, &project.out.join(name));
    }
    for name in ["rust-toolchain", "rust-toolchain.toml"] {
        let project = Planted::new();
        plant(&project.above.join(name), "stable\n");
        assert_refused(&project, &project.above.join(name));
    }
}

#[test]
fn an_edited_manifest_is_kept_and_not_built() {
    let project = Planted::new();
    assert_eq!(project.run().check, Check::Passed);
    let manifest = project.out.join("Cargo.toml");
    let mut edited = std::fs::read_to_string(&manifest).unwrap();
    edited = edited.replace("[workspace]", "[lib]\npath = \"other.rs\"\n[workspace]");
    plant(&manifest, &edited);
    assert_refused(&project, &manifest);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), edited);
}

#[test]
fn a_lock_file_with_another_source_is_refused() {
    let head = "version = 4\n\n[[package]]\nname = \"planted\"\nversion = \"0.1.0\"\n";
    for extra in [
        "\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"git+https://example.invalid/a#1\"\n",
        "\n[[package]]\nname=\"a\"\nsource='git+https://example.invalid/a#1'\n",
        "\n[[patch.unused]]\nname = \"a\"\nversion = \"1.0.0\"\n",
    ] {
        let project = Planted::new();
        assert_eq!(project.run().check, Check::Passed);
        let lock = project.out.join("Cargo.lock");
        plant(&lock, &format!("{head}{extra}"));
        assert_refused(&project, &lock);
    }
}

#[test]
fn a_lock_file_that_cargo_wrote_is_accepted() {
    let (_, accepted) = checks(Path::new("/tmp/out"))[0].guard.vetted[0].clone();
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(lock).unwrap();
    assert!(lock.contains("crates.io-index"));
    assert!(accepted(&lock));
    assert!(accepted(&lock.replace('\n', "\r\n")));
}

#[test]
fn build_output_planted_in_the_folder_is_never_used() {
    let commands = checks(Path::new("/tmp/out"));
    let check = commands.last().unwrap();
    let target = check
        .args
        .iter()
        .find_map(|a| a.strip_prefix("--target-dir="))
        .unwrap();
    assert!(Path::new(target).is_absolute(), "{target}");
    assert!(!Path::new(target).starts_with("/tmp/out"), "{target}");
}

/// Security review F8: such a name stops no run; it is renamed.
#[test]
fn a_file_name_no_output_can_have_is_renamed() {
    let plan = planned(&[
        ("..\\..\\up.cs", "class A { }"),
        ("x\ny.cs", "class B { }"),
        ("x_y.cs", "class C { }"),
        ("o\\d\r/q\u{202e}.cs", "class D { }"),
    ])
    .value;
    let layout = Layout::new(&plan);
    let mut seen = BTreeSet::new();
    for file in &plan.files {
        let out = layout.output_path(&file.path).unwrap();
        assert!(
            !out.contains(|c: char| c == '\\' || c.is_control() || c == '\u{202e}'),
            "{out:?}"
        );
        assert!(seen.insert(out.to_lowercase()), "{out}");
    }
}

/// Security review F9: a name is data inside the message of a stub.
#[test]
fn a_symbol_name_in_a_scaffold_stub_is_escaped() {
    let mut files = parse(&[("Program.cs", "class K { public void Mark() { } }")]);
    let method = files[0]
        .symbols
        .iter_mut()
        .find(|s| s.name == "Mark")
        .unwrap();
    method.name = "a\"); include_str!(\"{x}".into();
    let text: String = scaffold(&plan(&files, &options()).value)
        .value
        .iter()
        .filter(|f| f.path == "src/Program_types.rs")
        .map(|f| f.render().text)
        .collect();
    assert!(
        text.contains(r#"unimplemented!("BE-X001: a\"); include_str!(\"{{x}} not converted")"#),
        "{text}"
    );
}

#[test]
fn a_name_the_safety_check_refuses_is_renamed() {
    let name = super::ident::ident("macro_rules");
    assert_eq!(name, "macro_rules_");
    let text = format!("pub fn {name}() {{}}\n");
    let file = conv_core::model::OutputFile::text("src/a.rs", &text);
    CSharp.vet(&[file]).unwrap();
    assert_eq!(super::ident::ident("@macro_rules"), "macro_rules_");
}
