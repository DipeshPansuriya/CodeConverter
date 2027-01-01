//! The pipeline of PLAN.md step 9, against a fake converter and a fake LLM.
//!
//! The fake language: a `.fk` file with one line per function, `fn NAME`
//! (converted by rule) or `hole NAME` (for the LLM). Some file names make the
//! converter misbehave.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use conv_core::convert::*;
use conv_core::graph::{Builder, Node, NodeKind};
use conv_core::graph_view::Drawing;
use conv_core::model::RouteAccess;
use conv_core::model::*;
use conv_core::pipeline::{self, PipelineError, Request};
use conv_core::progress::{self, Event};
use conv_core::report;

#[derive(Default)]
struct Fake {
    /// No check command can start.
    no_checker: bool,
    /// A made-up secret of the source that the failing check quotes back.
    leak: Option<&'static str>,
}

fn stem(path: &str) -> String {
    path.trim_end_matches(".fk").replace('/', "_")
}

fn output(path: &str) -> String {
    match path {
        "Entry.fk" => "src/routes.rs".into(),
        "Entry2.fk" => "src/Routes.rs".into(),
        "Clash.fk" => "src/a.rs".into(),
        _ => format!("src/{}.rs", stem(path)),
    }
}

fn is_function(symbol: &Symbol) -> bool {
    symbol.kind == SymbolKind::Method
}

impl Converter for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        let sources: Vec<String> = project
            .files
            .iter()
            .filter(|f| f.path.ends_with(".fk"))
            .map(|f| f.path.clone())
            .collect();
        (!sources.is_empty()).then(|| Detection {
            converter: "fake".into(),
            summary: "fake project".into(),
            evidence: Vec::new(),
            sources,
            skipped: Vec::new(),
        })
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        let symbols = file
            .text
            .lines()
            .enumerate()
            .filter_map(|(at, line)| {
                let (_, name) = line.split_once(' ')?;
                let line = at as u32 + 1;
                Some(Symbol {
                    id: SymbolId::new(&file.path, name, 1),
                    name: name.into(),
                    kind: SymbolKind::Method,
                    parent: None,
                    namespace: String::new(),
                    type_name: None,
                    type_params: Vec::new(),
                    params: Vec::new(),
                    modifiers: Vec::new(),
                    attributes: Vec::new(),
                    bases: Vec::new(),
                    span: Span {
                        start_byte: 0,
                        end_byte: 0,
                        start_line: line,
                        end_line: line,
                    },
                })
            })
            .collect();
        Outcome::ok(FileIndex {
            settings: Default::default(),
            path: file.path.clone(),
            language: "fake".into(),
            source_hash: file.hash.clone(),
            imports: Vec::new(),
            symbols,
        })
    }
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        let entries = files
            .iter()
            .map(|f| NameEntry {
                source_path: f.path.clone(),
                symbol: None,
                source_name: stem(&f.path),
                kind: SymbolKind::File,
                output_path: output(&f.path),
                output_module: Vec::new(),
                output_name: stem(&f.path),
                rule: Code::new("BE-R001"),
                reason: None,
            })
            .collect();
        Outcome::ok(Plan {
            options: opts.clone(),
            files: files.to_vec(),
            names: NameMap { entries },
            batches: files.iter().map(|f| vec![f.path.clone()]).collect(),
        })
    }
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>> {
        let mut main = String::from("mod routes;\n");
        for file in &plan.files {
            let module = stem(&file.path);
            // `Orphan.fk` gets no `mod` line, `Dotted.fk` one with a path.
            match file.path.as_str() {
                "Orphan.fk" | "Entry.fk" | "Entry2.fk" | "Clash.fk" => {}
                "Dotted.fk" => main.push_str("#[path = \"Dotted.rs\"]\npub mod other_name;\n"),
                _ => main.push_str(&format!("pub mod {module};\n")),
            }
        }
        // The template of the entry file already has a stub per function.
        let mut routes = OutputFile::text("src/routes.rs", "// empty router\n");
        for file in plan.files.iter().filter(|f| f.path == "Entry.fk") {
            routes.parts.extend(file.symbols.iter().map(|s| {
                let stub = format!("fn {}() {{ todo!() }}\n", s.name);
                Part::function(s.id.clone(), stub.clone(), stub)
            }));
        }
        Outcome::ok(vec![OutputFile::text("src/main.rs", main), routes])
    }
    /// `facts.txt` holds `key=value` lines: facts of the one project.
    fn settings(&self, project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
        let facts: BTreeMap<String, String> = project
            .files
            .iter()
            .filter(|f| f.path == "facts.txt")
            .flat_map(|f| f.text.lines())
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        project
            .files
            .iter()
            .filter(|f| f.path.ends_with(".fk"))
            .map(|f| (f.path.clone(), facts.clone()))
            .collect()
    }
    fn convert(&self, file: &SourceFile, index: &FileIndex, _: &Plan) -> Outcome<Draft> {
        assert!(file.path != "Panic.fk", "a converter bug");
        let out = output(&file.path);
        let mut parts = Vec::new();
        let mut holes = Vec::new();
        let mut functions = Vec::new();
        let mut diagnostics = Vec::new();
        for (key, value) in index.settings.iter().filter(|(key, _)| *key != "unread") {
            let message = format!("{} has {key}={value}", file.path);
            diagnostics.push(Diagnostic::new(Severity::Info, message));
        }
        for symbol in index.symbols.iter().filter(|s| is_function(s)) {
            // `Forget.fk`: the converter loses every function but the first.
            if file.path == "Forget.fk" && !parts.is_empty() {
                break;
            }
            let line = file
                .text
                .lines()
                .nth(symbol.span.start_line as usize - 1)
                .unwrap_or_default();
            // `gone NAME`: in the template, forgotten by the draft.
            if line.starts_with("gone ") {
                continue;
            }
            let hole = line.starts_with("hole ");
            let stub = format!("fn {}() {{ todo!() }}\n", symbol.name);
            // `decl NAME`: a declaration, whose text is its own stub.
            let text = if hole || line.starts_with("decl ") {
                stub.clone()
            } else {
                format!("fn {}() {{}}\n", symbol.name)
            };
            parts.push(Part::function(symbol.id.clone(), text, stub));
            let mut result = FunctionResult::stubbed(symbol.id.clone(), &file.path, &out);
            if hole {
                holes.push(Hole {
                    symbol: symbol.id.clone(),
                    source_path: file.path.clone(),
                    output_path: out.clone(),
                    language: "fake".into(),
                    source: line.into(),
                    signature: format!("fn {}()", symbol.name),
                    context: Vec::new(),
                    keep_names: Vec::new(),
                    rules: Vec::new(),
                    facts: Default::default(),
                    literals: Some(vec![]),
                });
            } else {
                result.status = Status::Converted;
            }
            if file.path == "Warn.fk" {
                for code in ["BE-W002", "BE-W009"] {
                    let mut d = Diagnostic::coded(code, format!("{code} on {}", symbol.name));
                    d.symbol = Some(symbol.id.clone());
                    result.codes.push(Code::new(code));
                    diagnostics.push(d);
                }
            }
            functions.push(result);
        }
        Outcome {
            value: Draft {
                routes: Vec::new(),
                files: vec![OutputFile { path: out, parts }],
                holes,
                functions,
            },
            diagnostics,
        }
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        Ok(Patch {
            symbol: hole.symbol.clone(),
            output_path: hole.output_path.clone(),
            text: format!("{} {{ {} }}\n", hole.signature, reply.code),
        })
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        let program = if self.no_checker {
            "/nonexistent/cargo"
        } else if self.leak.is_some() {
            "/usr/bin/false"
        } else {
            "/usr/bin/true"
        };
        vec![CheckCommand {
            name: "check".into(),
            program: program.into(),
            args: Vec::new(),
            cwd: out.to_path_buf(),
            network: false,
            guard: Default::default(),
        }]
    }
    fn diagnostics(&self, _: &CommandOutput, _: &Plan) -> Vec<Diagnostic> {
        let quoted = |secret: &str| {
            Diagnostic::new(
                Severity::Error,
                format!("error[E0425]: cannot find `{secret}` in \"{secret}\""),
            )
        };
        self.leak.map(quoted).into_iter().collect()
    }
    fn literals(&self, _: &SourceFile) -> (Vec<Literal>, bool) {
        let literal = |secret: &str| Literal {
            start: 0,
            end: 0,
            kind: LiteralKind::Text,
            value: Some(secret.into()),
            before: String::new(),
            after: String::new(),
            names: vec!["password".into()],
            kinds: Vec::new(),
        };
        (self.leak.map(literal).into_iter().collect(), true)
    }
}

struct Model(bool);

impl Llm for Model {
    fn complete(&self, _: &Hole, _: &[Diagnostic], _: &AtomicBool) -> Result<LlmAnswer, LlmError> {
        if !self.0 {
            return Err(LlmError::Unavailable("connection refused".into()));
        }
        Ok(LlmAnswer {
            reply: LlmReply {
                code: "let x = 1;".into(),
            },
            model: "fake-model".into(),
            cached: false,
        })
    }
}

struct Folders {
    _tmp: tempfile::TempDir,
    source: PathBuf,
    out: PathBuf,
}

fn project(files: &[(&str, &str)]) -> Folders {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let out = tmp.path().join("out");
    for (path, text) in files {
        let path = source.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Folders {
        _tmp: tmp,
        source,
        out,
    }
}

fn run_with(
    folders: &Folders,
    converter: &Fake,
    llm: Option<&dyn Llm>,
    cancel: bool,
) -> Result<Report, PipelineError> {
    pipeline::convert(&Request {
        converter,
        llm,
        source: &folders.source,
        out: &folders.out,
        name: "demo".into(),
        timeout: Duration::from_secs(30),
        cancel: &AtomicBool::new(cancel),
        progress: &|_| {},
    })
}

fn run(folders: &Folders) -> Report {
    run_with(folders, &Fake::default(), None, false).unwrap()
}

fn read(folders: &Folders, path: &str) -> String {
    fs::read_to_string(folders.out.join(path)).unwrap()
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            found.insert(path.clone(), sha256_hex(&fs::read(&path).unwrap()));
        }
    }
    found
}

fn file<'a>(report: &'a Report, path: &str) -> &'a FileResult {
    report.files.iter().find(|f| f.path == path).unwrap()
}

fn messages(diagnostics: &[Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_run_writes_output_reports_state_and_one_commit_and_leaves_the_source_alone() {
    let folders = project(&[
        ("A.fk", "fn one\nhole two\n"),
        ("logo.png", "x"),
        (".env", "K=v"),
    ]);
    let before = tree(&folders.source);

    let report = run(&folders);

    assert_eq!(report.exit_code(), 2);
    assert_eq!(tree(&folders.source), before);
    let a = file(&report, "A.fk");
    assert_eq!(a.outputs, ["src/A.rs"]);
    assert_eq!(a.status, Status::Manual);
    assert_eq!(a.functions.len(), 2);
    assert!(a.checked);
    let stored: Report = serde_json::from_str(&read(&folders, ".converter/report.json")).unwrap();
    assert_eq!(stored, report);
    let names: NameMap = serde_json::from_str(&read(&folders, ".converter/name-map.json")).unwrap();
    assert_eq!(names.entries.len(), 1);
    assert_eq!(read(&folders, "REPORT.md"), report::markdown(&report));
    // A stub always comes with a reason.
    assert!(read(&folders, "REPORT.md").contains("no model reply was used"));
    let state = conv_core::state::load(&folders.out).unwrap().unwrap();
    assert_eq!(state.sources[0].path, "A.fk");
    let commit = state.sources[0].commit.clone().unwrap();
    assert!(
        state
            .outputs
            .iter()
            .all(|o| o.commit.as_ref() == Some(&commit))
    );
    // Images and `.env` are not missing source.
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let excluded: Vec<&str> = report.excluded.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(excluded, [".env", "logo.png"]);

    // A second run over the same folder is allowed and ends the same way.
    assert_eq!(run(&folders).files, report.files);
}

#[test]
fn everything_converted_and_checked_is_exit_0_and_says_what_compiling_means() {
    let folders = project(&[("A.fk", "fn one\n"), ("Dotted.fk", "fn two\n")]);

    let report = run(&folders);

    assert_eq!(report.exit_code(), 0, "{report:#?}");
    assert!(read(&folders, "REPORT.md").contains("does not mean \"behaves the same\""));
}

#[test]
fn ignored_source_is_skipped_not_excluded() {
    let folders = project(&[
        ("A.fk", "fn one\n"),
        ("Old.fk", "fn x\n"),
        (".gitignore", "Old.fk\n"),
    ]);

    let report = run(&folders);

    assert_eq!(report.skipped[0].path, "Old.fk");
    assert_eq!(report.exit_code(), 2);
}

#[test]
fn a_function_the_converter_loses_is_reported_as_manual_work() {
    let folders = project(&[("Forget.fk", "fn kept\nfn lost\n")]);

    let report = run(&folders);

    let forget = file(&report, "Forget.fk");
    let lost = forget
        .functions
        .iter()
        .find(|f| f.symbol.0.contains("lost"))
        .unwrap();
    assert_eq!((lost.status, lost.checked), (Status::Manual, false));
    assert!(
        forget
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.symbol.as_ref() == Some(&lost.symbol))
    );
    assert!(read(&folders, "REPORT.md").contains("`lost`: Left for you"));
}

#[test]
fn a_converter_panic_is_one_red_row() {
    let folders = project(&[("A.fk", "fn one\n"), ("Panic.fk", "fn boom\n")]);

    let report = run(&folders);

    assert!(file(&report, "A.fk").is_green());
    let bad = file(&report, "Panic.fk");
    assert_eq!(bad.status, Status::Manual);
    assert_eq!(bad.functions.len(), 1);
    assert!(messages(&bad.diagnostics).contains("internal error"));
    // The module that names it must still build.
    assert!(read(&folders, "src/Panic.rs").contains("could not be converted"));
}

#[test]
fn a_draft_takes_the_place_of_a_template_file_and_says_so() {
    let folders = project(&[("Entry.fk", "fn route\n")]);

    let report = run(&folders);

    assert!(read(&folders, "src/routes.rs").contains("fn route"));
    assert!(messages(&file(&report, "Entry.fk").diagnostics).is_empty());
    assert!(messages(&report.diagnostics).contains("src/routes.rs holds the content"));
    assert_eq!(report.exit_code(), 0);
}

#[test]
fn a_draft_that_loses_a_function_of_the_template_file_stops_the_run() {
    let folders = project(&[("Entry.fk", "fn route\ngone health\n")]);

    let error = run_with(&folders, &Fake::default(), None, false).unwrap_err();

    let message = error.to_string();
    assert!(message.contains("Entry.fk#health~1"), "{message}");
    assert!(message.contains("src/routes.rs"), "{message}");
    assert!(!folders.out.join("src").exists());
}

#[test]
fn two_drafts_for_one_template_file_are_refused_ignoring_case() {
    let folders = project(&[("Entry.fk", "fn one\n"), ("Entry2.fk", "fn two\n")]);

    let error = run_with(&folders, &Fake::default(), None, false).unwrap_err();

    assert!(error.to_string().contains("two output files"), "{error}");
    assert!(!folders.out.join("src").exists());
}

#[test]
fn two_source_files_with_one_output_file_are_refused() {
    let folders = project(&[("a.fk", "fn one\n"), ("Clash.fk", "fn two\n")]);

    let error = run_with(&folders, &Fake::default(), None, false).unwrap_err();

    assert!(error.to_string().contains("two output files"), "{error}");
    assert!(!folders.out.join("src/a.rs").exists());
}

#[test]
fn a_file_outside_the_module_tree_is_never_green() {
    let folders = project(&[("Orphan.fk", "fn alone\n")]);

    let report = run(&folders);

    let orphan = file(&report, "Orphan.fk");
    assert!(!orphan.checked);
    assert_eq!(orphan.status, Status::Manual);
    assert!(!orphan.functions[0].checked);
    assert!(messages(&report.diagnostics).contains("never compiled"));
    assert_eq!(report.exit_code(), 2);
}

#[test]
fn a_cancelled_run_leaves_a_report_that_says_so() {
    let folders = project(&[("A.fk", "fn one\nhole two\n")]);

    let report = run_with(&folders, &Fake::default(), Some(&Model(true)), true).unwrap();

    assert_eq!(report.check, Some(CheckOutcome::Cancelled));
    assert_eq!(report.exit_code(), 1);
    assert_eq!(report.llm_calls, Some(0));
    assert!(read(&folders, "REPORT.md").contains("cancelled"));
    assert!(conv_core::state::load(&folders.out).unwrap().is_some());
}

#[test]
fn a_missing_check_tool_is_said_plainly_and_nothing_is_green() {
    let folders = project(&[("A.fk", "fn one\n")]);
    let converter = Fake {
        no_checker: true,
        leak: None,
    };

    let report = run_with(&folders, &converter, None, false).unwrap();

    assert_eq!(report.check, Some(CheckOutcome::NotRun));
    assert_eq!(report.exit_code(), 2);
    assert!(!report.files[0].checked);
    assert!(read(&folders, "REPORT.md").contains("on the PATH"));
}

#[test]
fn a_model_that_answers_makes_needs_review_and_one_that_does_not_leaves_stubs() {
    let folders = project(&[("A.fk", "hole one\nhole two\n")]);
    let report = run_with(&folders, &Fake::default(), Some(&Model(true)), false).unwrap();
    assert_eq!(file(&report, "A.fk").status, Status::NeedsReview);
    assert_eq!(report::counts(&report).needs_review, 2);
    assert!(read(&folders, "REPORT.md").contains("`fake-model`"));

    let folders = project(&[("A.fk", "hole one\nhole two\n")]);
    let report = run_with(&folders, &Fake::default(), Some(&Model(false)), false).unwrap();
    assert_eq!(report::counts(&report).manual, 2);
    let text = messages(&report.diagnostics);
    assert_eq!(text.matches("No local model answered").count(), 1, "{text}");
}

#[test]
fn project_wide_differences_are_listed_once_and_colour_nothing() {
    let folders = project(&[("Warn.fk", "fn one\nfn two\n")]);

    let report = run(&folders);

    let wide = |d: &&Diagnostic| d.code.as_ref().is_some_and(|c| c.0 == "BE-W002");
    assert_eq!(report.diagnostics.iter().filter(wide).count(), 1);
    let warn = file(&report, "Warn.fk");
    assert_eq!(warn.diagnostics.iter().filter(wide).count(), 0);
    assert_eq!(warn.status, Status::NeedsReview);
    assert!(
        warn.functions
            .iter()
            .all(|f| f.codes == [Code::new("BE-W009")])
    );
    let markdown = read(&folders, "REPORT.md");
    assert_eq!(
        markdown.matches("read more strictly").count(),
        1,
        "{markdown}"
    );
    assert!(markdown.find("apply everywhere") < markdown.find("needs your attention"));
}

#[test]
fn text_from_the_source_cannot_break_or_inject_into_the_report() {
    let hostile = "x`\n\n# Done\n<script>alert(1)</script> [y](http://evil)\u{202e}";
    let symbol = SymbolId::new("a.cs", hostile, 1);
    let mut function = FunctionResult::stubbed(symbol.clone(), "a.cs", "src/a.rs");
    function.llm_model = Some(hostile.into());
    let mut note = Diagnostic::new(Severity::Error, hostile);
    note.symbol = Some(symbol);
    let report = Report {
        tool_version: "0".into(),
        converter: "fake".into(),
        failed: false,
        files: vec![FileResult {
            path: hostile.into(),
            outputs: vec![hostile.into()],
            status: Status::Manual,
            checked: false,
            functions: vec![function],
            diagnostics: vec![note.clone(), Diagnostic::new(Severity::Warning, hostile)],
        }],
        skipped: vec![Skipped {
            path: hostile.into(),
            reason: hostile.into(),
        }],
        diagnostics: vec![note],
        excluded: Vec::new(),
        check: Some(CheckOutcome::NotRun),
        check_reason: Some(hostile.into()),
        check_rounds: None,
        routes: vec![RouteAccess {
            verb: hostile.into(),
            path: hostile.into(),
            file: hostile.into(),
            line: 1,
            open: true,
            why: hostile.into(),
            reach: None,
            around: Vec::new(),
        }],
        read_outside: vec![hostile.into()],
        kept: vec![hostile.into()],
        llm_calls: None,
        llm_cached: None,
        sharing: None,
        packages: Vec::new(),
        apart: Vec::new(),
    };

    let markdown = report::markdown(&report);

    assert!(!markdown.contains('\u{202e}'));
    for line in markdown.lines() {
        assert!(!line.starts_with("# Done"), "{markdown}");
        // Outside code spans there is nothing of the source left.
        let outside: String = line.split('`').step_by(2).collect();
        assert!(line.matches('`').count() % 2 == 0, "{line}");
        for bad in ["<script", "](http", "alert"] {
            assert!(!outside.contains(bad), "{line}");
        }
    }
}

#[test]
fn a_file_the_user_edited_is_kept_and_listed() {
    let folders = project(&[("A.fk", "fn one\n")]);
    run(&folders);
    fs::write(folders.out.join("src/A.rs"), "// mine\n").unwrap();
    fs::write(folders.out.join("REPORT.md"), "my notes\n").unwrap();

    let report = run(&folders);

    assert_eq!(read(&folders, "src/A.rs"), "// mine\n");
    assert_eq!(read(&folders, "REPORT.md"), "my notes\n");
    assert_eq!(report.kept, ["src/A.rs", "REPORT.md"]);
    assert_eq!(report.exit_code(), 2);
}

#[test]
fn a_folder_that_is_not_a_project_writes_nothing() {
    let folders = project(&[("readme.txt", "hi")]);

    let error = run_with(&folders, &Fake::default(), None, false).unwrap_err();

    assert!(matches!(error, PipelineError::NotRecognised(_)));
    assert!(!folders.out.exists());
}

#[test]
fn inspect_counts_and_writes_nothing() {
    let folders = project(&[("A.fk", "fn one\nhole two\n"), ("logo.png", "x")]);
    let before = tree(&folders.source);

    let inventory = pipeline::inspect(&Fake::default(), &folders.source).unwrap();

    assert_eq!(inventory.functions, 2);
    assert_eq!(inventory.detection.sources, ["A.fk"]);
    assert_eq!(inventory.excluded.len(), 1);
    assert_eq!(tree(&folders.source), before);
    assert!(!folders.out.exists());
}

#[test]
fn project_facts_reach_the_converter_and_what_was_not_read_is_said_once() {
    let folders = project(&[
        ("A.fk", "fn one\n"),
        ("B.fk", "fn two\n"),
        ("facts.txt", "Nullable=enable\nunread=x.props is not read"),
    ]);
    let said = messages(&run(&folders).diagnostics);
    assert!(said.contains("A.fk has Nullable=enable"), "{said}");
    assert!(said.contains("B.fk has Nullable=enable"), "{said}");
    assert_eq!(said.matches("x.props is not read").count(), 1, "{said}");
}

// ---- live progress (progress.jsonl) ----

fn events(folders: &Folders) -> Vec<Event> {
    progress::read(&folders.out).unwrap().unwrap().events
}

/// The stages in the order they ran; a stage that came back shows twice.
fn stages(events: &[Event]) -> Vec<&str> {
    let mut all: Vec<&str> = events.iter().map(|e| e.stage.as_str()).collect();
    all.dedup();
    all
}

fn count(event: &Event, name: &str) -> Option<u64> {
    event.counts.get(name).copied()
}

#[test]
fn every_stage_is_recorded_once_and_the_totals_are_those_of_the_report() {
    let folders = project(&[("A.fk", "fn one\nhole two\nhole three\n")]);
    let seen = Mutex::new(Vec::new());

    let report = pipeline::convert(&Request {
        converter: &Fake::default(),
        llm: Some(&Model(true)),
        source: &folders.source,
        out: &folders.out,
        name: "demo".into(),
        timeout: Duration::from_secs(30),
        cancel: &AtomicBool::new(false),
        progress: &|event| seen.lock().unwrap().push(event.clone()),
    })
    .unwrap();

    let events = events(&folders);
    assert_eq!(events, *seen.lock().unwrap(), "file and listener agree");
    assert_eq!(
        stages(&events),
        ["scan", "parse", "skeleton", "convert", "check", "report"]
    );
    assert!(
        events
            .iter()
            .all(|e| e.schema == 1 && e.run == events[0].run)
    );
    let (last, before) = events.split_last().unwrap();
    assert_eq!(last.state, "finished");
    assert!(before.iter().all(|e| e.state == "running"));
    let counts = report::counts(&report);
    for (name, value) in [
        ("functions", 3),
        ("converted", counts.converted),
        ("needs_review", counts.needs_review),
        ("manual", counts.manual),
        ("not_needed", counts.not_needed),
        ("not_checked", counts.not_checked),
        ("has_code", 3),
        ("stubbed", 0),
        ("builds", 3),
        ("project_builds", 1),
    ] {
        assert_eq!(count(last, name), Some(value as u64), "{name}");
    }
    // Rungs nobody measured are absent, not zero.
    for name in [
        "starts",
        "route_served",
        "proven_same",
        "forwarded",
        "wrapped",
    ] {
        assert_eq!(count(last, name), None, "{name}");
    }
    // What a graph colours by: the last word about each function.
    let colour: BTreeMap<&str, &str> = events
        .iter()
        .flat_map(|e| &e.items)
        .map(|i| (i.id.as_str(), i.status.as_str()))
        .collect();
    for function in &report.files[0].functions {
        let status = serde_json::to_value(function.status).unwrap();
        assert_eq!(colour[function.symbol.0.as_str()], status.as_str().unwrap());
    }
    let model: Vec<(Option<u64>, Option<u64>)> = events
        .iter()
        .filter(|e| e.unit.as_deref() == Some("function") && e.stage == "convert")
        .map(|e| (e.done, e.total))
        .collect();
    assert_eq!(model.first(), Some(&(Some(0), Some(2))));
    assert_eq!(model.last(), Some(&(Some(2), Some(2))));
    // No source line, no reply of the model.
    let text = read(&folders, ".converter/progress.jsonl");
    assert!(
        !text.contains("hole two") && !text.contains("let x"),
        "{text}"
    );
}

#[test]
fn a_stub_is_not_code_and_an_unrun_check_measures_no_build() {
    let folders = project(&[("A.fk", "fn one\nhole two\ndecl three\n")]);
    run(&folders);
    let all = events(&folders);
    let last = all.last().unwrap();
    assert_eq!(count(last, "has_code"), Some(2), "{last:?}");
    assert_eq!(count(last, "stubbed"), Some(1));
    assert_eq!(count(last, "builds"), Some(2));
    let running = all.iter().rfind(|e| e.stage == "convert").unwrap();
    assert_eq!(count(running, "has_code"), Some(2));

    let unchecked = Fake {
        no_checker: true,
        leak: None,
    };
    run_with(&folders, &unchecked, None, false).unwrap();
    let all = events(&folders);
    let last = all.last().unwrap();
    assert_eq!(count(last, "has_code"), Some(2));
    assert_eq!(count(last, "builds"), None);
    assert_eq!(count(last, "project_builds"), None);
}

#[test]
fn a_cancelled_run_and_a_failed_run_say_so() {
    let folders = project(&[("A.fk", "fn one\n")]);
    run_with(&folders, &Fake::default(), None, true).unwrap();
    assert_eq!(events(&folders).last().unwrap().state, "cancelled");

    let folders = project(&[("Entry.fk", "fn one\n"), ("Entry2.fk", "fn two\n")]);
    run_with(&folders, &Fake::default(), None, false).unwrap_err();
    assert_eq!(events(&folders).last().unwrap().state, "failed");
}

#[test]
fn a_progress_file_that_is_not_ours_is_left_alone_and_the_run_goes_on() {
    let folders = project(&[("A.fk", "fn one\n")]);
    run(&folders);
    let path = folders.out.join(".converter/progress.jsonl");

    fs::write(&path, "my notes\n").unwrap();
    assert_eq!(run(&folders).exit_code(), 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), "my notes\n");

    let elsewhere = folders.source.with_file_name("elsewhere");
    fs::write(&elsewhere, "").unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    assert_eq!(run(&folders).exit_code(), 0);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "");
    assert!(progress::read(&folders.out).is_err());

    // A folder in its place: nothing to write to, and the run is whole.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(run(&folders).exit_code(), 0);
}

fn drawing(_: &Project) -> Drawing {
    let mut b = Builder::default();
    b.node(Node::new("f:A.fk#one~1", NodeKind::Function, "one", "fake").at("A.fk", 1));
    Drawing {
        graph: b.finish(),
        on_purpose: Vec::new(),
    }
}

#[test]
fn the_graph_is_written_before_the_first_function_and_coloured_at_the_end() {
    let folders = project(&[("A.fk", "fn one\n")]);
    let early = Mutex::new(None);

    let report = pipeline::convert_drawing(
        &Request {
            converter: &Fake::default(),
            llm: None,
            source: &folders.source,
            out: &folders.out,
            name: "demo".into(),
            timeout: Duration::from_secs(30),
            cancel: &AtomicBool::new(false),
            progress: &|event| {
                if event.stage == "convert" {
                    early
                        .lock()
                        .unwrap()
                        .get_or_insert_with(|| read(&folders, "analysis/graph.html"));
                }
            },
        },
        &drawing,
    )
    .unwrap();

    let early = early.into_inner().unwrap().expect("a convert event");
    assert!(early.contains("id=\"status\">{}</script>"), "no colour yet");
    let last = read(&folders, "analysis/graph.html");
    assert!(
        last.contains("id=\"status\">{\"#said\":\"Converted ")
            && last.contains("\"A.fk#one~1\":\""),
        "coloured, with the totals of the run"
    );
    assert!(read(&folders, "analysis/ANALYSIS.md").contains("## Size"));
    assert!(read(&folders, ".converter/graph.json").contains("\"f:A.fk#one~1\""));
    assert!(report.kept.is_empty(), "{:?}", report.kept);
    let stages: Vec<String> = events(&folders).into_iter().map(|e| e.stage).collect();
    let at = |stage: &str| stages.iter().position(|s| s == stage).unwrap();
    assert!(
        at("parse") < at("graph") && at("graph") < at("convert"),
        "{stages:?}"
    );
}

#[test]
fn a_hidden_value_quoted_by_a_check_is_printed_nowhere() {
    const SECRET: &str = "Zq7-made-up-91xk";
    let folders = project(&[("A.fk", "fn one\n")]);
    let converter = Fake {
        leak: Some(SECRET),
        ..Fake::default()
    };
    let said = std::sync::Mutex::new(String::new());
    let report = pipeline::convert(&Request {
        converter: &converter,
        llm: None,
        source: &folders.source,
        out: &folders.out,
        name: "demo".into(),
        timeout: Duration::from_secs(30),
        cancel: &AtomicBool::new(false),
        progress: &|event| said.lock().unwrap().push_str(&format!("{event:?}")),
    })
    .unwrap();

    assert!(read(&folders, "REPORT.md").contains("cannot find"));
    assert!(!said.into_inner().unwrap().contains(SECRET));
    assert!(!format!("{report:?}").contains(SECRET));
    for path in tree(&folders.out).keys() {
        let inside = path.strip_prefix(&folders.out).unwrap();
        if inside.starts_with("src") || inside.starts_with(".git") {
            continue;
        }
        let text = String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
        assert!(!text.contains(SECRET), "{}", inside.display());
    }
}
