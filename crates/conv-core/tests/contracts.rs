//! The contract of PLAN.md 3.3, exercised by a fake converter.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use conv_core::convert::*;
use conv_core::model::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

const SRC: &str = "Features/Create.cs";
const OUT: &str = "src/Features/Create.rs";

fn source() -> SourceFile {
    SourceFile::new(
        SRC,
        "class Create { class Command { int Get() {} int Get(int a) {} } }",
    )
}

fn method(ordinal: u32) -> Symbol {
    Symbol {
        id: SymbolId::new(SRC, "Create.Command.Get", ordinal),
        name: "Get".into(),
        kind: SymbolKind::Method,
        parent: Some(SymbolId::new(SRC, "Create.Command", 1)),
        namespace: "App.Features".into(),
        type_name: Some("int".into()),
        type_params: vec![],
        params: vec![Param {
            name: "a".into(),
            type_name: "int".into(),
            attributes: vec!["[FromQuery]".into()],
            default: Some("2".into()),
        }],
        modifiers: vec!["public".into()],
        attributes: vec!["[HttpGet(\"{id}\")]".into()],
        bases: vec![],
        span: Span {
            start_byte: 0,
            end_byte: 10,
            start_line: 1,
            end_line: 1,
        },
    }
}

struct Fake;

impl Converter for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        let found = project.files.iter().any(|f| f.path.ends_with(".cs"));
        found.then(|| Detection {
            converter: self.id().into(),
            summary: "C#".into(),
            evidence: vec![SRC.into()],
            sources: vec![SRC.into()],
            skipped: vec![],
        })
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        Outcome::ok(FileIndex {
            settings: Default::default(),
            path: file.path.clone(),
            language: "csharp".into(),
            source_hash: file.hash.clone(),
            imports: vec!["System".into()],
            symbols: vec![method(1), method(2)],
        })
    }
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        let entries = files
            .iter()
            .flat_map(|f| &f.symbols)
            .map(|s| {
                let renamed = s.id.ordinal() > 1;
                NameEntry {
                    source_path: SRC.into(),
                    symbol: Some(s.id.clone()),
                    source_name: s.name.clone(),
                    kind: s.kind,
                    output_path: OUT.into(),
                    output_module: vec!["command".into()],
                    output_name: if renamed {
                        "Get_2".into()
                    } else {
                        "Get".into()
                    },
                    rule: Code::new("BE-R010"),
                    reason: renamed.then(|| "overload".into()),
                }
            })
            .collect();
        Outcome::ok(Plan {
            options: opts.clone(),
            files: files.to_vec(),
            names: NameMap { entries },
            batches: vec![files.iter().map(|f| f.path.clone()).collect()],
        })
    }
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>> {
        Outcome::ok(vec![OutputFile::text("Cargo.toml", &plan.options.name)])
    }
    fn convert(&self, file: &SourceFile, index: &FileIndex, _: &Plan) -> Outcome<Draft> {
        let id = index.symbols[0].id.clone();
        let stub = "    fn Get() { todo!() }";
        Outcome::ok(Draft {
            routes: vec![],
            files: vec![OutputFile {
                path: OUT.into(),
                parts: vec![
                    Part::fixed("impl Command {"),
                    Part::function(id.clone(), stub, stub),
                    Part::fixed("}\n"),
                ],
            }],
            holes: vec![Hole {
                symbol: id.clone(),
                source_path: file.path.clone(),
                output_path: OUT.into(),
                language: index.language.clone(),
                source: file.text.clone(),
                signature: "fn Get() -> i32".into(),
                context: vec!["struct Command;".into()],
                keep_names: vec!["Get".into()],
                rules: vec!["no unsafe".into()],
                facts: Default::default(),
                literals: Some(vec![]),
            }],
            functions: vec![FunctionResult::stubbed(id, SRC, OUT)],
        })
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        if reply.code.contains("unsafe") {
            return Err(vec![Diagnostic::new(Severity::Error, "unsafe")]);
        }
        Ok(Patch {
            symbol: hole.symbol.clone(),
            output_path: hole.output_path.clone(),
            text: format!("    fn Get() -> i32 {{\n        {}\n    }}", reply.code),
        })
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        vec![CheckCommand {
            name: "check".into(),
            program: "cargo".into(),
            args: vec!["check".into()],
            cwd: out.to_path_buf(),
            network: false,
            guard: Default::default(),
        }]
    }
    fn diagnostics(&self, output: &CommandOutput, _: &Plan) -> Vec<Diagnostic> {
        let line = output.stdout.trim().parse().expect("line number");
        vec![Diagnostic {
            location: Some(Location {
                path: OUT.into(),
                line,
                column: 1,
            }),
            ..Diagnostic::new(Severity::Error, "mismatched types")
        }]
    }
}

struct FakeLlm;

impl Llm for FakeLlm {
    fn complete(
        &self,
        _: &Hole,
        errors: &[Diagnostic],
        _: &AtomicBool,
    ) -> Result<LlmAnswer, LlmError> {
        let code = if errors.is_empty() { "\"x\"" } else { "1" };
        Ok(LlmAnswer {
            reply: LlmReply { code: code.into() },
            model: "fake-model".into(),
            cached: false,
        })
    }
}

#[derive(Default)]
struct MemStore(Mutex<BTreeMap<String, String>>);

impl OutputStore for MemStore {
    fn read(&self, path: &str) -> Result<Option<String>, StoreError> {
        Ok(self.0.lock().unwrap().get(path).cloned())
    }
    fn write(&self, path: &str, content: &str) -> Result<(), StoreError> {
        if path.starts_with("..") {
            return Err(StoreError::Outside(path.into()));
        }
        self.0.lock().unwrap().insert(path.into(), content.into());
        Ok(())
    }
}

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) {
    let json = serde_json::to_string(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
}

#[test]
fn a_fake_converter_runs_through_the_trait() {
    let converter: &dyn Converter = &Fake;
    let llm: &dyn Llm = &FakeLlm;
    let store = MemStore::default();
    let project = Project {
        root: PathBuf::from("/src"),
        files: vec![source()],
        skipped: vec![],
    };

    let found = converter.detect(&project).unwrap();
    assert_eq!(
        (found.converter.as_str(), found.sources),
        ("fake", vec![SRC.to_string()])
    );
    let index = converter.index(&project.files[0]).value;
    let opts = Options {
        name: "app-rs".into(),
        llm: true,
    };
    let plan = converter.plan(std::slice::from_ref(&index), &opts).value;
    assert!(plan.names.unexplained_renames().is_empty());
    assert_eq!(converter.scaffold(&plan).value[0].path, "Cargo.toml");

    let draft = converter.convert(&project.files[0], &index, &plan).value;
    let mut file = draft.files[0].clone();
    let hole = &draft.holes[0];

    // First reply does not type check: map the error line back to the function.
    let first = llm.complete(hole, &[], &AtomicBool::new(false)).unwrap();
    let patch = converter.accept(hole, &first.reply).unwrap();
    assert!(file.replace(&patch.symbol, &patch.text));
    let rendered = file.render();
    store.write(&rendered.path, &rendered.text).unwrap();
    assert_eq!(rendered.text.lines().nth(2).unwrap().trim(), "\"x\"");
    assert_eq!(converter.checks(Path::new("/out"))[0].program, "cargo");
    let failed = CommandOutput {
        name: "check".into(),
        exit_code: Some(101),
        stdout: "3".into(),
        stderr: String::new(),
        timed_out: false,
    };
    assert!(!failed.success());
    let errors = converter.diagnostics(&failed, &plan);
    let location = errors[0].location.as_ref().unwrap();
    assert_eq!(rendered.symbol_at(location.line), Some(&hole.symbol));
    assert_eq!(rendered.symbol_at(1), None);

    // Retry with the errors, then fall back to the stub.
    let second = llm
        .complete(hole, &errors, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(second.reply.code, "1");
    assert!(file.stub(&hole.symbol));
    assert!(file.render().text.contains("todo!()"));
    assert_eq!(file.render().symbol_at(2), Some(&hole.symbol));

    let bad = LlmReply {
        code: "unsafe {}".into(),
    };
    assert!(converter.accept(hole, &bad).is_err());
    assert!(matches!(
        store.write("../x", ""),
        Err(StoreError::Outside(_))
    ));
}

#[test]
fn model_types_round_trip_through_json() {
    let project = Project {
        root: PathBuf::from("/src"),
        files: vec![source()],
        skipped: vec![Skipped {
            path: "a.dll".into(),
            reason: "binary".into(),
        }],
    };
    round_trip(&project);
    round_trip(&Fake.detect(&project).unwrap());
    let index = Fake.index(&project.files[0]).value;
    round_trip(&index);
    let opts = Options {
        name: "app-rs".into(),
        llm: false,
    };
    let plan = Fake.plan(std::slice::from_ref(&index), &opts).value;
    round_trip(&plan);
    round_trip(&plan.names);
    let draft = Fake.convert(&project.files[0], &index, &plan);
    round_trip(&draft);
    round_trip(&report());
    round_trip(&State {
        tool_version: "0.1.0".into(),
        converter: "fake".into(),
        options: opts,
        sources: vec![SourceState {
            path: SRC.into(),
            hash: project.files[0].hash.clone(),
            status: Status::NeedsReview,
            commit: Some("abc".into()),
        }],
        outputs: vec![OutputState {
            path: OUT.into(),
            hash: sha256_hex(b"x"),
            commit: None,
        }],
    });
}

fn report() -> Report {
    let id = SymbolId::new(SRC, "Create.Command.Get", 1);
    Report {
        tool_version: "0.1.0".into(),
        converter: "fake".into(),
        failed: false,
        files: vec![FileResult {
            path: SRC.into(),
            outputs: vec![OUT.into()],
            status: Status::Converted,
            checked: true,
            functions: vec![FunctionResult {
                symbol: id,
                source_path: SRC.into(),
                output_path: OUT.into(),
                status: Status::Converted,
                checked: true,
                codes: vec![Code::new("BE-R001")],
                llm_model: None,
                account: None,
                reach: None,
            }],
            diagnostics: vec![],
        }],
        skipped: vec![],
        diagnostics: vec![],
        excluded: vec![],
        check: Some(CheckOutcome::NotRun),
        check_reason: Some("cargo is missing".into()),
        check_rounds: Some(1),
        routes: vec![],
        read_outside: vec![],
        kept: vec![OUT.into()],
        llm_calls: Some(3),
        llm_cached: Some(1),
        sharing: None,
        packages: Vec::new(),
        apart: Vec::new(),
    }
}

#[test]
fn json_names_are_stable() {
    let json = serde_json::to_value(report()).unwrap();
    assert_eq!(json["files"][0]["status"], "converted");
    assert_eq!(
        json["files"][0]["functions"][0]["symbol"],
        "Features/Create.cs#Create.Command.Get~1"
    );
    assert_eq!(
        serde_json::to_value(Status::NeedsReview).unwrap(),
        "needs_review"
    );
    assert_eq!(serde_json::to_value(Status::Manual).unwrap(), "manual");
}

#[test]
fn status_is_honest() {
    assert_eq!(report().exit_code(), 0);
    let mut unchecked = report();
    unchecked.files[0].checked = false;
    assert!(!unchecked.files[0].is_green());
    assert_eq!(unchecked.exit_code(), 2);
    let mut manual = report();
    manual.files[0].functions[0].status = Status::Manual;
    assert_eq!(manual.exit_code(), 2);
    let mut failed = report();
    failed.failed = true;
    assert_eq!(failed.exit_code(), 1);
    assert_eq!(Status::Converted.max(Status::Manual), Status::Manual);
}

fn skipped(path: &str, reason: &str) -> Skipped {
    Skipped {
        path: path.into(),
        reason: reason.into(),
    }
}

/// Finding 6.
#[test]
fn exit_code_zero_needs_a_converted_file_and_nothing_left_over() {
    // The review's input.
    let mut nothing = report();
    nothing.files = vec![];
    nothing.skipped = vec![skipped("A.cs", "not UTF-8 text")];
    nothing.diagnostics = vec![Diagnostic::new(
        Severity::Manual,
        "C# rules are not built yet",
    )];
    assert_eq!(nothing.exit_code(), 2);

    let mut empty = report();
    empty.files = vec![];
    assert_eq!(empty.exit_code(), 2);

    let mut no_output = report();
    no_output.files[0].outputs = vec![];
    assert_eq!(no_output.exit_code(), 2);

    let mut left_out = report();
    left_out.skipped = vec![skipped("A.cs", "not UTF-8 text")];
    assert_eq!(left_out.exit_code(), 2);

    for severity in [Severity::Manual, Severity::Error] {
        let mut run = report();
        run.diagnostics = vec![Diagnostic::new(severity, "x")];
        assert_eq!(run.exit_code(), 2);
        let mut file = report();
        file.files[0].diagnostics = vec![Diagnostic::new(severity, "x")];
        assert_eq!(file.exit_code(), 2);
    }

    let mut fine = report();
    fine.diagnostics = vec![Diagnostic::new(Severity::Warning, "x")];
    // Folders left out on purpose are no skipped source, wherever listed.
    let folders = [
        skipped("bin/", "build output folder, holds 2 .cs files"),
        skipped(".git/", "version control folder"),
        skipped(".vs/", "excluded by an ignore rule"),
    ];
    fine.skipped = folders.to_vec();
    fine.excluded = folders.to_vec();
    assert_eq!(fine.exit_code(), 0);

    for source in [
        skipped("gen/", "excluded by an ignore rule, holds 1 .cs file"),
        skipped("locked/", "cannot read: denied"),
    ] {
        assert!(!source.is_excluded_folder(), "{}", source.path);
    }
}

#[test]
fn a_report_without_the_new_fields_still_reads() {
    let mut json = serde_json::to_value(report()).unwrap();
    for field in [
        "excluded",
        "check",
        "check_reason",
        "check_rounds",
        "kept",
        "llm_calls",
        "llm_cached",
    ] {
        let removed = json.as_object_mut().unwrap().remove(field);
        assert!(removed.is_some(), "{field}");
    }
    let old: Report = serde_json::from_value(json).unwrap();
    assert_eq!((old.check, old.llm_calls), (None, None));
    assert_eq!(
        serde_json::to_value(CheckOutcome::NotRun).unwrap(),
        "not_run"
    );
}

#[test]
fn a_rename_without_a_reason_is_found() {
    let index = Fake.index(&source()).value;
    let opts = Options {
        name: "a".into(),
        llm: false,
    };
    let mut plan = Fake.plan(&[index], &opts).value;
    plan.names.entries[1].reason = None;
    assert_eq!(plan.names.unexplained_renames().len(), 1);
}

#[test]
fn hashes_are_sha256_hex_and_codes_know_their_kind() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(Code::new("BE-W001").severity(), Severity::Warning);
    assert_eq!(Code::new("NG-X001").severity(), Severity::Manual);
    assert_eq!(Code::new("BE-R001").severity(), Severity::Info);
    let schema: serde_json::Value = serde_json::from_str(LLM_REPLY_SCHEMA).unwrap();
    assert_eq!(schema["required"][0], "code");
}

#[test]
fn a_parameter_without_a_default_field_still_loads() {
    let old = r#"{"name":"a","type_name":"int","attributes":[]}"#;
    let param: Param = serde_json::from_str(old).unwrap();
    assert_eq!(param.default, None);
}

#[test]
fn open_routes_are_listed_before_everything_else() {
    let route = |verb: &str, path: &str, open: bool, why: &str| RouteAccess {
        verb: verb.into(),
        path: path.into(),
        file: SRC.into(),
        line: 7,
        open,
        why: why.into(),
        reach: None,
        around: Vec::new(),
    };
    let mut report = report();
    report.routes = vec![
        route("GET", "/api/a", true, "no attribute restricts it"),
        route("POST", "/api/b", false, "access control is not converted"),
        route("PUT", "/api/c", false, "access control is not converted"),
        route("GET", "/api/d", false, "another reason"),
    ];
    report.read_outside = vec!["/up/Directory.Build.props".into()];

    let markdown = conv_core::report::markdown(&report);

    // One short page first; then the open routes, before any other list.
    let short = markdown.find("\n## ").unwrap();
    assert!(
        markdown[short..].starts_with("\n## In short\n"),
        "{markdown}"
    );
    let first = short + 1 + markdown[short + 1..].find("\n## ").unwrap();
    assert!(
        markdown[first..].starts_with("\n## Open routes: check these against the original\n"),
        "{markdown}"
    );
    assert!(first < markdown.find("| Functions |").unwrap());
    assert!(
        markdown
            .contains("- `GET /api/a` (`Features/Create.cs` line 7): `no attribute restricts it`"),
        "{markdown}"
    );
    // A closed route is named only where it says what it waits for.
    let waits = markdown.find("\n## What each address waits for\n").unwrap();
    assert!(!markdown[..waits].contains("/api/b"), "{markdown}");
    assert!(markdown[waits..].contains("`POST /api/b`"), "{markdown}");
    assert!(
        markdown.contains("Closed routes: 3. Main reason: `access control is not converted` (2)."),
        "{markdown}"
    );
    assert!(markdown.contains("/up/Directory.Build.props"), "{markdown}");
    assert!(markdown.contains("127.0.0.1"), "{markdown}");
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["routes"][0]["path"], "/api/a");
    assert_eq!(json["routes"][0]["open"], true);
    assert_eq!(json["read_outside"][0], "/up/Directory.Build.props");
}

#[test]
fn not_needed_is_counted_apart_and_said_to_be_a_reclassification() {
    let mut run = report();
    run.check = Some(CheckOutcome::Passed);
    run.kept = vec![];
    let mut schema = run.files[0].functions[0].clone();
    schema.symbol = SymbolId::new("Features/Create.cs", "Init.Up", 1);
    schema.status = Status::NotNeeded;
    schema.codes = vec![Code::new("BE-N001")];
    run.files[0].functions.push(schema);
    // It blocks nothing and is never added to Converted.
    assert_eq!(run.exit_code(), 0);
    let counts = conv_core::report::counts(&run);
    assert_eq!(
        (
            counts.converted,
            counts.manual,
            counts.not_needed,
            counts.not_checked
        ),
        (1, 0, 1, 0)
    );
    let text = conv_core::report::markdown(&run);
    for wanted in [
        "| Converted | 1 |",
        "| Not needed (reclassified) | 1 |",
        "## Not needed: a reclassification, not a conversion",
        "`Init.Up`",
    ] {
        assert!(text.contains(wanted), "{wanted}\n{text}");
    }
    assert!(!text.contains("Everything was converted"), "{text}");
    assert!(!text.contains("## What needs your attention"), "{text}");
    assert_eq!(
        serde_json::to_value(Status::NotNeeded).unwrap(),
        "not_needed"
    );
    assert_eq!(Status::NotNeeded.max(Status::Converted), Status::Converted);
    assert_eq!(Status::NotNeeded.max(Status::Manual), Status::Manual);

    // Nothing but schema code is not a green run: nothing was converted.
    run.files[0].functions.remove(0);
    run.files[0].status = Status::NotNeeded;
    assert_eq!(run.exit_code(), 2);
}

#[test]
fn the_report_shows_compiles_accounted_and_proven_apart() {
    use conv_core::account::{Account, WrittenBy};
    let account = |by, problems: &[&str]| Account {
        by,
        statements: 2,
        matched: if problems.is_empty() { 2 } else { 0 },
        missing: problems.iter().map(|p| (*p).to_owned()).collect(),
        cannot_tell: if problems.is_empty() { vec![] } else { vec![7] },
        drift: vec![],
        corrected: false,
    };
    let mut report = report();
    let base = report.files[0].functions[0].clone();
    report.files[0].functions = vec![
        FunctionResult {
            account: Some(account(WrittenBy::Rules, &[])),
            ..base.clone()
        },
        FunctionResult {
            account: Some(account(
                WrittenBy::Model,
                &["statement 2 is not accounted for"],
            )),
            status: Status::NeedsReview,
            ..base.clone()
        },
        FunctionResult {
            checked: false,
            ..base.clone()
        },
        FunctionResult {
            status: Status::Manual,
            ..base
        },
    ];
    let text = conv_core::report::markdown(&report);
    for line in [
        "| Compiles | 2 of 3 |",
        "| Every statement matched | 1 of 3 (rules 1, model 0) |",
        "| Proven to behave the same | not measured |",
        "Source statements of these functions: 2 matched, 1 missing, 1 cannot tell.",
        "Functions without every statement matched: 1.",
        "such as an interface member): 1.",
        "Accounted does not mean same behaviour",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}
