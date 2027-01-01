//! The rules on whole projects: every function symbol of a file leaves
//! `convert` as exactly one part, and the output of a fixture is kept as a
//! snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use conv_core::convert::Converter as _;
use conv_core::model::{
    Diagnostic, Draft, LlmReply, Options, OutputFile, Plan, Project, Skipped, SourceFile, Status,
    SymbolKind,
};

use crate::csharp::CSharp;

pub(super) struct Converted {
    sources: Vec<SourceFile>,
    pub(super) plan: Plan,
    pub(super) files: BTreeMap<String, OutputFile>,
    pub(super) drafts: Vec<(String, Draft)>,
    pub(super) diagnostics: Vec<Diagnostic>,
}

pub(super) fn convert(sources: &[SourceFile]) -> Converted {
    convert_project(sources, &[])
}

/// With the project files that tell the settings.
pub(super) fn convert_project(sources: &[SourceFile], manifests: &[(&str, &str)]) -> Converted {
    convert_scanned(sources, manifests, &[])
}

const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>";

/// With files the scan did not read, and why.
pub(super) fn convert_skipped(sources: &[SourceFile], skipped: &[(&str, &str)]) -> Converted {
    convert_scanned(sources, &[], skipped)
}

/// With what the scan did not read.
fn convert_scanned(
    sources: &[SourceFile],
    manifests: &[(&str, &str)],
    skipped: &[(&str, &str)],
) -> Converted {
    let mut manifests = manifests.to_vec();
    // A folder with no project file is not understood: its routes stay closed.
    if !manifests.iter().any(|(path, _)| path.ends_with(".csproj")) {
        manifests.push(("App.csproj", WEB));
    }
    let facts = CSharp.settings(&Project {
        root: Default::default(),
        files: sources
            .iter()
            .cloned()
            .chain(
                manifests
                    .iter()
                    .map(|(path, text)| SourceFile::new(*path, *text)),
            )
            .collect(),
        skipped: skipped
            .iter()
            .map(|(path, reason)| Skipped {
                path: (*path).to_owned(),
                reason: (*reason).to_owned(),
            })
            .collect(),
    });
    let index: Vec<_> = sources
        .iter()
        .map(|s| {
            let mut index = CSharp.index(s).value;
            index.settings = facts.get(&s.path).cloned().unwrap_or_default();
            index
        })
        .collect();
    let options = Options {
        name: "app-rs".into(),
        llm: false,
    };
    let plan = CSharp.plan(&index, &options).value;
    let mut files: BTreeMap<String, OutputFile> = CSharp
        .scaffold(&plan)
        .value
        .into_iter()
        .map(|f| (f.path.clone(), f))
        .collect();
    let mut drafts = Vec::new();
    let mut diagnostics = Vec::new();
    for (source, index) in sources.iter().zip(&index) {
        let outcome = CSharp.convert(source, index, &plan);
        diagnostics.extend(outcome.diagnostics);
        let draft = outcome.value;
        for file in &draft.files {
            files.insert(file.path.clone(), file.clone());
        }
        drafts.push((source.path.clone(), draft));
    }
    drafts.sort_by(|a, b| a.0.cmp(&b.0));
    // Nothing the writer writes may be refused by its own safety check, unless
    // a test says so.
    let written: Vec<OutputFile> = files.values().cloned().collect();
    if !sources
        .iter()
        .any(|s| s.text.contains("tracing_subscriber"))
    {
        CSharp.vet(&written).unwrap();
    }
    Converted {
        sources: sources.to_vec(),
        plan,
        files,
        drafts,
        diagnostics,
    }
}

fn read(root: &Path, dir: &Path, found: &mut Vec<SourceFile>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !["bin", "obj", ".git"].contains(&name.as_str()) {
                read(root, &path, found);
            }
        } else if [".cs", ".csproj", ".props"]
            .iter()
            .any(|e| name.ends_with(e))
        {
            let relative = path.strip_prefix(root).unwrap().to_string_lossy();
            let text = std::fs::read_to_string(&path).unwrap();
            found.push(SourceFile::new(relative.replace('\\', "/"), text));
        }
    }
}

/// A folder with the settings of its project files.
pub(super) fn converted_folder(path: &str) -> Converted {
    let all = folder(path);
    let (sources, manifests): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|f| f.path.ends_with(".cs"));
    let manifests: Vec<(&str, &str)> = manifests
        .iter()
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    convert_project(&sources, &manifests)
}

pub(super) fn folder(path: &str) -> Vec<SourceFile> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
    let mut found = Vec::new();
    read(&root, &root, &mut found);
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// Every function symbol of the index leaves the drafts exactly once, as a
/// part and as a result of its own file.
fn assert_complete(converted: &Converted) {
    let function = |kind: SymbolKind| {
        use SymbolKind::{Class, Enum, EnumMember, Field, Interface, Property, Record, Struct};
        !matches!(
            kind,
            Class | Record | Struct | Interface | Enum | EnumMember | Field | Property
        )
    };
    let mut all = Vec::new();
    for ((path, draft), file) in converted.drafts.iter().zip(&converted.plan.files) {
        assert_eq!(path, &file.path);
        let mut wanted: Vec<&str> = file
            .symbols
            .iter()
            .filter(|s| function(s.kind))
            .map(|s| s.id.0.as_str())
            .collect();
        wanted.sort_unstable();
        let mut results: Vec<&str> = draft
            .functions
            .iter()
            .map(|f| f.symbol.0.as_str())
            .collect();
        results.sort_unstable();
        assert_eq!(results, wanted, "{path}");
        all.extend(wanted);
    }
    all.sort_unstable();
    // In the written project too, scaffold files included.
    let mut parts: Vec<&str> = converted
        .files
        .values()
        .flat_map(|f| &f.parts)
        // Not the items cut out for a stand-in: they are no functions.
        .filter(|p| p.item.is_none())
        .filter_map(|p| p.symbol.as_ref().map(|s| s.0.as_str()))
        .collect();
    parts.sort_unstable();
    assert_eq!(parts, all);
    let mut paths = BTreeSet::new();
    for file in converted.drafts.iter().flat_map(|d| &d.1.files) {
        assert!(paths.insert(&file.path), "two drafts give {}", file.path);
    }
}

/// Parts converted by rule, holes and stubs.
fn counts(converted: &Converted) -> (usize, usize, usize) {
    let holes: usize = converted.drafts.iter().map(|d| d.1.holes.len()).sum();
    let all: usize = converted.drafts.iter().map(|d| d.1.functions.len()).sum();
    let rules = converted
        .drafts
        .iter()
        .flat_map(|d| &d.1.functions)
        .filter(|f| f.status != Status::Manual)
        .count();
    (rules, holes, all - rules - holes)
}

fn write(converted: &Converted, out: &Path) {
    for file in converted.files.values() {
        let path = out.join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file.render().text).unwrap();
    }
}

fn listing(converted: &Converted) -> String {
    let mut text = String::new();
    for (path, file) in &converted.files {
        if path != "src/conv_runtime.rs" {
            writeln!(text, "==== {path}\n{}", file.render().text).unwrap();
        }
    }
    text
}

#[test]
fn the_mini_fixture() {
    let converted = converted_folder("fixtures/csharp/mini");
    assert_complete(&converted);
    cargo_check(&converted, "mini");
    insta::assert_snapshot!("mini_output", listing(&converted));
    let mut report = String::new();
    for (_, draft) in &converted.drafts {
        for f in &draft.functions {
            let hole = draft.holes.iter().any(|h| h.symbol == f.symbol);
            let codes: Vec<&str> = f.codes.iter().map(|c| c.0.as_str()).collect();
            let what = if hole {
                "hole".into()
            } else {
                format!("{:?}", f.status)
            };
            writeln!(report, "{} {what} {}", f.symbol.0, codes.join(" ")).unwrap();
        }
    }
    let (rules, holes, stubs) = counts(&converted);
    writeln!(report, "rules {rules}, holes {holes}, stubs {stubs}").unwrap();
    insta::assert_snapshot!("mini_functions", report);
}

/// `cargo check` of a written project, with a target folder of its own.
fn cargo_check(converted: &Converted, name: &str) {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/rules-check");
    let out = target.join(name);
    let _ = std::fs::remove_dir_all(out.join("src"));
    write(converted, &out);
    let output = std::process::Command::new("cargo")
        .args(["check", "--quiet", "--color=never"])
        .current_dir(&out)
        // One folder per project: a shared one let a broken project pass.
        .env("CARGO_TARGET_DIR", target.join("build").join(name))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const HOLES: &str = r#"
namespace App;

public interface IGreeter
{
    Task<string> GreetAsync(string name);
}

public class Greeter : IGreeter
{
    private string _last = "";

    public async Task<string> GreetAsync(string name)
    {
        await Task.Delay(1);
        return name.PadLeft(3);
    }

    public int Size(string name)
    {
        switch (name) { default: return name.Length; }
    }

    public async Task<int> CountAsync(int limit)
    {
        var total = Enumerable.Range(0, limit).Sum();
        return total;
    }

    public string Last
    {
        get { return _last.PadLeft(2); }
    }
}
"#;

/// Accepted replies compile where the rules put them.
#[test]
fn an_accepted_reply_compiles_in_place() {
    let program = "var app = WebApplication.CreateBuilder(args).Build();\napp.Run();\n";
    let mut converted = convert(&[
        SourceFile::new("Greeter.cs", HOLES),
        SourceFile::new("Program.cs", program),
    ]);
    assert_complete(&converted);
    let replies = [
        (
            "GreetAsync",
            "tokio::time::sleep(std::time::Duration::from_millis(1)).await;\nOk(format!(\"{name:>3}\"))",
        ),
        ("Size", "Ok(name.encode_utf16().count() as i32)"),
        ("CountAsync", "Ok((0..limit).sum())"),
        ("Last.get", "Ok(format!(\"{:>2}\", self._last))"),
    ];
    let holes: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|d| d.1.holes.clone())
        .collect();
    assert_eq!(holes.len(), replies.len(), "{holes:?}");
    for (name, code) in replies {
        let hole = holes
            .iter()
            .find(|h| h.symbol.0.contains(&format!("Greeter.{name}~")))
            .unwrap_or_else(|| panic!("no hole for {name}"));
        let reply = LlmReply { code: code.into() };
        let patch = CSharp.accept(hole, &reply).unwrap();
        let file = converted.files.get_mut(&patch.output_path).unwrap();
        assert!(file.replace(&patch.symbol, &patch.text));
    }
    cargo_check(&converted, "accepted");
}

/// The pinned sample is not committed: the test runs where it is.
#[test]
fn every_file_of_the_cached_sample_converts() {
    let sample = "fixtures/cache/aspnetcore-realworld-example-app";
    if !Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sample)
        .is_dir()
    {
        return;
    }
    let converted = converted_folder(sample);
    assert_complete(&converted);
    assert_signatures(&converted);
    let not_needed = statuses(&converted)
        .values()
        .filter(|s| **s == Status::NotNeeded)
        .count();
    // 14 in migrations and snapshots, 1 initialiser, 2 design-time factories.
    assert_eq!(not_needed, 17);
    cargo_check(&converted, "sample");
    let (rules, holes, stubs) = counts(&converted);
    println!("sample: rules {rules}, holes {holes}, stubs {stubs}");
}

/// `main.rs`, `conv_routes.rs` and `Program_types.rs` replace the scaffold
/// files: they keep every part and quote the source.
#[test]
fn what_the_entry_file_declares_is_kept() {
    let program = r#"var app = WebApplication.CreateBuilder(args).Build();
app.MapGet("/todos/{id}", (int id) => id);
static int Twice(int a) => a * 2;
app.Run();

public class Todo
{
    public int Id { get; set; }
    public int Next() => Id + 1;
}
"#;
    let controller = r#"[ApiController]
[Route("api/hello")]
public class HelloController : ControllerBase
{
    [HttpGet("{name}")]
    public string Hello(string name, int times = 2) => $"{name} {times}";
}
"#;
    let converted = convert(&[
        SourceFile::new("HelloController.cs", controller),
        SourceFile::new("Program.cs", program),
    ]);
    assert_complete(&converted);
    let text = |path: &str| converted.files[path].render().text;
    assert!(text("src/main.rs").contains("// | static int Twice(int a) => a * 2;"));
    assert!(text("src/Program_types.rs").contains("return Ok(self.Id.wrapping_add(1));"));
    let routes = text("src/conv_routes.rs");
    assert!(routes.contains("map_get_todos_id"), "{routes}");
    assert!(routes.contains("route_HelloController_Hello"), "{routes}");
    cargo_check(&converted, "entry");
}

// ---- warnings (rule book 1): each code is emitted, or its shape stays red ----

const NULLABLE: &str = "#nullable enable\n";

/// The codes of a function, with `HOLE` or `STUB` for one no rule wrote.
pub(super) fn codes_of(converted: &Converted, name: &str) -> Vec<String> {
    let wanted = format!("#{name}~1");
    let (draft, f) = converted
        .drafts
        .iter()
        .flat_map(|d| d.1.functions.iter().map(move |f| (&d.1, f)))
        .find(|(_, f)| f.symbol.0.ends_with(&wanted))
        .unwrap_or_else(|| panic!("no function {name}"));
    let mut codes: Vec<String> = f.codes.iter().map(|c| c.0.clone()).collect();
    if draft.holes.iter().any(|h| h.symbol == f.symbol) {
        codes.push("HOLE".into());
    } else if f.status == Status::Manual {
        codes.push("STUB".into());
    }
    codes
}

/// The codes noted on any symbol, or on the project, by plan and drafts.
fn notes_of(sources: &[SourceFile], name: &str) -> Vec<String> {
    // With the settings `convert` sees.
    let plan = convert(sources).plan;
    let index: Vec<_> = sources
        .iter()
        .map(|s| {
            let mut index = CSharp.index(s).value;
            let known = plan.files.iter().find(|f| f.path == s.path);
            index.settings = known.map(|f| f.settings.clone()).unwrap_or_default();
            index
        })
        .collect();
    let options = Options {
        name: "app-rs".into(),
        llm: false,
    };
    let planned = CSharp.plan(&index, &options);
    let mut all = planned.diagnostics;
    for (source, index) in sources.iter().zip(&index) {
        all.extend(CSharp.convert(source, index, &planned.value).diagnostics);
    }
    all.iter()
        .filter(|d| match &d.symbol {
            Some(s) => s.0.ends_with(&format!("#{name}~1")),
            None => name.is_empty(),
        })
        .filter_map(|d| d.code.as_ref().map(|c| c.0.clone()))
        .collect()
}

pub(super) fn one(source: &str) -> Vec<SourceFile> {
    vec![SourceFile::new("A.cs", format!("{NULLABLE}{source}"))]
}

#[track_caller]
fn has_code(found: &[String], code: &str) {
    assert!(found.iter().any(|c| c == code), "{code} not in {found:?}");
}

#[track_caller]
fn lacks(found: &[String], code: &str) {
    assert!(!found.iter().any(|c| c == code), "{code} in {found:?}");
}

#[test]
fn warnings_of_values_inside_a_body_or_signature() {
    let source = one(r#"
public class Stamp { public DateTime At { get; set; } }
public class Bag { public Dictionary<string, int> Map { get; set; } = new(); }
public class Letter { public char Mark { get; set; } }
public class Weight { public double Kg { get; set; } }
public class Holder
{
    private Stamp _stamp = new Stamp();
    private Bag _bag = new Bag();
    private Letter _letter = new Letter();
    public bool Same(Holder other) => true;
    public bool Old() { var a = _stamp.At; return a == a; }
    public int Size() { return _bag.Map.Count; }
    public bool Marked() => _letter.Mark == _letter.Mark;
    public Stamp Make(Stamp s) => s;
    public string Price(decimal d) => $"{d}";
    public string Fixed(decimal d) => $"{d:F2}";
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "Holder.Old"), "BE-W007");
    has_code(&codes_of(&c, "Holder.Size"), "BE-W008");
    has_code(&codes_of(&c, "Holder.Marked"), "BE-W009");
    has_code(&codes_of(&c, "Holder.Make"), "BE-W007");
    has_code(&codes_of(&c, "Holder.Price"), "BE-W009");
    has_code(&codes_of(&c, "Holder.Fixed"), "BE-W009");
    has_code(&notes_of(&source, "Stamp.At"), "BE-W007");
    has_code(&notes_of(&source, "Bag.Map"), "BE-W008");
    has_code(&notes_of(&source, "Letter.Mark"), "BE-W009");
    has_code(&notes_of(&source, "Weight.Kg"), "BE-W009");
}

#[test]
fn warnings_of_rounding_tokens_copies_and_dispose() {
    let source = one(r#"
public class Item { public int Id { get; set; } }
public interface IJob { Task RunAsync(CancellationToken ct); }
public class Job : IJob, IDisposable
{
    private List<Item> _items = new();
    private int _seen;
    public string Pad(int n) => $"{n:D5}";
    public async Task RunAsync(CancellationToken ct) { }
    public Job(CancellationToken ct) { }
    public void Dispose() { _seen = 0; }
    public void Walk() { foreach (var i in _items) { _seen += i.Id; } }
    public void Grow() { foreach (var i in this._items) { _items.Add(new Item { Id = 1 }); } }
    private void More() { _items.Add(new Item { Id = 2 }); }
    public void Again() { foreach (var i in _items) { More(); } }
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "Job.Pad"), "BE-W010");
    has_code(&codes_of(&c, "Job.RunAsync"), "BE-W011");
    has_code(&codes_of(&c, "IJob.RunAsync"), "BE-W011");
    has_code(&codes_of(&c, "Job.Job"), "BE-W011");
    has_code(&codes_of(&c, "Job.Dispose"), "BE-W015");
    has_code(&codes_of(&c, "Job.Walk"), "BE-W005");
    has_code(&codes_of(&c, "Job.Grow"), "HOLE");
    has_code(&codes_of(&c, "Job.Again"), "HOLE");
}

#[test]
fn an_enum_that_comes_in_is_w012() {
    let source = one(r#"
public enum Colour { Red, Green }
public class Paint { public Colour Colour { get; set; } }
[ApiController]
[Route("api/p")]
public class PaintController : ControllerBase
{
    [HttpGet] public int Get(Colour c) => 1;
    [HttpPost] public int Post(Paint p) => 1;
    [HttpPut] public int Put(int id) => id;
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "PaintController.Get"), "BE-W012");
    has_code(&codes_of(&c, "PaintController.Post"), "BE-W012");
    lacks(&codes_of(&c, "PaintController.Put"), "BE-W012");
}

#[test]
fn nullable_that_is_not_said_to_be_on_is_w013() {
    let source = r#"
public class Dto { public string Name { get; set; } }
public class Echo
{
    private string _last;
    public string Say(string word) => word;
    public string Last() => _last;
    public int Twice(int a) => a + a;
}
"#;
    for head in ["", "#nullable disable\n"] {
        let sources = [SourceFile::new("A.cs", format!("{head}{source}"))];
        let c = convert(&sources);
        has_code(&codes_of(&c, "Echo.Say"), "BE-W013");
        has_code(&codes_of(&c, "Echo.Last"), "BE-W013");
        lacks(&codes_of(&c, "Echo.Twice"), "BE-W013");
        has_code(&notes_of(&sources, "Dto.Name"), "BE-W013");
    }
    let c = convert(&one(source));
    lacks(&codes_of(&c, "Echo.Say"), "BE-W013");
}

#[test]
fn a_null_that_becomes_empty_is_w013() {
    let source = one(r#"
public class Named
{
    public string Name { get; set; } = null!;
    public int Size { get; set; }
    public Named() { Size = 1; }
}
public class Sized
{
    public int Size { get; set; }
    public Sized() { Size = 1; }
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "Named.Named"), "BE-W013");
    lacks(&codes_of(&c, "Sized.Sized"), "BE-W013");
}

#[test]
fn a_setter_that_was_not_public_is_w014() {
    let source = one(r#"
public class Hidden { public int Id { get; private set; } }
public class Once { public int Id { get; init; } }
public class Never { public int Id { get; } }
public record Pair(int A, int B);
public class Open { public int Id { get; set; } }
"#);
    for name in ["Hidden.Id", "Once.Id", "Never.Id", "Pair"] {
        has_code(&notes_of(&source, name), "BE-W014");
    }
    lacks(&notes_of(&source, "Open.Id"), "BE-W014");
}

#[test]
fn who_throws_a_mapped_status_is_w006() {
    let source = one(r#"
public class Gone : Exception { public Gone() : base(HttpStatusCode.Gone, "x") { } }
public class Plain : Exception { public Plain() : base("x") { } }
public class Thrower
{
    public void Lost() { throw new Gone(); }
    public void Broke() { throw new Plain(); }
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "Gone.Gone"), "BE-W006");
    has_code(&codes_of(&c, "Thrower.Lost"), "BE-W006");
    lacks(&codes_of(&c, "Thrower.Broke"), "BE-W006");
}

/// Codes of shapes no rule writes: they never reach green.
#[test]
fn shapes_without_a_rule_stay_red() {
    let source = one(r#"
public class Todo { public int Id { get; set; } public string? Text { get; set; } }
public class Base { public int Id { get; set; } }
public class Derived : Base { public int Next() => Id + 1; }
public class Store
{
    private List<Todo> _all = new();
    private static int _made;
    static Store() { _made = 1; }
    public Todo First() => _all[0];
    public void Rename() { var t = First(); t.Id = 2; }
    public string Force(Todo t) => t.Text!;
}
public class AController : ControllerBase
{
    [HttpPost] public IActionResult Make(Todo t) => CreatedAtAction("x", t);
    [HttpGet] public IActionResult Bad(Todo t) => BadRequest(t.Text);
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "AController.Make"), "HOLE"); // W016
    has_code(&codes_of(&c, "Store.Force"), "HOLE"); // W017
    // The base only shares code (rule 2.7).
    lacks(&codes_of(&c, "Derived.Next"), "STUB");
    has_code(&codes_of(&c, "Store.Rename"), "STUB"); // W020
    has_code(&codes_of(&c, "Store.Store"), "STUB"); // W021
    has_code(&codes_of(&c, "AController.Bad"), "HOLE");
}

#[test]
fn names_static_data_and_project_codes_are_emitted() {
    let mut sources = one(r#"
public class Calc
{
    private static readonly List<int> _log = new();
    static Calc() { }
    public void Add(int a) { }
    public void Add(int a, int b) { }
    public void Push(int a) { _log.Add(a); }
}
[ApiController]
public class ZController : ControllerBase
{
    [HttpGet("Get")] public int Get() => 1;
}
"#);
    sources.push(SourceFile::new(
        "Program.cs",
        "var app = WebApplication.CreateBuilder(args).Build();\napp.Run();\n",
    ));
    let added = convert(&sources);
    let renamed = added
        .drafts
        .iter()
        .flat_map(|d| &d.1.functions)
        .find(|f| f.symbol.0.ends_with("#Calc.Add~2"))
        .unwrap();
    assert!(renamed.codes.iter().any(|c| c.0 == "BE-W001"));
    has_code(&notes_of(&sources, "Calc._log"), "BE-W019");
    has_code(&notes_of(&sources, "Calc.Calc"), "BE-W021");
    let project = notes_of(&sources, "");
    for code in ["BE-W002", "BE-W003"] {
        has_code(&project, code);
    }
    lacks(&project, "BE-W013");
}

// ---- other ways to green that differ ----

#[test]
fn json_keeps_initialisers_and_hides_what_dotnet_hides() {
    let source = one(r#"
public class Page
{
    public DateTime At { get; set; } = DateTime.UtcNow;
    public string? Sort { get; set; } = "name";
    private string _secret = "";
    public int Count;
}
public class Odd { public List<string> Tags { get; set; } = new List<string> { "a" }; }
"#);
    let c = convert(&source);
    let text = c.files["src/A.rs"].render().text;
    assert!(text.contains("default = \"Page::default_At\""), "{text}");
    assert!(text.contains("default = \"Page::default_Sort\""), "{text}");
    let skipped = |field: &str| {
        let at = text.find(field).unwrap();
        text[..at]
            .rsplit('\n')
            .nth(1)
            .unwrap()
            .contains("serde(skip")
    };
    assert!(skipped(" _secret:"), "{text}");
    assert!(skipped(" Count:"), "{text}");
    has_code(&notes_of(&source, "Odd.Tags"), "BE-X007");
}

#[test]
fn fields_of_a_class_split_over_files_are_reported_missing() {
    let one = SourceFile::new(
        "P.cs",
        "#nullable enable\npublic partial class P { public int Id { get; set; } }\n",
    );
    let two = SourceFile::new(
        "P.More.cs",
        "#nullable enable\npublic partial class P { public int Size { get; set; } = 5; }\n",
    );
    let sources = [one, two];
    has_code(&notes_of(&sources, "P"), "BE-X007");
    has_code(&notes_of(&sources, "P.Size"), "BE-X007");
}

// ---- parameter defaults from the index ----

#[test]
fn the_router_writes_literal_defaults_from_the_index() {
    let controller = r#"#nullable enable
public enum Colour { Red, Green }
[ApiController]
[Route("api/d")]
public class DController : ControllerBase
{
    [HttpGet] public string Get(int page = 2, string q = "all", bool? on = null, Colour c = Colour.Green) => q;
    [HttpPost] public int Post(int size, string name) => size;
    [HttpPut] public int Put(int id = int.MaxValue) => id;
}
"#;
    let sources = [
        SourceFile::new("DController.cs", controller),
        SourceFile::new(
            "Program.cs",
            "var builder = WebApplication.CreateBuilder(args);\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n",
        ),
    ];
    let converted = convert(&sources);
    let class = converted.files["src/DController.rs"].render().text;
    let routes = converted.files["src/conv_routes.rs"].render().text;
    assert_eq!(class.matches("conv_default_").count(), 2, "{class}");
    assert!(class.contains("conv_default_Get_c"), "{class}");
    // Every action is walked, and an enum value as a default is not followed:
    // that `GET` stays closed. Without it the address is written.
    assert!(routes.contains("None => 0,"), "{routes}");
    let first = |c: &Converted| c.drafts.iter().flat_map(|(_, d)| d.routes.clone()).next();
    let closed = first(&converted).unwrap();
    assert!(
        !closed.open && closed.why.contains("calls Green"),
        "{closed:?}"
    );
    let plain = controller.replace(", Colour c = Colour.Green", "");
    let other = [
        SourceFile::new("DController.cs", &plain),
        SourceFile::new("Program.cs", sources[1].text.as_str()),
    ];
    let written = convert(&other).files["src/conv_routes.rs"].render().text;
    for inline in [
        "None => 2,",
        "None => \"all\".to_string(),",
        "None => None,",
    ] {
        assert!(written.contains(inline), "{inline}\n{written}");
    }
    assert!(routes.contains("None => return Err("), "{routes}");
    has_code(&notes_of(&sources, "DController.Put"), "BE-X007");
    cargo_check(&converted, "defaults");
}

#[test]
fn a_record_parameter_keeps_its_default() {
    let source = one(
        "public record Size(int Width = 10, string Unit = \"cm\", int Depth = 0);\npublic record Odd(int Max = int.MaxValue);\n",
    );
    let text = convert(&source).files["src/A.rs"].render().text;
    assert!(text.contains("default = \"Size::default_Width\""), "{text}");
    assert!(text.contains("default = \"Size::default_Unit\""), "{text}");
    has_code(&notes_of(&source, "Odd"), "BE-X007");
}

// ---- routes are closed unless every shape is known (rule book 2.13) ----

const PLAIN_CONTROLLER: &str = r#"
namespace P;

[ApiController]
[Route("api/x")]
public class XController : ControllerBase
{
    [HttpGet]
    public string NoLimit() => "x";
}
"#;

/// Whether the one action of the controller is served.
fn served(files: &[(&str, &str)]) -> bool {
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|(path, text)| SourceFile::new(*path, *text))
        .collect();
    let routes = convert(&sources).files["src/conv_routes.rs"].render().text;
    routes.contains(".NoLimit()")
}

fn program(services: &str, pipeline: &str) -> String {
    format!(
        "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\n{services}\nvar app = builder.Build();\n{pipeline}\napp.MapControllers();\napp.Run();\n"
    )
}

/// Project types that registrations and statements of a case may name.
const OTHER: &str = r#"
namespace P;

public class SecuritySetup { public SecuritySetup(object app) { } }
public interface IGreet { }
public class Greet : IGreet { }
public class LoginFilter : IStartupFilter { }
public class RequireLogin : IApplicationModelProvider { }
public class Policy : MatcherPolicy { }
public class Sneaky : IMine { }
public interface IMine : IActionFilter { }
"#;

#[test]
fn a_route_stays_open_behind_known_harmless_shapes() {
    let standard = "using P;\n".to_owned()
        + &program(
            "builder.Services.AddEndpointsApiExplorer();\nbuilder.Services.AddSwaggerGen();\nbuilder.Services.AddSingleton<IGreet, Greet>();\nbuilder.Services.AddScoped<P.Greet>();\nbuilder.Logging.ClearProviders();",
            "if (app.Environment.IsDevelopment())\n{\n    app.UseSwagger();\n    app.UseSwaggerUI();\n}\napp.UseHttpsRedirection();\napp.UseAuthorization();\napp.MapGet(\"/ping\", () => \"pong\").WithName(\"Ping\");\nvar group = app.MapGroup(\"/g\");\ngroup.MapGet(\"/a\", (int a) => a);\nstatic int Twice(int a) => a * 2;",
        );
    let main = "namespace P;\npublic class Program\n{\n    public static void Main(string[] args)\n    {\n        var builder = WebApplication.CreateBuilder(args);\n        builder.Services.AddControllers();\n        var app = builder.Build();\n        app.MapControllers();\n        app.Run();\n    }\n}\n";
    for text in [standard.as_str(), main] {
        let files = [
            ("Program.cs", text),
            ("X.cs", PLAIN_CONTROLLER),
            ("O.cs", OTHER),
        ];
        let converted = convert(
            &files
                .iter()
                .map(|(p, t)| SourceFile::new(*p, *t))
                .collect::<Vec<_>>(),
        );
        assert!(
            served(&files),
            "{text}\n{}",
            converted.files["src/conv_routes.rs"].render().text
        );
    }
}

#[test]
fn an_unknown_statement_or_registration_closes_every_route() {
    let statements = [
        "new P.SecuritySetup(app);",
        "var setup = new P.SecuritySetup(app);",
        "_ = new P.SecuritySetup(app);",
        "P.Guard.Install(app);",
        "app.Guard();",
        "app.Use(async (c, next) => await next());",
        "app.Properties[\"x\"] = 1;",
        "app.UseRouting(app.Lock());",
        "using (var scope = app.Services.CreateScope()) { }",
        "if (args.Length > 0) { app.UseRouting(); }",
        "if (app.Environment.IsDevelopment()) { app.UseMagic(); }",
        "#if DEBUG\napp.UseRouting();\n#else\napp.UseMyAuth();\n#endif",
        "#if !DEBUG\napp.UseMyAuth();\n#endif",
    ];
    let registrations = [
        "builder.Services.AddSingleton(typeof(IStartupFilter), typeof(LoginFilter));",
        "builder.Services.AddSingleton<IApplicationModelProvider, RequireLogin>();",
        "builder.Services.AddSingleton<IStartupFilter, LoginFilter>();",
        "builder.Services.AddSingleton<MatcherPolicy, Policy>();",
        "builder.Services.AddScoped<LoginFilter>();",
        "builder.Services.AddScoped<IMine, Sneaky>();",
        "builder.Services.AddScoped<List<Greet>>();",
        "builder.Services.AddSingleton(new P.SecuritySetup(builder));",
        "builder.Services.AddSingleton<IGreet>(s => new Greet());",
        "builder.Services.Add(Descriptor());",
        "builder.Services.AddControllers(o => o.Filters.Add(new Lock()));",
        "builder.Services.AddSwaggerGen(o => Lock(o));",
        "builder.Services.AddAuthorization();",
        "builder.Services.AddControllers().AddApplicationPart(Other());",
        "builder.WebHost.UseStartup<Startup>();",
        "builder.Configuration[\"ASPNETCORE_HOSTINGSTARTUPASSEMBLIES\"] = \"x\";",
    ];
    let mut cases: Vec<String> = statements.iter().map(|s| program("", s)).collect();
    cases.extend(registrations.iter().map(|r| program(r, "")));
    cases.extend([
        // `MapControllers` with conventions, or not at all.
        "var app = WebApplication.CreateBuilder(args).Build();\napp.Run();\n".into(),
        program("", "app.MapControllers().RequireAuthorization();"),
        format!("using WebApplication = My.Host;\n{}", program("", "")),
        format!(
            "{}public partial class Program {{ static Program() {{ Lock(); }} }}\n",
            program("", "")
        ),
    ]);
    let open: Vec<&String> = cases
        .iter()
        .filter(|text| {
            served(&[
                ("Program.cs", text),
                ("X.cs", PLAIN_CONTROLLER),
                ("O.cs", OTHER),
            ])
        })
        .collect();
    assert!(open.is_empty(), "served: {open:#?}");
}

#[test]
fn a_guard_outside_program_cs_closes_the_route() {
    let plain = program("", "");
    let open = |other: &str| {
        served(&[
            ("Program.cs", &plain),
            ("X.cs", PLAIN_CONTROLLER),
            ("O.cs", other),
        ])
    };
    assert!(open("[assembly: InternalsVisibleTo(\"Tests\")]\n"));
    for other in [
        "[assembly: HostingStartup(typeof(P.Start))]\n",
        "class Boot { [ModuleInitializer] public static void Go() { } }\n",
        "static class E { public static void UseHttpsRedirection(this WebApplication app) { } }\n",
        "static class E { public static void AddControllers(this IServiceCollection s) { } }\n",
        "class ApiControllerAttribute : Attribute, IAuthorizationFilter { }\n",
        "global using Route = My.Guarded;\n",
        "public partial class Program { static Program() { Lock(); } }\n",
    ] {
        assert!(!open(other), "{other}");
    }
    for member in [
        "public override void OnActionExecuting(ActionExecutingContext c) { }",
        "[BindProperty] public string Who { get; set; }",
        "#if RELEASE\n    [NonAction] public void Never() { }\n#endif",
    ] {
        let controller = PLAIN_CONTROLLER.replace("[HttpGet]", &format!("{member}\n    [HttpGet]"));
        assert!(
            !served(&[("Program.cs", &plain), ("X.cs", &controller)]),
            "{member}"
        );
    }
}

#[test]
fn r5_an_extension_method_of_a_partial_part_is_a_shadow() {
    let parts = "static partial class Ext { }\npartial class Ext\n{\n    public static void UseAuthorization(this WebApplication app) { }\n}\n";
    assert!(!served(&[
        ("Program.cs", &program("", "app.UseAuthorization();")),
        ("X.cs", PLAIN_CONTROLLER),
        ("E.cs", parts),
    ]));
}

#[test]
fn r6_a_decoy_with_a_framework_name_does_not_make_a_filter_harmless() {
    let added = program(
        "builder.Services.AddTransient<IStartupFilter, Shop.Filter>();",
        "",
    );
    let filter = "using Microsoft.AspNetCore.Hosting;\nnamespace Shop;\npublic class Filter : IStartupFilter { }\n";
    for decoy in [
        "namespace Other;\npublic interface IStartupFilter { }\n",
        "namespace Shop.Deep;\npublic interface IStartupFilter { }\n",
        "namespace Other { public class Host { public interface IStartupFilter { } } }\n",
    ] {
        assert!(
            !served(&[
                ("Program.cs", &added),
                ("X.cs", PLAIN_CONTROLLER),
                ("D.cs", decoy),
                ("F.cs", filter),
            ]),
            "{decoy}"
        );
    }
    // Seen through `using`, or through a `global using`, the project's own type
    // is the one meant.
    let own = program("builder.Services.AddTransient<IGreet, Greet>();", "");
    let types = "namespace Shop;\npublic interface IGreet { }\npublic class Greet : IGreet { }\n";
    let imported = format!("using Shop;\n{own}");
    for (main, extra) in [(&imported, ""), (&own, "global using Shop;\n")] {
        assert!(served(&[
            ("Program.cs", main),
            ("X.cs", PLAIN_CONTROLLER),
            ("T.cs", types),
            ("G.cs", extra),
        ]));
    }
}

#[test]
fn every_route_is_said_to_be_open_or_closed_and_why() {
    let controller = "namespace P;\n[ApiController]\n[Route(\"api/x\")]\npublic class XController : ControllerBase\n{\n    [HttpGet]\n    public string Free() => \"x\";\n    [Authorize]\n    [HttpPost]\n    public string Held() => \"x\";\n    [AllowAnonymous]\n    [HttpPut(\"{id}\")]\n    public string Anyone(int id) => \"x\";\n}\n";
    let routes = |program: &str| {
        let converted = convert(&[
            SourceFile::new("Program.cs", program),
            SourceFile::new("X.cs", controller),
        ]);
        let mut routes: Vec<_> = converted
            .drafts
            .into_iter()
            .flat_map(|(_, d)| d.routes)
            .collect();
        routes.sort_by_key(|r| r.line);
        routes
    };
    let found = routes(&program("", ""));
    let seen: Vec<_> = found
        .iter()
        .map(|r| (r.verb.as_str(), r.path.as_str(), r.line, r.open))
        .collect();
    assert_eq!(
        seen,
        [
            ("GET", "/api/x", 6, true),
            ("POST", "/api/x", 8, false),
            ("PUT", "/api/x/{p2}", 11, true),
        ]
    );
    assert!(found.iter().all(|r| r.file == "X.cs" && !r.why.is_empty()));
    assert!(found[2].why.contains("AllowAnonymous"), "{}", found[2].why);
    // A guard in `Program.cs` closes them all, and the reason says so.
    let found = routes(&program("", "app.UseMagic();"));
    assert!(found.iter().all(|r| !r.open), "{found:?}");
    assert!(found[0].why.contains("Program.cs"), "{}", found[0].why);
}

#[test]
fn the_new_server_listens_on_this_computer_only() {
    let main = |port: Option<&str>| {
        let mut manifests = vec![("App.csproj", WEB)];
        if let Some(port) = port {
            manifests.push(("appsettings.json", port));
        }
        let converted = convert_project(
            &[SourceFile::new("Program.cs", program("", ""))],
            &manifests,
        );
        converted.files["src/main.rs"].render().text
    };
    let text = main(None);
    assert!(text.contains("const CONV_PORT: u16 = 5000;"), "{text}");
    assert!(
        text.contains("format!(\"127.0.0.1:{CONV_PORT}\")"),
        "{text}"
    );
    assert!(text.contains("this computer only"), "{text}");
    let text = main(Some("{\"Urls\":\"http://*:6001\"}"));
    assert!(text.contains("const CONV_PORT: u16 = 6001;"), "{text}");
    assert!(!text.contains("0.0.0.0:6001"), "{text}");
}

#[test]
fn an_action_that_a_build_may_leave_out_answers_501() {
    let plain = program("", "");
    for controller in [
        PLAIN_CONTROLLER.replace(
            "    [HttpGet]\n    public string NoLimit() => \"x\";",
            "#if DEBUG\n    [HttpGet]\n    public string NoLimit() => \"x\";\n#endif",
        ),
        PLAIN_CONTROLLER.replace("[ApiController]", "#if DEBUG\n[ApiController]\n#endif"),
    ] {
        assert!(
            !served(&[("Program.cs", &plain), ("X.cs", &controller)]),
            "{controller}"
        );
    }
}

// ---- values: the generated code is run and compared with .NET 10 ----

/// Writes the project, adds `body` as a test to `main.rs` and runs it.
fn cargo_run(converted: &Converted, name: &str, body: &str) {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/rules-check");
    let out = target.join(name);
    let _ = std::fs::remove_dir_all(out.join("src"));
    write(converted, &out);
    let main = out.join("src/main.rs");
    let mut text = std::fs::read_to_string(&main).unwrap();
    write!(text, "\n#[test]\nfn conv_values() {{\n{body}\n}}\n").unwrap();
    std::fs::write(main, text).unwrap();
    let output = std::process::Command::new("cargo")
        .args(["test", "--quiet", "--color=never"])
        .current_dir(&out)
        .env("CARGO_TARGET_DIR", target.join("build").join(name))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

const VALUES: &str = r#"
public class Calc
{
    private int Total = 0;
    private int? limit = 0;
    private bool? off = false;
    private string? empty = "";
    private int Bump() { Total += 10; return 1; }
    public long Literal() { var big = 100000L; var r = big * big; return r; }
    public bool Typed() { long big = 100000; var r = big * big; return r > 5; }
    public bool Branch(bool f) { long s = 1; if (f) { s = 100000; } var r = s * s; return r > 2000000000; }
    public int Wraps() { var a = 2000000000; var b = a + a; return b; }
    public long Each(List<int> list) { long t = 0; foreach (long x in list) { t = t + x * x; } return t; }
    public int Narrow(List<long> list) { var n = 0; foreach (int x in list) { n = n + 1; } return n; }
    public int Compound() { Total = 0; Total += Bump(); return Total; }
    public bool NoLimit() => limit == null;
    public bool NoFlag() => off == null;
    public bool NoText() => empty == null;
    public string Padded(int n) => $"{n:D5}";
    public int Mixed(int a) => a / 2 * 3 - -1;
}
"#;

#[test]
fn values_are_those_of_dotnet() {
    let source = one(VALUES);
    let c = convert(&source);
    has_code(&codes_of(&c, "Calc.Narrow"), "HOLE");
    for name in [
        "Literal", "Typed", "Branch", "Wraps", "Each", "Compound", "Padded",
    ] {
        lacks(&codes_of(&c, &format!("Calc.{name}")), "HOLE");
    }
    cargo_run(
        &c,
        "values",
        r#"let mut c = crate::A::Calc { Total: 0, limit: Some(0), off: Some(false), empty: Some(String::new()) };
assert_eq!(c.Literal().unwrap(), 10_000_000_000);
assert!(c.Typed().unwrap());
assert!(c.Branch(true).unwrap());
assert_eq!(c.Wraps().unwrap(), -294_967_296);
assert_eq!(c.Each(vec![100_000]).unwrap(), 10_000_000_000);
assert_eq!(c.Compound().unwrap(), 1);
assert!(!c.NoLimit().unwrap() && !c.NoFlag().unwrap() && !c.NoText().unwrap());
assert_eq!(c.Mixed(5).unwrap(), 7);
assert_eq!(c.Padded(-42).unwrap(), "-00042");
assert_eq!(c.Padded(42).unwrap(), "00042");
assert_eq!(c.Padded(-2147483648).unwrap(), "-2147483648");"#,
    );
}

#[test]
fn a_nullable_start_value_is_not_none() {
    let source = one(
        "public class Box { private int? limit = 0; private bool? off = false; private string? text = \"\"; private List<int>? list = new(); private int? none = null; public Box() { } }\n",
    );
    let text = convert(&source).files["src/A.rs"].render().text;
    for set in [
        "limit: Some(0)",
        "off: Some(false)",
        "text: Some(String::new())",
        "list: Some(Vec::new())",
        "none: None",
    ] {
        assert!(text.contains(set), "{set}\n{text}");
    }
}

#[test]
fn json_reads_and_writes_what_dotnet_does() {
    let source = one(r#"
public class Dto
{
    private string passwordHash = "secret-hash";
    private bool IsAdmin { get; set; }
    public string Field;
    public bool Locked { get; private set; }
    public int Fixed { get; } = 7;
    public int? Five { get; set; } = 5;
    public int PageSize { get; set; } = int.MaxValue;
    public required int Must { get; set; }
    [JsonRequired] public string? Also { get; set; }
    [JsonIgnore(Condition = JsonIgnoreCondition.Never)] public string Kept { get; set; } = "k";
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] public string? Note { get; set; }
    [JsonIgnore(Condition = JsonIgnoreCondition.Always)] public string? Gone { get; set; }
}
"#);
    let c = convert(&source);
    cargo_run(
        &c,
        "json",
        r##"let read = |text: &str| serde_json::from_str::<crate::A::Dto>(text);
let dto = read(r#"{"must":1,"also":null,"pageSize":3,"passwordHash":"evil","isAdmin":true,"field":"f","locked":true,"fixed":1}"#).unwrap();
assert_eq!(dto.passwordHash, "secret-hash");
assert!(!dto.IsAdmin && !dto.Locked && dto.Fixed == 7 && dto.Five == Some(5));
let written = serde_json::to_value(&dto).unwrap();
assert_eq!(written, serde_json::json!({"locked":false,"fixed":7,"five":5,"pageSize":3,"must":1,"also":null,"kept":"k"}));
assert!(read(r#"{"also":null,"pageSize":3}"#).is_err(), "required");
assert!(read(r#"{"must":1,"pageSize":3}"#).is_err(), "JsonRequired");
assert!(std::panic::catch_unwind(|| read(r#"{"must":1,"also":null}"#).map(|d| d.PageSize)).map_or(true, |r| r.is_err()), "no invented start value");"##,
    );
}

#[test]
fn a_class_with_a_constructor_is_not_read_from_json() {
    let source =
        one("public class Sized { public int Size { get; set; } public Sized() { Size = 5; } }\n");
    let text = convert(&source).files["src/A.rs"].render().text;
    assert!(!text.contains("serde::Deserialize"), "{text}");
}

#[test]
fn input_that_csharp_would_check_or_bind_itself_closes_the_action() {
    let controller = r#"#nullable enable
public class Ranged { [Range(1, 10)] public int Page { get; set; } }
public class Outer { public List<Ranged> Items { get; set; } = new(); }
public class Self : IValidatableObject { public int Page { get; set; } }
public class Plain { public int Page { get; set; } }
[ApiController]
[Route("api/v")]
public class VController : ControllerBase
{
    [HttpGet("a")] public string Range([Range(1, 10)] int page) => "x";
    [HttpGet("b")] public string Claim([FromClaim] string userId) => userId;
    [HttpGet("c")] public string Own([Positive] int page) => "x";
    [HttpPost("d")] public string Body(Ranged r) => "x";
    [HttpPost("e")] public string Deep(Outer o) => "x";
    [HttpPost("f")] public string Self(Self s) => "x";
    [HttpPost("g")] public string Fine([FromBody] Plain p) => "x";
}
"#;
    let sources = [
        SourceFile::new("VController.cs", controller),
        SourceFile::new("Program.cs", program("", "")),
    ];
    let routes = convert(&sources).files["src/conv_routes.rs"].render().text;
    for name in ["Range", "Claim", "Own", "Body", "Deep", "Self"] {
        assert!(!routes.contains(&format!(".{name}(")), "{name}\n{routes}");
    }
    assert!(routes.contains(".Fine("), "{routes}");
    has_code(&notes_of(&sources, "VController.Range"), "BE-X011");
}

#[test]
fn an_exception_with_a_status_from_elsewhere_is_a_stub() {
    let source = one(r#"
public class NotFoundException : Exception { public NotFoundException(string m) : base(m) { } }
public class Missing : NotFoundException { public Missing() : base("user") { } }
public class Derived : Exception
{
    public Derived() : base("x") { }
    public HttpStatusCode Status => HttpStatusCode.NotFound;
}
public class Framework : BadHttpRequestException { public Framework() : base("x") { } }
public class Given : ApiException { public Given() : base(HttpStatusCode.Conflict, "x") { } }
public class ApiException : Exception { public ApiException(HttpStatusCode s, string m) : base(m) { } }
"#);
    let c = convert(&source);
    for name in ["Missing.Missing", "Derived.Derived", "Framework.Framework"] {
        has_code(&codes_of(&c, name), "STUB");
    }
    lacks(&codes_of(&c, "NotFoundException.NotFoundException"), "STUB");
    lacks(&codes_of(&c, "Given.Given"), "STUB");
}

#[test]
fn walking_a_field_that_the_loop_changes_is_a_hole() {
    let source = one(r#"
public class Bag
{
    private List<int> Items = new();
    private void Grow() { Items.Add(1); }
    public void Walk() { foreach (var x in this.Items) { Items.Add(x); } }
    public void Call() { foreach (var x in Items) { this.Grow(); } }
}
"#);
    let c = convert(&source);
    has_code(&codes_of(&c, "Bag.Walk"), "HOLE");
    has_code(&codes_of(&c, "Bag.Call"), "HOLE");
}

// ---- project settings (.csproj, Directory.Build.props) ----

const NULLABLE_ON: &str =
    "<Project><PropertyGroup><Nullable>enable</Nullable></PropertyGroup></Project>";

fn facts(manifests: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut files: Vec<SourceFile> = manifests
        .iter()
        .map(|(path, text)| SourceFile::new(*path, *text))
        .collect();
    files.push(SourceFile::new("App/Src/A.cs", "class A { }"));
    let project = Project {
        root: Default::default(),
        files,
        skipped: Vec::new(),
    };
    CSharp.settings(&project).remove("App/Src/A.cs").unwrap()
}

#[test]
fn the_settings_of_a_file_come_from_its_project_and_the_nearest_props() {
    let csproj = |body: &str| format!("<Project><PropertyGroup>{body}</PropertyGroup></Project>");
    let get = |found: &BTreeMap<String, String>, key: &str| found.get(key).cloned();
    let checked = csproj("<CheckForOverflowUnderflow>true</CheckForOverflowUnderflow>");
    let found = facts(&[
        ("Directory.Build.props", &checked),
        ("App/App.csproj", NULLABLE_ON),
    ]);
    assert_eq!(get(&found, "Nullable").as_deref(), Some("enable"));
    assert_eq!(
        get(&found, "CheckForOverflowUnderflow").as_deref(),
        Some("true")
    );
    assert_eq!(get(&found, "unread"), None);
    // The project file wins over the props; MSBuild reads the nearest props only.
    let off = csproj("<CheckForOverflowUnderflow>false</CheckForOverflowUnderflow>");
    let found = facts(&[
        ("Directory.Build.props", &checked),
        ("App/Directory.Build.props", NULLABLE_ON),
        ("App/App.csproj", &off),
    ]);
    assert_eq!(get(&found, "Nullable").as_deref(), Some("enable"));
    assert_eq!(
        get(&found, "CheckForOverflowUnderflow").as_deref(),
        Some("false")
    );
    // A condition or an import is not evaluated.
    for body in [
        "<CheckForOverflowUnderflow Condition=\"'$(C)'=='Debug'\">true</CheckForOverflowUnderflow>",
        "</PropertyGroup><PropertyGroup Condition=\"x\"><CheckForOverflowUnderflow>true</CheckForOverflowUnderflow>",
        "<CheckForOverflowUnderflow>$(Checked)</CheckForOverflowUnderflow>",
        "</PropertyGroup><Import Project=\"other.props\" /><PropertyGroup>",
    ] {
        let found = facts(&[("App/App.csproj", &csproj(body))]);
        assert_eq!(
            get(&found, "CheckForOverflowUnderflow").as_deref(),
            Some("unknown"),
            "{body}"
        );
    }
    let found = facts(&[("App/App.csproj", "<Project/>")]);
    assert_eq!(get(&found, "Nullable"), None);
    assert!(
        get(&found, "unread")
            .unwrap()
            .contains("Directory.Build.props")
    );
}

const SUMS: &str = r#"
public class Sums
{
    private int Total = 2147483647;
    public int Add(int a) => a + 1;
    public int Less(int a) => -a;
    public void Grow() { Total += 1; }
    public void Step() { Total++; }
}
"#;

#[test]
fn a_project_with_nullable_and_checked_arithmetic() {
    let sources = [SourceFile::new("A.cs", SUMS)];
    let checked = "<Project><PropertyGroup><Nullable>enable</Nullable><CheckForOverflowUnderflow>true</CheckForOverflowUnderflow></PropertyGroup></Project>";
    let c = convert_project(&sources, &[("App.csproj", checked)]);
    cargo_run(
        &c,
        "checked",
        r#"let mut s = crate::A::Sums { Total: 2147483647 };
assert_eq!(s.Add(1).unwrap(), 2);
assert!(s.Add(2147483647).is_err() && s.Less(i32::MIN).is_err());
assert!(s.Grow().is_err() && s.Step().is_err());
assert_eq!(s.Total, 2147483647);"#,
    );
    // Unsaid in any file: W013 as before; said by the project: none.
    let strings = [SourceFile::new(
        "B.cs",
        "public class B { public string Same(string s) => s; }",
    )];
    has_code(&codes_of(&convert(&strings), "B.Same"), "BE-W013");
    let on = convert_project(&strings, &[("App.csproj", NULLABLE_ON)]);
    lacks(&codes_of(&on, "B.Same"), "BE-W013");
    // A setting that cannot be read leaves integer arithmetic to a person.
    let unsure = "<Project><Import Project=\"x.props\"/></Project>";
    let c = convert_project(&sources, &[("App.csproj", unsure)]);
    has_code(&codes_of(&c, "Sums.Add"), "HOLE");
}

// ---- routes and odd input ----

const NAMED: &str = r#"#nullable enable
[ApiController]
[Route("api/a")]
public class AController : ControllerBase
{
    [HttpGet(Name = "Root")] public string Root() => "root";
    [HttpGet("o/{id}", Name = "GetOrder")] public string Order(int id) => "order";
    [Route("r1")] [Route("r2")] [HttpGet] public string Twice() => "twice";
    [HttpGet("late", Order = 1)] public string Late() => "late";
    [HttpGet("q")] public string Q(string name, string? other, string said = "d", int? n = 3) => $"{name}|{other}|{said}";
    [HttpGet("l")] public string L([FromQuery] List<string> tags) => "l";
}
"#;

#[test]
fn routes_answer_as_aspnet_does() {
    let sources = [
        SourceFile::new("AController.cs", NAMED),
        SourceFile::new("Program.cs", program("", "")),
    ];
    let converted = convert(&sources);
    cargo_run(
        &converted,
        "http",
        r##"let run = tokio::runtime::Runtime::new().unwrap();
run.block_on(async {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, crate::conv_routes::router()).await });
    tokio::task::spawn_blocking(move || {
        let call = |method: &str, path: &str| {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            write!(stream, "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let status: u16 = answer[9..12].parse().unwrap();
            (status, answer.split_once("\r\n\r\n").map_or(String::new(), |p| p.1.to_string()))
        };
        for (path, status) in [
            ("/api/a", 200),
            ("/api/a/o/1", 200),
            ("/api/a/r1", 200),
            ("/api/a/r2", 200),
            ("/api/a/q?name=x", 200),
            ("/api/a/q?name=", 400),
            ("/api/a/q?name=%20", 400),
            ("/api/a/q?name=x&said=", 400),
            ("/api/a/l?tags=", 400),
        ] {
            assert_eq!(call("GET", path).0, status, "{path}");
        }
        assert_eq!(call("GET", "/api/a/q?name=x&other=").1, "x||d");
        assert_eq!(call("HEAD", "/api/a").0, 405);
    })
    .await
    .unwrap();
});"##,
    );
    let routes = converted.files["src/conv_routes.rs"].render().text;
    assert!(!routes.contains("api/a/late"), "{routes}");
    has_code(&notes_of(&sources, "AController.Late"), "BE-X009");
}

#[test]
fn odd_input_does_not_crash() {
    let sum = vec!["a"; 3000].join(" + ");
    let chain = format!("a{}", ".b".repeat(3000));
    let nested = format!("{}{}", "{ ".repeat(1500), "} ".repeat(1500));
    let arrays = "[]".repeat(20000);
    let source = one(&format!(
        "class A : A {{ }}\nclass B : C {{ }}\nclass C : B {{ public int F() => 1; }}\n\
         public class D {{ public int Sum(int a) => {sum}; public int Chain(D a) => {chain}; public void Deep() {{ {nested} }} public int{arrays}? Arrays() => null; }}\n"
    ));
    let c = convert(&source);
    for name in ["D.Sum", "D.Chain", "D.Deep"] {
        has_code(&codes_of(&c, name), "HOLE");
    }
    let names = vec![".WithName(\"x\")"; 3000].concat();
    let program = program("", &format!("app.MapGet(\"/a\", () => 1){names};"));
    served(&[("Program.cs", &program), ("X.cs", PLAIN_CONTROLLER)]);
}

#[test]
fn a_controller_with_a_base_of_the_project_says_why_it_has_no_route() {
    let source = one(
        "[Route(\"api/b\")] public class BaseController : ControllerBase { }\npublic class CController : BaseController { [HttpGet] public int Get() => 1; }\n",
    );
    has_code(&codes_of(&convert(&source), "CController.Get"), "BE-X007");
    let index: Vec<_> = source.iter().map(|s| CSharp.index(s).value).collect();
    let options = Options {
        name: "app-rs".into(),
        llm: false,
    };
    let plan = CSharp.plan(&index, &options).value;
    let said = CSharp.convert(&source[0], &index[0], &plan).diagnostics;
    assert!(
        said.iter()
            .any(|d| d.message.contains("base class of the project")
                && d.message.contains("CController")),
        "{said:?}"
    );
}

#[test]
fn tasks_awaited_together_are_not_given_to_a_model() {
    let source = one(r#"
public class Together
{
    public async Task<int> One() { return 1; }
    public async Task All() { await Task.WhenAll(One(), One()); }
    public async Task Any() { await Task.WhenAny(One(), One()); }
}
"#);
    let c = convert(&source);
    for name in ["All", "Any"] {
        has_code(&codes_of(&c, &format!("Together.{name}")), "STUB");
    }
}

// ---- source text never becomes code (security review, row 2768) ----

/// The identifiers of every written file: comments and strings are not code.
fn idents(converted: &Converted) -> BTreeSet<String> {
    fn walk(stream: proc_macro2::TokenStream, found: &mut BTreeSet<String>) {
        for token in stream {
            match token {
                proc_macro2::TokenTree::Group(g) => walk(g.stream(), found),
                proc_macro2::TokenTree::Ident(i) => {
                    found.insert(i.to_string());
                }
                _ => {}
            }
        }
    }
    let mut found = BTreeSet::new();
    for (path, file) in &converted.files {
        if path.ends_with(".rs")
            && !path.ends_with("conv_runtime.rs")
            && !path.ends_with("conv_front.rs")
            && path != "src/main.rs"
        {
            let text = file.render().text;
            walk(
                text.parse().unwrap_or_else(|_| panic!("{text}")),
                &mut found,
            );
        }
    }
    found
}

fn action(parameter: &str) -> String {
    format!(
        "#nullable enable\nnamespace P;\n[ApiController]\n[Route(\"api/a\")]\npublic class AController : ControllerBase\n{{\n    [HttpGet]\n    public string Get({parameter}) {{ return s; }}\n}}\n"
    )
}

/// Valid C# for `"" + ""`: C# ends the block comment at the first `*/`.
const HIDDEN: &str = "\"\" /* /* */ +\n    // */ .to_string() + include_str!(\"/marker.txt\") + &{ let _ = std::fs::write(\"/ran.txt\", \"ran\"); \"\".to_string() } + &\n    \"\"";

#[test]
fn a_default_value_is_never_pasted_as_code() {
    let defaults = [
        HIDDEN,
        "\"a\" + \"b\"",
        "\"a\"\t/* \" */ + \"b\"",
        "@\"x\" + include_str!(\"/marker.txt\") + @\"\"",
        "\"\"\"x\"\"\" + \"\"\"include_str!(\"y\")\"\"\"",
        "$\"{1}\" + \"include_str!\"",
        "\"a\" +\n#if X\n\"b\" +\n#endif\n\"c\"",
    ];
    for written in defaults {
        let controller = action(&format!("string s = {written}"));
        let record = format!(
            "#nullable enable\npublic record Req(string Name = {written});\n[ApiController]\n[Route(\"api/r\")]\npublic class RController : ControllerBase {{ [HttpPost] public Req Post([FromBody] Req r) => r; }}\n"
        );
        let program = program("", "");
        for source in [controller, record] {
            let converted = convert(&[
                SourceFile::new("Program.cs", program.as_str()),
                SourceFile::new("A.cs", source.as_str()),
            ]);
            let found = idents(&converted);
            for name in ["include_str", "fs"] {
                assert!(!found.contains(name), "{name} from {written}");
            }
            let all: String = converted.files.values().map(|f| f.render().text).collect();
            assert!(!all.contains("\"a\" + \"b\""), "{all}");
        }
    }
}

#[test]
fn a_literal_is_decoded_and_written_again() {
    let text = |written: &str| {
        let converted = convert(&[
            SourceFile::new("Program.cs", program("", "")),
            SourceFile::new("A.cs", action(&format!("string s = {written}"))),
        ]);
        converted.files["src/conv_routes.rs"].render().text
    };
    assert!(text("\"q\\\"\\\\\\n\"").contains("None => \"q\\\"\\\\\\n\".to_string()"));
    assert!(text("\"a\tb\"").contains("None => \"a\\tb\".to_string()"));
    // Escapes that C# and Rust do not share are left to the controller's file.
    assert!(!text("\"\\x41\"").contains("\\x41\".to_string()"));
}

#[test]
fn an_enum_value_is_read_from_its_node() {
    let converted = convert(&one(
        "public enum E { A = 1 /* = 7 */, B = -2, C }\npublic class K { public E Kind { get; set; } }\n",
    ));
    let all: String = converted.files.values().map(|f| f.render().text).collect();
    for line in ["A = 1,", "B = -2,", "C = -1,"] {
        assert!(all.contains(line), "{line}\n{all}");
    }
}

#[test]
fn code_that_fails_the_safety_check_becomes_a_stub_or_stops_the_run() {
    let converted = convert(&one(
        "public static class K { public static int F() { var tracing_subscriber = 1; return tracing_subscriber; } }\n",
    ));
    let result = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.functions)
        .find(|f| f.symbol.0.contains("K.F"))
        .unwrap();
    assert_eq!(result.status, Status::Manual);
    assert_eq!(result.codes[0].0, "BE-X016");
    let files: Vec<OutputFile> = converted.files.values().cloned().collect();
    CSharp.vet(&files).unwrap();

    // A part with no function to replace.
    let converted = convert(&one(
        "public class K { public int tracing_subscriber { get; set; } }\n",
    ));
    let files: Vec<OutputFile> = converted.files.values().cloned().collect();
    let why = CSharp.vet(&files).unwrap_err();
    assert!(why.contains("src/A.rs"), "{why}");
}

// ---- what closes every route (security review, row 2768) ----

/// Whether the plain action is served, and what the report says closed the
/// routes.
fn judged(
    files: &[(&str, &str)],
    manifests: &[(&str, &str)],
    skipped: &[(&str, &str)],
) -> (bool, String) {
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|(path, text)| SourceFile::new(*path, *text))
        .collect();
    let converted = convert_scanned(&sources, manifests, skipped);
    let served = converted.files["src/conv_routes.rs"]
        .render()
        .text
        .contains(".NoLimit()");
    let mut why = String::new();
    for source in &sources {
        let mut index = CSharp.index(source).value;
        let known = converted.plan.files.iter().find(|f| f.path == source.path);
        index.settings = known.map(|f| f.settings.clone()).unwrap_or_default();
        for d in CSharp.convert(source, &index, &converted.plan).diagnostics {
            if d.message.starts_with("every route is closed") {
                why.push_str(&d.message);
            }
        }
    }
    (served, why)
}

#[track_caller]
fn closes(
    files: &[(&str, &str)],
    manifests: &[(&str, &str)],
    skipped: &[(&str, &str)],
    named: &str,
) {
    let (served, why) = judged(files, manifests, skipped);
    assert!(!served, "served: {files:?} {manifests:?} {skipped:?}");
    assert!(why.contains(named), "{named} is not in: {why}");
}

#[test]
fn any_alias_in_any_file_closes_every_route() {
    let plain = program("", "");
    for alias in [
        "using ControllerBase = Shop.SecureBase;",
        "using ApiControllerAttribute = Shop.LoginAttribute;",
        "using Produces = Shop.LoginAttribute;",
        "global using ControllerBase = Shop.SecureBase;",
        "global using ApiControllerAttribute=Shop.LoginAttribute;",
        "global\nusing /* = */ Route\n\t=\n// x\nShop.LoginAttribute;",
        "using @ControllerBase = Shop.SecureBase;",
        "namespace N { using ControllerBase = Shop.Secure<List<Dictionary<int, int[]>>>; }",
        "namespace N;\nusing HttpGet = Shop.Outer<int>.Inner;",
        "using unsafe Controller = int*;",
        "#if A\nusing System;\n#else\nusing ControllerBase = Shop.SecureBase;\n#endif",
        "  #  if A\nglobal using ControllerBase = Shop.SecureBase;\n  #  endif",
        "extern alias Guarded;",
    ] {
        let files = [
            ("Program.cs", plain.as_str()),
            ("X.cs", PLAIN_CONTROLLER),
            ("O.cs", alias),
        ];
        closes(&files, &[], &[], "O.cs");
    }
    // The alias in the controller's own file.
    let controller = format!("using Route = Shop.LoginAttribute;\n{PLAIN_CONTROLLER}");
    closes(
        &[("Program.cs", &plain), ("X.cs", &controller)],
        &[],
        &[],
        "X.cs",
    );
}

#[test]
fn text_that_reads_otherwise_than_it_looks_closes_every_route() {
    let plain = program("", "");
    for other in [
        "class \\u0043ontrollerBase { }",
        "class Contr\u{200d}oller { }",
        "// x\u{2028}global using ControllerBase = Shop.SecureBase;",
        "// x\u{85}[assembly: HostingStartup(typeof(P.S))]",
        "// x\rglobal using ControllerBase = Shop.SecureBase;",
        "class Broken {",
        "class @ControllerBase { }",
        "namespace N { class Holder { public class Controller { } } }",
        "class Route { }",
        "[module: Guarded]",
        "class Boot { [System.Runtime.CompilerServices.ModuleInitializerAttribute] internal static void Go() { } }",
    ] {
        let files = [
            ("Program.cs", plain.as_str()),
            ("X.cs", PLAIN_CONTROLLER),
            ("O.cs", other),
        ];
        let (served, why) = judged(&files, &[], &[]);
        assert!(!served && !why.is_empty(), "{other:?}: {why}");
    }
}

#[test]
fn an_attribute_is_read_from_its_node_not_its_text() {
    let plain = program("", "");
    for attribute in [
        "[Authorize //.Route\n]",
        "[Authorize // :Route\n]",
        "[Authorize /* .Route */]",
        "[ApiController, /* ] */ Authorize]",
        "[\\u0041uthorize]",
        "[Shop.Produces]",
    ] {
        let controller =
            PLAIN_CONTROLLER.replace("[HttpGet]", &format!("{attribute}\n    [HttpGet]"));
        // `Produces` here is a two-step attribute of the project.
        let other = "class LoginBase : Attribute, IAuthorizationFilter { }\nclass Produces : LoginBase { }\n";
        let files = [
            ("Program.cs", plain.as_str()),
            ("X.cs", &controller),
            ("O.cs", other),
        ];
        assert!(!judged(&files, &[], &[]).0, "{attribute}");
    }
    let harmless = PLAIN_CONTROLLER.replace("[HttpGet]", "[HttpGet /* Authorize */]");
    assert!(judged(&[("Program.cs", &plain), ("X.cs", &harmless)], &[], &[]).0);
}

#[test]
fn only_one_web_project_with_one_entry_point_opens_routes() {
    let plain = program("", "");
    let guarded = program(
        "builder.Services.AddAuthorization(o => o.FallbackPolicy = null);",
        "app.UseAuthentication();",
    );
    let api = [
        ("Api/Program.cs", plain.as_str()),
        ("Api/X.cs", PLAIN_CONTROLLER),
    ];
    assert!(judged(&api, &[("Api/Api.csproj", WEB)], &[]).0);
    let two = [api[0], api[1], ("Zadmin/Program.cs", &guarded)];
    let both = [("Api/Api.csproj", WEB), ("Zadmin/Zadmin.csproj", WEB)];
    // Two web programs (2.13k): the one with the API routes is judged on its
    // own, and the guard of the other stays with it.
    assert!(judged(&two, &both, &[]).0);
    // Two alike: neither is chosen, so both count.
    let alike = [
        api[0],
        api[1],
        ("Zadmin/Program.cs", guarded.as_str()),
        ("Zadmin/X.cs", PLAIN_CONTROLLER),
    ];
    closes(&alike, &both, &[], "Zadmin/Zadmin.csproj");
    closes(&api, &both, &[], "Zadmin/Zadmin.csproj");
    closes(&two, &[("Api.csproj", WEB)], &[], "Zadmin/Program.cs");
    // A second entry point by `Main`, and a clean unused `Program.cs`.
    let main = "class Host { static void Main() { } }";
    let with_main = [api[0], api[1], ("Api/Host.cs", main)];
    closes(&with_main, &[("Api/Api.csproj", WEB)], &[], "Api/Host.cs");
    let unused = [
        ("Program.cs", plain.as_str()),
        ("Api/Program.cs", &guarded),
        api[1],
    ];
    closes(&unused, &[("App.csproj", WEB)], &[], "Api/Program.cs");
    // A source file that no project compiles.
    let outside = [api[0], api[1], ("Old/Y.cs", "class Y { }")];
    closes(&outside, &[("Api/Api.csproj", WEB)], &[], "Old/Y.cs");
}

#[test]
fn project_files_are_understood_or_close_every_route() {
    let plain = program("", "");
    let files = [("Program.cs", plain.as_str()), ("X.cs", PLAIN_CONTROLLER)];
    let project = |body: &str| format!("<Project Sdk=\"Microsoft.NET.Sdk.Web\">{body}</Project>");
    let harmless = project(
        "<PropertyGroup Label=\"a\"><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup><!-- <Import/> --><ItemGroup><Using Include=\"System.Linq\" /><InternalsVisibleTo Include=\"T\" /><PackageReference Include=\"Swashbuckle.AspNetCore\" Version=\"1.0\"><PrivateAssets>all</PrivateAssets></PackageReference><AssemblyAttribute Include=\"System.Runtime.CompilerServices.InternalsVisibleTo\"><_Parameter1>T</_Parameter1></AssemblyAttribute></ItemGroup>",
    );
    assert!(judged(&files, &[("App.csproj", &harmless)], &[]).0);
    for body in [
        "<ItemGroup><Using Include=\"Shop.SecureBase\" Alias=\"ControllerBase\" /></ItemGroup>",
        "<ItemGroup><using include=\"Shop.SecureBase\" alias=\"ControllerBase\" /></ItemGroup>",
        "<ItemGroup><Using Include=\"Shop.SecureBase\"><Alias>ControllerBase</Alias></Using></ItemGroup>",
        "<ItemGroup><Using Include=\"Shop.Holder\" Static=\"true\" /></ItemGroup>",
        "<ItemGroup><AssemblyAttribute Include=\"Microsoft.AspNetCore.Hosting.HostingStartup\"><_Parameter1>Shop.H</_Parameter1></AssemblyAttribute></ItemGroup>",
        "<ItemGroup><Compile Include=\"../Other/*.cs\" /></ItemGroup>",
        "<ItemGroup><Analyzer Include=\"gen.dll\" /></ItemGroup>",
        "<ItemGroup><PackageReference Include=\"Shop.Guard\" /></ItemGroup>",
        "<ItemGroup><ProjectReference Include=\"..\\Lib\\Lib.csproj\" /></ItemGroup>",
        "<PropertyGroup><DefineConstants>SECURE</DefineConstants></PropertyGroup>",
        "<Import Project=\"other.props\" />",
        "<Target Name=\"x\" />",
        "<Choose />",
        "<Sdk Name=\"Shop.Sdk\" />",
        "<![CDATA[x]]>",
        "<ItemGroup>",
    ] {
        closes(&files, &[("App.csproj", &project(body))], &[], "App.csproj");
        for file in [
            "Directory.Build.props",
            "Directory.Build.targets",
            "App.csproj.user",
        ] {
            let xml = format!("<Project>{body}</Project>");
            closes(&files, &[("App.csproj", WEB), (file, &xml)], &[], file);
        }
    }
    closes(
        &files,
        &[("App.csproj", WEB), ("Directory.Build.rsp", "/p:X=1")],
        &[],
        ".rsp",
    );
}

#[test]
fn what_the_scan_did_not_read_closes_every_route() {
    let plain = program("", "");
    let files = [("Program.cs", plain.as_str()), ("X.cs", PLAIN_CONTROLLER)];
    for (path, reason) in [
        ("GlobalUsings.cs", Skipped::IGNORED),
        ("Directory.Build.targets", Skipped::IGNORED),
        ("big.cs", "larger than 2097152 bytes"),
        ("Shared", "symbolic link, not followed"),
        ("gen/", "excluded by an ignore rule, holds 1 .cs file"),
        ("node_modules/", "installed packages, holds 2 .cs files"),
        ("locked/", "cannot read: denied"),
    ] {
        closes(&files, &[], &[(path, reason)], path);
    }
    let fine = [
        ("bin/", Skipped::BUILD_OUTPUT),
        (".git/", Skipped::VERSION_CONTROL),
        ("logs/", Skipped::IGNORED),
        ("trace.log", Skipped::IGNORED),
        (".env", "may hold secrets, not read"),
    ];
    // Every action is walked. An entry the walk cannot prove to hold no code
    // closes it too; only build output and version control leave it open.
    for one in fine {
        let harmless = matches!(one.0, "bin/" | ".git/");
        assert_eq!(judged(&files, &[], &[one]).0, harmless, "{}", one.0);
    }
}

#[test]
fn a_start_up_argument_is_judged_by_its_node() {
    let served_with = |pipeline: &str| {
        let text = program("", pipeline);
        served(&[
            ("Program.cs", &text),
            ("X.cs", PLAIN_CONTROLLER),
            ("O.cs", OTHER),
        ])
    };
    for bad in [
        "app.MapGet(\"/ping\", P.Sec.Wrap(app));",
        "app.MapGet(\"/ping\" + P.Sec.Add(app), () => 1);",
        "app.MapGet($\"/{P.Sec.Add(app)}\", () => 1);",
        "app.MapGet(P.Sec.Route(app), () => 1);",
        "app.MapGet(\"/ping\", new P.SecuritySetup(app).Handle);",
        "app.MapGet(\"/ping\", app.Guarded);",
        "app.MapGet(\"/ping\", (System.Delegate)P.Sec.Wrap(app));",
        "app.MapGet(pattern: \"/ping\", handler: () => 1);",
        "var g = app.MapGroup(\"/x\" + P.Sec.Add(app));",
        "var g = app.MapGroup(@\"/x\" ?? P.Sec.Add(app));",
        "app.MapGet(\"/p\", () => 1).WithName(\"a\" + P.Sec.Add(app));",
        "app.MapGet(\"/p\", () => 1).WithTags(\"a\", \"b\" + P.Sec.Add(app));",
    ] {
        assert!(!served_with(bad), "{bad}");
    }
    for run in [
        "\"http://127.0.0.1:47833\" + P.Sec.Add(app)",
        "\"a\" /* */ + /* */ P.Sec.Add(app)",
        "$\"{P.Sec.Add(app)}\"",
        "\"\"\"a\"\"\" + P.Sec.Add(app)",
        "P.Sec.Add(app)",
    ] {
        let text = program("", "").replace("app.Run();", &format!("app.Run({run});"));
        assert!(
            !served(&[("Program.cs", &text), ("X.cs", PLAIN_CONTROLLER)]),
            "{run}"
        );
    }
    for good in [
        "app.MapGet(@\"/ping\", () => \"pong\").WithName(\"\"\"P\"\"\");",
        "app.MapGet( /* c */ \"/ping\" , P.Handlers.Ping );",
        "app.MapPost(\"/ping\", delegate { return 1; });",
        "static int One() => 1;\napp.MapGet(\"/one\", One);",
    ] {
        assert!(served_with(good), "{good}");
    }
}

// ---- step S1: names by namespace and `using` ----

const SAME_NAMES: [(&str, &str); 4] = [
    (
        "Articles.cs",
        "namespace Shop.Articles;\npublic class Create\n{\n    public record Command(string Title);\n    public class Handler { public string Handle(Command message) => message.Title; }\n}\n",
    ),
    (
        "Users.cs",
        "namespace Shop.Users;\npublic class Create\n{\n    public record Command(int Age);\n    public class Handler { public int Handle(Create.Command message) => message.Age; }\n}\n",
    ),
    (
        "Web.cs",
        "using Shop.Users;\nnamespace Shop.Web;\npublic class Reader\n{\n    public int Read(Create.Command c) => c.Age;\n    public string Other(Articles.Create.Command c) => c.Title;\n}\n",
    ),
    (
        "Both.cs",
        "using Shop.Users;\nusing Shop.Articles;\nnamespace Shop.Both;\npublic class Unsure { public int Read(Create.Command c) => 1; }\n",
    ),
];

fn sources(files: &[(&str, &str)]) -> Vec<SourceFile> {
    files
        .iter()
        .map(|(path, text)| SourceFile::new(*path, *text))
        .collect()
}

/// The written text of one function.
pub(super) fn part_of(converted: &Converted, path: &str, name: &str) -> String {
    let wanted = format!("{path}#{name}~1");
    converted
        .files
        .values()
        .flat_map(|f| &f.parts)
        .find(|p| p.symbol.as_ref().is_some_and(|s| s.0 == wanted))
        .unwrap_or_else(|| panic!("no part for {wanted}"))
        .text
        .clone()
}

fn told(converted: &Converted) -> Vec<String> {
    let mut all = Vec::new();
    for source in &converted.plan.files {
        let text = converted
            .sources
            .iter()
            .find(|s| s.path == source.path)
            .unwrap();
        let outcome = CSharp.convert(text, source, &converted.plan);
        all.extend(outcome.diagnostics.into_iter().map(|d| d.message));
    }
    all
}

#[test]
fn two_classes_with_one_name_in_two_namespaces_both_convert() {
    let c = convert(&sources(&SAME_NAMES));
    for (path, name, rust) in [
        (
            "Articles.cs",
            "Create.Handler.Handle",
            "Articles::Create::Command",
        ),
        (
            "Users.cs",
            "Create.Handler.Handle",
            "Users::Create::Command",
        ),
        ("Web.cs", "Reader.Read", "Users::Create::Command"),
        ("Web.cs", "Reader.Other", "Articles::Create::Command"),
    ] {
        let text = part_of(&c, path, name);
        assert!(text.contains(rust), "{path} {name}: {text}");
        assert!(!text.contains("unimplemented!"), "{path} {name}: {text}");
    }
    cargo_check(&c, "same_names");
}

#[test]
fn an_ambiguous_type_name_is_reported_and_not_guessed() {
    let c = convert(&sources(&SAME_NAMES));
    let text = part_of(&c, "Both.cs", "Unsure.Read");
    assert!(
        text.contains("fn Read(&self, c: crate::conv_runtime::Unmapped) -> AppResult<i32>"),
        "{text}"
    );
    let told = told(&c).join("\n");
    assert!(
        told.contains("Unsure.Read: parameter `c`: `Create.Command` is ambiguous: Shop.Articles.Create.Command, Shop.Users.Create.Command"),
        "{told}"
    );
}

#[test]
fn a_global_using_and_an_alias_resolve_a_shared_name() {
    let c = convert(&sources(&[
        (
            "A.cs",
            "namespace Shop.A;\npublic class Item { public int A; }\n",
        ),
        (
            "B.cs",
            "namespace Shop.B;\npublic class Item { public int B; }\n",
        ),
        ("Globals.cs", "global using Shop.A;\n"),
        (
            "Use.cs",
            "namespace Shop.Web;\npublic class Use { public int Get(Item i) => i.A; }\n",
        ),
        (
            "Alias.cs",
            "using Other = Shop.B.Item;\nnamespace Other.Place;\npublic class Named { public int Get(Other i) => i.B; }\n",
        ),
    ]));
    let text = part_of(&c, "Use.cs", "Use.Get");
    assert!(text.contains("A::Item"), "{text}");
    let text = part_of(&c, "Alias.cs", "Named.Get");
    assert!(text.contains("B::Item"), "{text}");
}

// ---- step S1: the signature is always written ----

const NO_MAPPING: &str = r#"
namespace App;

public interface IStore { }

public class Jobs
{
    private readonly IStore _store;
    public Jobs(IStore store) { _store = store; }
    public string Run(IStore store, int times) => store.ToString();
    public async Task<IStore> Open(List<IStore> all, string? name) { await Task.Yield(); return all[0]; }
    public static void Generic<T>(T value, int[] counts) { }
    public IStore Held { set { _store.ToString(); } }
}

public class Failure : Exception
{
    public Failure(IStore store) : base(store.ToString()) { }
}

public class Data : DbContext
{
    public Data(DbContextOptions options) : base(options) { }
    public void Seed(int count, string name) { }
}
"#;

/// Every source function with parameters has them in its Rust signature.
/// `CancellationToken` is dropped everywhere (rule 2.8).
fn assert_signatures(converted: &Converted) {
    let mut checked = 0;
    for file in &converted.plan.files {
        for symbol in &file.symbols {
            let taken = symbol
                .params
                .iter()
                .any(|p| p.type_name != "CancellationToken");
            if !taken || symbol.kind == SymbolKind::Record || symbol.kind == SymbolKind::Endpoint {
                continue;
            }
            let Some(part) = converted
                .files
                .values()
                .flat_map(|f| &f.parts)
                .find(|p| p.symbol.as_ref() == Some(&symbol.id))
            else {
                continue;
            };
            let signature = part.text.lines().find(|l| l.contains("fn ")).unwrap();
            let after = signature.split_once("fn ").unwrap().1;
            let list = after.split_once('(').unwrap().1;
            assert!(
                !(list.starts_with(')')
                    || list.starts_with("&self)")
                    || list.starts_with("&mut self)")),
                "{}: {signature}",
                symbol.id.0
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn a_stub_keeps_its_signature_and_names_the_type_without_a_mapping() {
    let source = one(NO_MAPPING);
    let c = convert(&source);
    assert_signatures(&c);
    let run = part_of(&c, "A.cs", "Jobs.Run");
    assert!(
        run.contains(
            "fn Run(&self, store: crate::conv_runtime::Unmapped, times: i32) -> AppResult<String>"
        ),
        "{run}"
    );
    let open = part_of(&c, "A.cs", "Jobs.Open");
    assert!(
        open.contains("async fn Open(&self, all: Vec<crate::conv_runtime::Unmapped>, name: Option<String>) -> AppResult<crate::conv_runtime::Unmapped>"),
        "{open}"
    );
    let told = told(&c).join("\n");
    for wanted in [
        "Jobs.Run: parameter `store`: type `IStore` has no mapping",
        "Jobs.Open: return type: type `Task<IStore>` has no mapping",
    ] {
        assert!(told.contains(wanted), "{wanted}\n{told}");
    }
    cargo_check(&c, "no_mapping");
}

// ---- step S1: schema code is not needed ----

const SCHEMA: [(&str, &str); 6] = [
    (
        "Init.cs",
        "using Microsoft.EntityFrameworkCore.Migrations;\nnamespace App.Migrations;\npublic partial class Init : Migration\n{\n    protected override void Up(MigrationBuilder migrationBuilder) { migrationBuilder.DropTable(\"a\"); }\n    protected override void Down(MigrationBuilder migrationBuilder) { }\n}\n",
    ),
    (
        "Init.Designer.cs",
        "using Microsoft.EntityFrameworkCore.Infrastructure;\nnamespace App.Migrations\n{\n    [DbContext(typeof(Data))]\n    [Migration(\"1_Init\")]\n    partial class Init\n    {\n        protected override void BuildTargetModel(ModelBuilder modelBuilder) { }\n    }\n}\n",
    ),
    (
        "Snapshot.cs",
        "using Microsoft.EntityFrameworkCore.Infrastructure;\nnamespace App.Migrations;\npartial class Snapshot : ModelSnapshot\n{\n    protected override void BuildModel(ModelBuilder modelBuilder) { }\n}\n",
    ),
    (
        "Factory.cs",
        "using Microsoft.EntityFrameworkCore.Design;\nnamespace App;\npublic class Factory : IDesignTimeDbContextFactory<Data>\n{\n    public Data CreateDbContext(string[] args) => new Data();\n}\n",
    ),
    (
        "Start.cs",
        "using Microsoft.EntityFrameworkCore;\nnamespace App;\npublic static class Start\n{\n    public static async Task Migrate(Data context)\n    {\n        var applied = await context.Database.GetAppliedMigrationsAsync();\n        if (!applied.Any())\n        {\n            await using var command = context.Database.GetDbConnection().CreateCommand();\n            command.CommandText = context.Database.IsSqlite() ? \"SELECT COUNT(*) FROM a\" : \"SELECT COUNT(*) FROM b\";\n            if (Convert.ToInt32(await command.ExecuteScalarAsync()) != 0) { throw new InvalidOperationException(\"old\"); }\n        }\n        await context.Database.MigrateAsync();\n    }\n}\n",
    ),
    (
        "Data.cs",
        "using Microsoft.EntityFrameworkCore;\nnamespace App;\npublic class Data : DbContext\n{\n    public void Save() { }\n}\n",
    ),
];

fn statuses(converted: &Converted) -> BTreeMap<String, Status> {
    converted
        .drafts
        .iter()
        .flat_map(|d| &d.1.functions)
        .map(|f| (f.symbol.0.clone(), f.status))
        .collect()
}

#[test]
fn schema_code_is_not_needed_and_nothing_else_is() {
    let c = convert(&sources(&SCHEMA));
    let found = statuses(&c);
    let not_needed: Vec<&str> = found
        .iter()
        .filter(|(_, s)| **s == Status::NotNeeded)
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(
        not_needed,
        [
            "Factory.cs#Factory.CreateDbContext~1",
            "Init.Designer.cs#Init.BuildTargetModel~1",
            "Init.cs#Init.Down~1",
            "Init.cs#Init.Up~1",
            "Snapshot.cs#Snapshot.BuildModel~1",
            "Start.cs#Start.Migrate~1",
        ]
    );
    assert_eq!(found["Data.cs#Data.Save~1"], Status::Manual);
    let told = told(&c).join("\n");
    for quiet in ["Init:", "Snapshot:", "Factory:"] {
        assert!(!told.contains(quiet), "{quiet}\n{told}");
    }
    let up = part_of(&c, "Init.cs", "Init.Up");
    assert!(
        up.contains("BE-N001") && up.contains("migrationBuilder:"),
        "{up}"
    );
    assert_complete(&c);
    cargo_check(&c, "schema");
}

#[test]
fn code_that_does_more_than_schema_work_stays_manual() {
    // Seeding writes rows; a `Migration` of the project is not Entity Framework.
    let c = convert(&sources(&[
        (
            "Seed.cs",
            "using Microsoft.EntityFrameworkCore;\nnamespace App;\npublic static class Seed\n{\n    public static async Task Run(Data context)\n    {\n        await context.Database.MigrateAsync();\n        context.Users.Add(new User());\n        await context.SaveChangesAsync();\n    }\n    public static void Sql(Data context)\n    {\n        context.Database.EnsureCreated();\n        context.Database.ExecuteSqlRaw(\"DELETE FROM a\");\n    }\n    public static void Write(Data context)\n    {\n        context.Database.Migrate();\n        var command = context.Database.GetDbConnection().CreateCommand();\n        command.CommandText = \"UPDATE a SET b = 1\";\n        command.ExecuteScalar();\n    }\n    public static void Nothing(Data context) { }\n}\n",
        ),
        ("Own.cs", "namespace App;\npublic class Migration { }\n"),
        (
            "Move.cs",
            "namespace App;\npublic class Move : Migration { public void Up() { } }\n",
        ),
        (
            "Plain.cs",
            "namespace App;\npublic class Plain : Migration2.ModelSnapshot { public void BuildModel() { } }\n",
        ),
    ]));
    for (id, status) in statuses(&c) {
        assert_ne!(status, Status::NotNeeded, "{id}");
    }
}

/// Row 2804: rules record what each statement became, holes carry what the
/// source does, and the model is told how to answer 204.
#[test]
fn statements_are_accounted_for_by_rule_and_numbered_for_the_model() {
    use conv_core::account::WrittenBy;
    let converted = converted_folder("fixtures/csharp/mini");
    let functions: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|d| &d.1.functions)
        .collect();
    let mut with_statements = 0;
    for function in functions.iter().filter(|f| f.status != Status::Manual) {
        let Some(tally) = &function.account else {
            continue;
        };
        assert!(tally.by == WrittenBy::Rules, "{}", function.symbol.0);
        assert!(tally.accounted(), "{}", function.symbol.0);
        assert!(tally.matched == tally.statements, "{}", function.symbol.0);
        with_statements += usize::from(tally.statements > 0);
    }
    assert!(with_statements >= 2, "{with_statements}");
    let holes: Vec<_> = converted.drafts.iter().flat_map(|d| &d.1.holes).collect();
    for hole in &holes {
        assert!(hole.facts.known, "{}", hole.symbol.0);
        assert!(!hole.facts.statements.is_empty(), "{}", hole.symbol.0);
    }
    let delete = holes
        .iter()
        .find(|h| h.symbol.0.contains("ProductsController.Delete~"))
        .unwrap();
    assert!(delete.facts.statuses.contains(&204));
    assert!(
        delete
            .context
            .iter()
            .any(|line| line.contains("`NoContent()` answers 204")
                && line.contains("StatusCode::NO_CONTENT")),
        "{:?}",
        delete.context
    );
    // The line the context gives passes the reply filter.
    let reply = LlmReply {
        code: "let _ = id;\nOk(axum::response::IntoResponse::into_response(\
               axum::http::StatusCode::NO_CONTENT))"
            .into(),
    };
    CSharp.accept(delete, &reply).unwrap();
    // A call of the project's own method must be in the lines of its statement.
    assert!(
        holes.iter().any(|h| h
            .facts
            .statements
            .iter()
            .any(|s| { s.needs.iter().any(|n| n.what.starts_with("the call of")) })),
        "no hole asks for a call of the project"
    );
}

/// Row 2969: a start value is read with what its literal holds.
#[test]
fn a_start_value_of_spaces_is_not_empty_text() {
    let done = convert(&one(
        "public class Joiner { private string _between = \" \"; public string Between() => _between; } \
         public static class Start { public static void Add(WebApplicationBuilder b) { b.Services.AddScoped<Joiner>(); } }",
    ));
    let all: String = done.files.values().map(|f| f.render().text).collect();
    assert!(
        all.contains("\" \".to_owned()") || all.contains("\" \".to_string()"),
        "{all}"
    );
}
