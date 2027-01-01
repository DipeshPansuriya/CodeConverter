//! The verify loop of PLAN.md step 8, against fakes and one real cargo build.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use conv_core::account::{Facts, Need, Shows, Statement, WrittenBy};
use conv_core::convert::*;
use conv_core::model::*;
use conv_core::verify::*;

// ---- fakes ----

#[derive(Clone, Copy)]
enum Mode {
    /// Fails while any output line contains `BROKEN`. Reports each such line.
    Grep,
    /// `cargo check` on the output folder.
    Cargo,
    /// Runs this script; reads `path:line:text` from stdout like `Grep`.
    Script(&'static str),
    /// A download script, then a check script.
    Download(&'static str, &'static str),
    Missing,
    None,
}

struct Fake(Mode);

fn diag(path: &str, line: u32) -> Diagnostic {
    Diagnostic {
        location: Some(Location {
            path: path.into(),
            line,
            column: 1,
        }),
        ..Diagnostic::new(Severity::Error, "broken")
    }
}

impl Converter for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn detect(&self, _: &Project) -> Option<Detection> {
        None
    }
    fn index(&self, _: &SourceFile) -> Outcome<FileIndex> {
        unimplemented!()
    }
    fn plan(&self, _: &[FileIndex], _: &Options) -> Outcome<Plan> {
        unimplemented!()
    }
    fn scaffold(&self, _: &Plan) -> Outcome<Vec<OutputFile>> {
        unimplemented!()
    }
    fn convert(&self, _: &SourceFile, _: &FileIndex, _: &Plan) -> Outcome<Draft> {
        unimplemented!()
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        if reply.code.contains("unsafe") {
            return Err(vec![Diagnostic::new(Severity::Error, "no unsafe")]);
        }
        Ok(Patch {
            symbol: hole.symbol.clone(),
            output_path: hole.output_path.clone(),
            text: format!("{} {{\n{}\n}}\n", hole.signature, reply.code),
        })
    }
    // A part saying `AFTER <name>` writes, then calls the part of that name.
    fn halfway(&self, files: &[OutputFile], _: &[String]) -> Vec<SymbolId> {
        let parts = || files.iter().flat_map(|f| &f.parts);
        let stubbed: Vec<&SymbolId> = parts()
            .filter(|p| p.stub.as_ref() == Some(&p.text))
            .filter_map(|p| p.symbol.as_ref())
            .collect();
        parts()
            .filter(|p| {
                stubbed
                    .iter()
                    .any(|s| p.text.contains(&format!("AFTER {}", s.0)))
            })
            .filter_map(|p| p.symbol.clone())
            .collect()
    }
    // A part saying `IGNORES_CALLER` reads who calls and does not use it.
    fn unread_caller(&self, files: &[OutputFile], _: &[String]) -> Vec<SymbolId> {
        files
            .iter()
            .flat_map(|f| &f.parts)
            .filter(|p| p.text.contains("IGNORES_CALLER"))
            .filter_map(|p| p.symbol.clone())
            .collect()
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        let command = |program: &str, args: &[&str]| CheckCommand {
            name: "check".into(),
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: out.to_path_buf(),
            network: false,
            guard: Default::default(),
        };
        match self.0 {
            Mode::Grep => vec![command("/bin/sh", &["-c", "! grep -rn BROKEN ."])],
            Mode::Cargo => vec![command(
                env!("CARGO"),
                &[
                    "check",
                    "--offline",
                    "--message-format=json",
                    "--target-dir",
                    "target",
                ],
            )],
            Mode::Script(script) => vec![command("/bin/sh", &["-c", script])],
            Mode::Download(download, check) => vec![
                CheckCommand {
                    network: true,
                    ..command("/bin/sh", &["-c", download])
                },
                command("/bin/sh", &["-c", check]),
            ],
            Mode::Missing => vec![command("/nonexistent/checker", &[])],
            Mode::None => vec![],
        }
    }
    fn diagnostics(&self, output: &CommandOutput, _: &Plan) -> Vec<Diagnostic> {
        match self.0 {
            Mode::Grep | Mode::Script(_) | Mode::Download(..) => output
                .stdout
                .lines()
                .filter_map(|l| {
                    let (path, rest) = l.split_once(':')?;
                    let (line, text) = rest.split_once(':')?;
                    let mut d = diag(path, line.parse().ok()?);
                    if text.starts_with("warning") {
                        d.severity = Severity::Warning;
                        d.message = text.into();
                    }
                    Some(d)
                })
                .collect(),
            Mode::Cargo => output
                .stdout
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|v| v["reason"] == "compiler-message" && v["message"]["level"] == "error")
                .filter_map(|v| {
                    let span = v["message"]["spans"]
                        .as_array()?
                        .iter()
                        .find(|s| s["is_primary"] == true)?;
                    Some(diag(
                        span["file_name"].as_str()?,
                        span["line_start"].as_u64()? as u32,
                    ))
                })
                .collect(),
            _ => vec![],
        }
    }
}

/// Answers from a queue; the last answer repeats. `None` is "no LLM".
#[derive(Default)]
struct FakeLlm {
    answers: Mutex<VecDeque<(&'static str, Option<&'static str>)>>,
    calls: Mutex<Vec<(String, usize)>>,
}

impl FakeLlm {
    fn new(answers: &[(&'static str, Option<&'static str>)]) -> Self {
        Self {
            answers: Mutex::new(answers.iter().copied().collect()),
            calls: Mutex::default(),
        }
    }
    fn calls(&self, name: &str) -> usize {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|c| c.0.contains(name)).count()
    }
}

impl Llm for FakeLlm {
    fn complete(
        &self,
        hole: &Hole,
        errors: &[Diagnostic],
        cancel: &AtomicBool,
    ) -> Result<LlmAnswer, LlmError> {
        self.calls
            .lock()
            .unwrap()
            .push((hole.symbol.0.clone(), errors.len()));
        let mut answers = self.answers.lock().unwrap();
        let at = answers
            .iter()
            .position(|a| hole.symbol.0.contains(a.0))
            .expect("an answer for the hole");
        let more = answers
            .iter()
            .filter(|a| hole.symbol.0.contains(a.0))
            .count()
            > 1;
        let code = if more {
            answers.remove(at).unwrap().1
        } else {
            answers[at].1
        };
        match code {
            // The user presses Cancel while the model is working.
            Some("CANCEL") => {
                cancel.store(true, Ordering::Relaxed);
                Err(LlmError::Cancelled)
            }
            Some(code) => Ok(LlmAnswer {
                reply: LlmReply { code: code.into() },
                model: "fake-model".into(),
                cached: false,
            }),
            None => Err(LlmError::Unavailable("down".into())),
        }
    }
}

struct Store {
    dir: PathBuf,
    edited: BTreeSet<String>,
}

impl OutputStore for Store {
    fn read(&self, path: &str) -> Result<Option<String>, StoreError> {
        Ok(std::fs::read_to_string(self.dir.join(path)).ok())
    }
    fn write(&self, path: &str, content: &str) -> Result<(), StoreError> {
        if self.edited.contains(path) {
            return Err(StoreError::UserEdited(path.into()));
        }
        let target = self.dir.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).map_err(|source| StoreError::Io {
            path: path.into(),
            source,
        })
    }
}

// ---- builders ----

const LIB: &str = "src/lib.rs";

fn id(name: &str) -> SymbolId {
    SymbolId::new("A.cs", name, 1)
}

fn stub_of(name: &str) -> String {
    format!("pub fn {name}() -> u32 {{\n    todo!()\n}}\n")
}

fn rule_part(name: &str, body: &str) -> Part {
    Part::function(
        id(name),
        format!("pub fn {name}() -> u32 {{\n{body}\n}}\n"),
        stub_of(name),
    )
}

fn hole_part(name: &str) -> Part {
    Part::function(id(name), stub_of(name), stub_of(name))
}

fn hole(name: &str, path: &str) -> Hole {
    Hole {
        symbol: id(name),
        source_path: "A.cs".into(),
        output_path: path.into(),
        language: "csharp".into(),
        source: String::new(),
        signature: format!("pub fn {name}() -> u32"),
        context: vec![],
        keep_names: vec![],
        rules: vec![],
        facts: Facts::default(),
        literals: Some(vec![]),
    }
}

/// A hole whose source has two statements, on lines 7 and 8, which show the
/// numbers 1 and 2.
fn counted(name: &str) -> Hole {
    let statement = |line, number: &str| Statement {
        line,
        text: "x".into(),
        needs: vec![Need {
            shows: Shows::Number,
            what: format!("the number {number}"),
            any_of: vec![number.into()],
            firm: true,
        }],
        ..Statement::default()
    };
    Hole {
        facts: Facts {
            statements: vec![statement(7, "1"), statement(8, "2")],
            known: true,
            ..Facts::default()
        },
        ..hole(name, LIB)
    }
}

fn rule_fn(name: &str, path: &str) -> FunctionResult {
    FunctionResult {
        status: Status::Converted,
        ..FunctionResult::stubbed(id(name), "A.cs", path)
    }
}

fn hole_fn(name: &str, path: &str) -> FunctionResult {
    FunctionResult::stubbed(id(name), "A.cs", path)
}

fn lib(parts: Vec<Part>) -> Vec<OutputFile> {
    vec![OutputFile {
        path: LIB.into(),
        parts,
    }]
}

struct Run {
    dir: tempfile::TempDir,
    edited: BTreeSet<String>,
    timeout: Duration,
    cancel: bool,
    names: Vec<NameEntry>,
}

impl Run {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            edited: BTreeSet::new(),
            timeout: Duration::from_secs(300),
            cancel: false,
            names: vec![],
        }
    }

    fn try_go(
        &self,
        mode: Mode,
        llm: Option<&FakeLlm>,
        files: Vec<OutputFile>,
        holes: &[Hole],
        functions: Vec<FunctionResult>,
    ) -> Result<Verified, VerifyError> {
        let store = Store {
            dir: self.dir.path().into(),
            edited: self.edited.clone(),
        };
        let plan = Plan {
            options: Options {
                name: "x".into(),
                llm: true,
            },
            files: vec![],
            names: NameMap {
                entries: self.names.clone(),
            },
            batches: vec![],
        };
        let input = Verify {
            converter: &Fake(mode),
            llm: llm.map(|l| l as &dyn Llm),
            store: &store,
            plan: &plan,
            out: self.dir.path(),
            timeout: self.timeout,
            cancel: &AtomicBool::new(self.cancel),
        };
        verify(&input, files, holes, functions)
    }

    fn go(
        &self,
        mode: Mode,
        llm: Option<&FakeLlm>,
        files: Vec<OutputFile>,
        holes: &[Hole],
        functions: Vec<FunctionResult>,
    ) -> Verified {
        self.try_go(mode, llm, files, holes, functions).unwrap()
    }

    fn untouched(&self) -> bool {
        std::fs::read_dir(self.dir.path()).unwrap().next().is_none()
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(path)).unwrap()
    }
}

fn result<'a>(v: &'a Verified, name: &str) -> &'a FunctionResult {
    v.functions.iter().find(|f| f.symbol == id(name)).unwrap()
}

fn assert_stubbed(v: &Verified, name: &str) {
    let f = result(v, name);
    assert_eq!(f.status, Status::Manual, "{name}");
    assert_eq!(f.llm_model, None, "{name}");
    assert!(!f.is_green(), "{name}");
}

// ---- the done criterion: a real broken cargo project ----

#[test]
fn a_broken_cargo_project_ends_with_the_right_stub_and_builds() {
    let run = Run::new();
    let manifest =
        "[package]\nname = \"broken\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n";
    let mut files = lib(vec![
        hole_part("filled"),
        rule_part("wrong", "    let x: u32 = \"text\";\n    x"),
        rule_part("fine", "    7"),
    ]);
    files.push(OutputFile::text("Cargo.toml", manifest));
    // The patch is much longer than the stub, so every later line moves.
    let llm = FakeLlm::new(&[(
        "filled",
        Some("let a = 1;\nlet b = 2;\nlet c = 3;\na + b + c"),
    )]);

    let v = run.go(
        Mode::Cargo,
        Some(&llm),
        files,
        &[hole("filled", LIB)],
        vec![
            hole_fn("filled", LIB),
            rule_fn("wrong", LIB),
            rule_fn("fine", LIB),
        ],
    );

    assert_eq!(v.check, Check::Passed, "{:?}", v.diagnostics);
    assert!(!v.failed());
    assert_stubbed(&v, "wrong");
    assert!(result(&v, "fine").is_green());
    let filled = result(&v, "filled");
    assert_eq!(filled.status, Status::NeedsReview);
    assert!(filled.checked);
    assert_eq!(filled.llm_model.as_deref(), Some("fake-model"));
    assert!(run.read(LIB).contains(&stub_of("wrong")));
    assert!(run.read(LIB).contains("a + b + c"));
    assert_eq!(run.read(LIB), v.files[0].render().text);
    assert!(
        v.diagnostics
            .iter()
            .any(|d| d.symbol == Some(id("wrong")) && d.message.contains("stubbed"))
    );
}

// ---- caps ----

#[test]
fn a_function_gets_two_retries_then_the_stub() {
    let run = Run::new();
    let llm = FakeLlm::new(&[
        ("f", Some("BROKEN 1")),
        ("f", Some("BROKEN 2")),
        ("f", Some("BROKEN 3")),
        ("f", Some("fixed")),
    ]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(llm.calls("f"), 3);
    assert_eq!(v.check, Check::Passed);
    assert_stubbed(&v, "f");
    assert_eq!(v.rounds, 4);
    // The retries were told what was wrong.
    assert!(llm.calls.lock().unwrap()[1].1 > 0);
}

#[test]
fn rejected_replies_count_as_retries() {
    let run = Run::new();
    let llm = FakeLlm::new(&[("f", Some("unsafe"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(llm.calls("f"), 3);
    assert_stubbed(&v, "f");
    assert!(
        v.diagnostics
            .iter()
            .any(|d| d.message.contains("no unsafe"))
    );
}

#[test]
fn no_placeholder_reaches_the_output_whatever_the_converter_accepted() {
    for code in ["\"Bearer __SECRET_1__\".len()", "// __secret_2__\n1"] {
        let run = Run::new();
        let llm = FakeLlm::new(&[("f", Some(code))]);
        let v = run.go(
            Mode::Grep,
            Some(&llm),
            lib(vec![hole_part("f")]),
            &[hole("f", LIB)],
            vec![hole_fn("f", LIB)],
        );
        assert_stubbed(&v, "f");
        let text = std::fs::read_to_string(run.dir.path().join(LIB)).unwrap();
        assert!(!text.to_uppercase().contains("__SECRET_"), "{text}");
    }
}

#[test]
fn a_successful_retry_is_needs_review() {
    let run = Run::new();
    let llm = FakeLlm::new(&[("f", Some("BROKEN")), ("f", Some("1"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    let f = result(&v, "f");
    assert_eq!((f.status, f.checked), (Status::NeedsReview, true));
    assert!(!f.is_green());
}

#[test]
fn errors_move_with_the_text_between_rounds() {
    let run = Run::new();
    // Round 1 blames `a`; its retry grows by many lines, so `b` moves.
    let llm = FakeLlm::new(&[("a", Some("BROKEN")), ("a", Some("1\n\n\n\n\n\n\n"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![
            hole_part("a"),
            rule_part("b", "BROKEN"),
            rule_part("c", "3"),
        ]),
        &[hole("a", LIB)],
        vec![hole_fn("a", LIB), rule_fn("b", LIB), rule_fn("c", LIB)],
    );
    assert_eq!(v.check, Check::Passed);
    assert_eq!(result(&v, "a").status, Status::NeedsReview);
    assert_stubbed(&v, "b");
    assert!(result(&v, "c").is_green());
}

#[test]
fn a_function_that_would_stop_half_way_is_stubbed_with_the_part_it_needs() {
    let run = Run::new();
    let id = |name: &str| rule_fn(name, LIB).symbol.0;
    let after = format!("1 /* AFTER {} */", id("b"));
    let after_that = format!("2 /* AFTER {} */", id("a"));
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![
            rule_part("a", &after),
            rule_part("b", "BROKEN"),
            rule_part("c", &after_that),
            rule_part("d", "3"),
        ]),
        &[],
        vec![
            rule_fn("a", LIB),
            rule_fn("b", LIB),
            rule_fn("c", LIB),
            rule_fn("d", LIB),
        ],
    );
    assert_eq!(v.check, Check::Passed);
    assert_stubbed(&v, "a");
    assert_stubbed(&v, "b");
    assert_stubbed(&v, "c");
    assert!(result(&v, "d").is_green());
}

#[test]
fn a_part_that_ignores_who_calls_is_stubbed_with_that_reason() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![rule_part("a", "1 /* IGNORES_CALLER */")]),
        &[],
        vec![rule_fn("a", LIB)],
    );
    assert_stubbed(&v, "a");
    let said = format!("{:?}", v.diagnostics);
    assert!(said.contains("it reads who calls"), "{said}");
    assert!(!said.contains("it writes and then"), "{said}");
}

#[test]
fn code_put_in_by_the_second_look_is_checked_for_half_way_too() {
    let run = Run::new();
    let second = format!("1 + 2 /* AFTER {} */", rule_fn("b", LIB).symbol.0);
    let second: &'static str = second.leak();
    // The first reply leaves a number out; the second has it and calls a stub.
    let llm = FakeLlm::new(&[("f", Some("1")), ("f", Some(second))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f"), rule_part("b", "BROKEN")]),
        &[counted("f")],
        vec![hole_fn("f", LIB), rule_fn("b", LIB)],
    );
    assert_eq!(llm.calls("f"), 2);
    assert_eq!(v.check, Check::Passed);
    assert_stubbed(&v, "b");
    assert_stubbed(&v, "f");
    assert!(!run.read(LIB).contains("AFTER"), "{}", run.read(LIB));
}

// ---- the loop always ends ----

#[test]
fn an_error_that_maps_to_no_function_is_reported_as_failed() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![Part::fixed("BROKEN"), rule_part("f", "1")]),
        &[],
        vec![rule_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Failed);
    assert!(v.failed());
    let f = result(&v, "f");
    assert_eq!((f.status, f.checked), (Status::Converted, false));
    assert!(run.read(LIB).contains("    1") || run.read(LIB).contains("\n1\n"));
    assert!(v.diagnostics.iter().any(|d| d.message == "broken"));
}

#[test]
fn an_error_elsewhere_drops_the_llm_code_as_a_last_resort() {
    let run = Run::new();
    // The reply breaks a line outside every function: a second file that only
    // fails while the patch is there.
    let script = "if grep -q culprit src/lib.rs; then echo ./src/other.rs:1:x; exit 1; fi";
    let llm = FakeLlm::new(&[("f", Some("culprit"))]);
    let mut files = lib(vec![hole_part("f")]);
    files.push(OutputFile::text("src/other.rs", "x\n"));
    let v = run.go(
        Mode::Script(script),
        Some(&llm),
        files,
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Passed);
    assert_stubbed(&v, "f");
}

#[test]
fn a_stub_that_does_not_compile_is_taken_out() {
    let run = Run::new();
    let bad = Part::function(id("f"), "BROKEN body\n", "BROKEN stub\n");
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![bad]),
        &[],
        vec![rule_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Passed);
    assert_stubbed(&v, "f");
    assert_eq!(v.rounds, 3);
    assert!(run.read(LIB).starts_with("// not converted"));
    let fault = |d: &Diagnostic| {
        d.severity == Severity::Manual
            && d.message.contains("converter fault")
            && d.message.contains("broken")
    };
    assert!(v.diagnostics.iter().any(fault));
}

// ---- stand-ins for items that are no functions ----

fn item_part(name: &str, text: &str, stand_in: &str, with: &[&str]) -> Part {
    Part::item(
        id(name),
        text,
        stand_in,
        Item {
            name: format!("struct {name}"),
            source_path: "A.cs".into(),
            line: 7,
            with: with.iter().map(|n| id(n)).collect(),
        },
    )
}

#[test]
fn a_broken_item_gets_a_stand_in_and_takes_what_depends_on_it() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![
            item_part("T", "BROKEN type\n", "stand-in T\n", &["impl", "m", "end"]),
            item_part("impl", "impl T {\n", "// gone\n", &[]),
            rule_part("m", "1"),
            item_part("end", "}\n", "// gone\n", &[]),
            rule_part("f", "2"),
        ]),
        &[],
        vec![rule_fn("m", LIB), rule_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Passed);
    let text = run.read(LIB);
    assert!(text.starts_with("stand-in T\n// not converted"), "{text}");
    assert!(
        !text.contains("impl T") && !text.contains("\n}\n// not"),
        "{text}"
    );
    assert_stubbed(&v, "m");
    assert_eq!(result(&v, "f").status, Status::Converted);
    let named = v
        .diagnostics
        .iter()
        .find(|d| d.message.contains("struct T"))
        .unwrap();
    assert_eq!(named.severity, Severity::Manual);
    assert!(
        named.message.contains("converter fault"),
        "{}",
        named.message
    );
    let at = named.location.as_ref().unwrap();
    assert_eq!((at.path.as_str(), at.line), ("A.cs", 7));
}

#[test]
fn a_stand_in_that_does_not_compile_is_taken_out() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![item_part("T", "BROKEN one\n", "BROKEN two\n", &[])]),
        &[],
        vec![],
    );
    assert_eq!(v.check, Check::Passed);
    assert!(run.read(LIB).starts_with("// not converted"));
}

#[test]
fn what_cannot_be_replaced_is_named_and_the_run_fails() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![Part::fixed("BROKEN"), rule_part("f", "1")]),
        &[],
        vec![rule_fn("f", LIB)],
    );
    assert!(v.failed());
    let left = v
        .diagnostics
        .iter()
        .find(|d| d.message.contains("still does not build"))
        .unwrap();
    assert!(left.message.contains("src/lib.rs:1"), "{}", left.message);
    assert!(left.message.contains("converter"), "{}", left.message);
}

#[test]
fn the_stand_in_rounds_are_bounded() {
    let run = Run::new();
    // The check blames line 1 whatever is there, and each part is one line.
    let parts = (0..100)
        .map(|n| item_part(&format!("T{n}"), "x\n", "y\n", &[]))
        .collect();
    let script = "n=$(grep -c . src/lib.rs); l=$(grep -n x src/lib.rs | head -1 | cut -d: -f1); \
                  if [ -n \"$l\" ]; then echo ./src/lib.rs:$l:x; exit 1; fi";
    let v = run.go(Mode::Script(script), None, lib(parts), &[], vec![]);
    assert!(v.failed());
    assert!(v.rounds <= 41, "{}", v.rounds);
}

#[test]
fn a_failure_with_no_location_changes_nothing() {
    let run = Run::new();
    let llm = FakeLlm::new(&[("f", Some("1"))]);
    let v = run.go(
        Mode::Script("echo 'could not download' >&2; exit 101"),
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Failed);
    assert_eq!(result(&v, "f").status, Status::NeedsReview);
    assert!(!result(&v, "f").checked);
    assert_eq!(v.rounds, 1);
    assert!(
        v.diagnostics
            .iter()
            .any(|d| d.message.contains("could not download"))
    );
}

// ---- honest status ----

#[test]
fn a_check_that_cannot_run_is_not_checked() {
    for mode in [Mode::Missing, Mode::None] {
        let run = Run::new();
        let v = run.go(
            mode,
            None,
            lib(vec![rule_part("f", "1")]),
            &[],
            vec![rule_fn("f", LIB)],
        );
        assert!(matches!(v.check, Check::NotRun(_)), "{:?}", v.check);
        assert!(!v.failed());
        assert!(!result(&v, "f").checked);
        assert!(!result(&v, "f").is_green());
    }
}

#[test]
fn a_check_that_times_out_is_not_checked() {
    let mut run = Run::new();
    run.timeout = Duration::from_millis(200);
    let v = run.go(
        Mode::Script("sleep 30"),
        None,
        lib(vec![rule_part("f", "1")]),
        &[],
        vec![rule_fn("f", LIB)],
    );
    assert!(matches!(v.check, Check::NotRun(_)), "{:?}", v.check);
    assert!(!result(&v, "f").checked);
}

#[test]
fn without_an_llm_holes_stay_manual_stubs() {
    for llm in [None, Some(FakeLlm::new(&[("", None)]))] {
        let run = Run::new();
        let v = run.go(
            Mode::Grep,
            llm.as_ref(),
            lib(vec![hole_part("a"), hole_part("b")]),
            &[hole("a", LIB), hole("b", LIB)],
            vec![hole_fn("a", LIB), hole_fn("b", LIB)],
        );
        assert_eq!(v.check, Check::Passed);
        assert_stubbed(&v, "a");
        assert_stubbed(&v, "b");
        // A dead LLM is asked once, not once per function.
        if let Some(llm) = &llm {
            assert_eq!(llm.calls.lock().unwrap().len(), 1);
        }
    }
}

#[test]
fn a_cancelled_run_calls_no_llm_and_is_not_checked() {
    let mut run = Run::new();
    run.cancel = true;
    let llm = FakeLlm::new(&[("f", Some("1"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(v.check, Check::Cancelled);
    assert_eq!((llm.calls("f"), v.rounds), (0, 0));
    assert_stubbed(&v, "f");
    assert!(!result(&v, "f").checked);
}

#[test]
fn a_cancel_during_an_llm_call_ends_the_run_without_a_complaint() {
    let llm = FakeLlm::new(&[("f", Some("CANCEL")), ("g", Some("1"))]);
    let v = Run::new().go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f"), hole_part("g")]),
        &[hole("f", LIB), hole("g", LIB)],
        vec![hole_fn("f", LIB), hole_fn("g", LIB)],
    );
    assert_eq!(v.check, Check::Cancelled);
    assert_eq!((llm.calls("f"), llm.calls("g"), v.rounds), (1, 0, 0));
    assert_stubbed(&v, "f");
    assert!(!v.diagnostics.iter().any(|d| d.message == "cancelled"));
}

// ---- user edits ----

#[test]
fn a_file_the_user_edited_is_left_alone_and_reported() {
    let mut run = Run::new();
    std::fs::create_dir_all(run.dir.path().join("src")).unwrap();
    std::fs::write(run.dir.path().join(LIB), "mine BROKEN\n").unwrap();
    run.edited.insert(LIB.into());
    let llm = FakeLlm::new(&[("f", Some("1"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!(run.read(LIB), "mine BROKEN\n");
    assert_eq!(v.kept, [LIB.to_string()]);
    assert_stubbed(&v, "f");
    assert_eq!(llm.calls("f"), 0);
    assert_eq!(v.check, Check::Failed);
    assert!(!result(&v, "f").checked);
    assert!(
        v.diagnostics
            .iter()
            .any(|d| d.message.contains("edited by hand"))
    );
}

// ---- the review of row 2706 ----

fn file(path: &str, parts: Vec<Part>) -> OutputFile {
    OutputFile {
        path: path.into(),
        parts,
    }
}

fn name_entry(source: &str, output: &str, rule: &str) -> NameEntry {
    NameEntry {
        source_path: source.into(),
        symbol: None,
        source_name: "User".into(),
        kind: SymbolKind::File,
        output_path: output.into(),
        output_module: vec![],
        output_name: "User".into(),
        rule: Code::new(rule),
        reason: None,
    }
}

/// Findings 1 and 5.
#[test]
fn two_files_with_one_path_are_refused_before_anything_is_written() {
    for second in ["src/User.rs", "src/user.rs"] {
        let mut run = Run::new();
        run.names = vec![
            name_entry("A/User.cs", "src/User.rs", "BE-R001"),
            name_entry("B/user.cs", second, "BE-R001"),
        ];
        let error = run
            .try_go(
                Mode::Grep,
                None,
                vec![
                    file("src/User.rs", vec![rule_part("first", "1")]),
                    file(second, vec![rule_part("second", "2")]),
                ],
                &[],
                vec![rule_fn("first", "src/User.rs"), rule_fn("second", second)],
            )
            .unwrap_err();
        assert!(matches!(error, VerifyError::DuplicatePath { .. }));
        let text = error.to_string();
        assert!(
            text.contains("A/User.cs") && text.contains("B/user.cs"),
            "{text}"
        );
        assert!(!text.contains("edited"), "{text}");
        assert!(run.untouched());
    }
}

/// Findings 3 and 8: get and set under one id, in one file or in two.
#[test]
fn a_symbol_with_two_parts_is_refused_before_anything_is_written() {
    let one = vec![file(
        "a.rs",
        vec![rule_part("x", "1"), rule_part("x", "BROKEN")],
    )];
    let two = vec![
        file("a.rs", vec![rule_part("x", "1")]),
        file("b.rs", vec![rule_part("x", "BROKEN")]),
    ];
    for files in [one, two] {
        let run = Run::new();
        let error = run
            .try_go(Mode::Grep, None, files, &[], vec![rule_fn("x", "a.rs")])
            .unwrap_err();
        assert!(matches!(error, VerifyError::DuplicatePart { .. }));
        assert!(error.to_string().contains("A.cs#x~1"), "{error}");
        assert!(run.untouched());
    }
}

/// Finding 4.
#[test]
fn a_function_without_a_part_is_manual_and_an_error() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![rule_part("first", "1")]),
        &[],
        vec![
            rule_fn("first", LIB),
            rule_fn("ghost", LIB),
            rule_fn("nowhere", "src/none.rs"),
        ],
    );
    assert!(result(&v, "first").is_green());
    for name in ["ghost", "nowhere"] {
        assert_stubbed(&v, name);
        assert!(!result(&v, name).checked, "{name}");
        assert!(
            v.diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error && d.symbol == Some(id(name)))
        );
    }
}

/// Finding 7: cancel takes the whole process group, not only the child.
#[test]
fn cancel_kills_the_grandchildren_too() {
    let cancel = AtomicBool::new(false);
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            cancel.store(true, Ordering::Relaxed);
        });
        sh(
            "/bin/sh -c 'sleep 60 & echo $!; wait' & wait",
            CHECK_TIMEOUT,
            &cancel,
        )
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!alive(&out.stdout), "grandchild {} survived", out.stdout);
}

/// Finding 13.
#[test]
fn a_compiler_warning_makes_its_function_needs_review() {
    // One function per warning, three lines each.
    let warnings = [
        (
            "a",
            "warning[unreachable_code]: unreachable expression",
            true,
        ),
        (
            "b",
            "warning[unused_must_use]: unused `Result` that must be used",
            true,
        ),
        (
            "c",
            "warning[unused_variables]: unused variable: `x`",
            false,
        ),
        ("d", "warning: function `d` is never used", false),
        (
            "e",
            "warning: variable `Id` should have a snake case name",
            false,
        ),
    ];
    let run = Run::new();
    let text: String = warnings
        .iter()
        .enumerate()
        .map(|(i, w)| format!("./src/lib.rs:{}:{}\n", i * 3 + 2, w.1))
        .collect();
    std::fs::write(run.dir.path().join("warnings.txt"), text).unwrap();
    let v = run.go(
        Mode::Script("cat warnings.txt"),
        None,
        lib(warnings.iter().map(|w| rule_part(w.0, "1")).collect()),
        &[],
        warnings.iter().map(|w| rule_fn(w.0, LIB)).collect(),
    );
    assert_eq!(v.check, Check::Passed);
    for (name, message, review) in warnings {
        let expected = if review {
            Status::NeedsReview
        } else {
            Status::Converted
        };
        assert_eq!(result(&v, name).status, expected, "{message}");
        assert!(
            v.diagnostics
                .iter()
                .any(|d| d.symbol == Some(id(name)) && d.message == message)
        );
    }
}

/// Finding 14.
#[test]
fn a_function_stubbed_after_a_failed_check_gets_the_x001_code() {
    for (rule, expected) in [("BE-R001", "BE-X001"), ("NG-W001", "NG-X001")] {
        let mut run = Run::new();
        run.names = vec![name_entry("A.cs", LIB, rule)];
        let v = run.go(
            Mode::Grep,
            None,
            lib(vec![rule_part("f", "BROKEN"), hole_part("h")]),
            &[hole("h", LIB)],
            vec![rule_fn("f", LIB), hole_fn("h", LIB)],
        );
        assert_eq!(result(&v, "f").codes, [Code::new(expected)]);
        assert!(result(&v, "h").codes.is_empty(), "never failed a check");
        assert!(
            v.diagnostics
                .iter()
                .any(|d| { d.symbol == Some(id("f")) && d.code == Some(Code::new(expected)) })
        );
    }
}

#[test]
fn check_outcome_and_llm_calls_are_counted_for_the_report() {
    let run = Run::new();
    let llm = FakeLlm::new(&[("f", Some("BROKEN")), ("f", Some("1"))]);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[hole("f", LIB)],
        vec![hole_fn("f", LIB)],
    );
    assert_eq!((v.llm_calls, v.llm_cached), (2, 0));
    assert_eq!(v.check.outcome(), CheckOutcome::Passed);
    assert_eq!(v.check.reason(), None);
    assert_eq!(Check::NotRun("no tool".into()).reason(), Some("no tool"));
}

// ---- running a command ----

fn sh(script: &str, timeout: Duration, cancel: &AtomicBool) -> CommandOutput {
    let command = CheckCommand {
        name: "t".into(),
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        cwd: std::env::temp_dir(),
        network: false,
        guard: Default::default(),
    };
    run_command(&command, timeout, cancel).unwrap()
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Row 2713 review, F2: compile-time code of an output project could read any
/// variable of the converter process.
#[test]
fn a_check_command_does_not_inherit_the_environment() {
    const MARKER: &str = "CONV_TEST_MARKER";
    const NAME: &str = "a_check_command_does_not_inherit_the_environment";
    if std::env::var_os(MARKER).is_none() {
        // Setting a variable in this process would need `unsafe`.
        let inner = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env(MARKER, "secret")
            .env("CARGO_TARGET_DIR", "/shared")
            .env("HTTPS_PROXY", "http://user:password@127.0.0.1:9")
            .env("CARGO_HOME", "planted-home")
            .env(
                "PATH",
                format!(
                    ".::{}:/usr/bin:/bin",
                    std::env::temp_dir().join("tools").display()
                ),
            )
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&inner.stdout);
        assert!(
            inner.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let out = sh("/usr/bin/env", CHECK_TIMEOUT, &AtomicBool::new(false));
    // A folder below the working folder, or relative to it, holds no tools.
    let path = out.stdout.lines().find(|l| l.starts_with("PATH="));
    assert_eq!(path, Some("PATH=/usr/bin:/bin"));
    for name in [
        MARKER,
        "CARGO_TARGET_DIR",
        "CARGO_MANIFEST_DIR",
        "CARGO_HOME",
        "PROXY",
    ] {
        assert!(!out.stdout.contains(name), "{name} reached the child");
    }
    for name in ["PATH=", "HOME="] {
        assert!(
            out.stdout.lines().any(|line| line.starts_with(name)),
            "{name}"
        );
    }
}

/// Row 2766 retest, F2: a proxy may carry a password.
#[test]
fn only_a_download_gets_the_proxy_settings() {
    const NAME: &str = "only_a_download_gets_the_proxy_settings";
    const PROXY: &str = "http://user:password@127.0.0.1:9";
    if std::env::var("HTTPS_PROXY").as_deref() != Ok(PROXY) {
        let inner = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env("HTTPS_PROXY", PROXY)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&inner.stdout);
        assert!(
            inner.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    for network in [false, true] {
        let command = CheckCommand {
            name: "env".into(),
            program: "/usr/bin/env".into(),
            args: vec![],
            cwd: std::env::temp_dir(),
            network,
            guard: Default::default(),
        };
        let out = run_command(&command, CHECK_TIMEOUT, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.stdout.contains(PROXY), network, "network: {network}");
    }
}

#[test]
fn a_failed_download_still_lets_the_check_try() {
    let offline = "echo no network >&2; exit 1";
    for (check, expected) in [
        ("true", Check::Passed),
        // It names a line: the project is at fault.
        ("echo src/lib.rs:2:broken; exit 1", Check::Failed),
        // It names none: most likely what the download did not bring.
        (
            "exit 1",
            Check::NotRun("check failed (exit 1): no network".into()),
        ),
    ] {
        let run = Run::new();
        let v = run.go(
            Mode::Download(offline, check),
            None,
            lib(vec![rule_part("f", "1")]),
            &[],
            vec![rule_fn("f", LIB)],
        );
        assert_eq!(v.check, expected, "{check}");
    }
}

#[test]
fn arguments_are_passed_as_a_list_without_a_shell() {
    let command = CheckCommand {
        name: "echo".into(),
        program: "/bin/echo".into(),
        args: vec!["a b".into(), "$HOME; ls".into()],
        cwd: std::env::temp_dir(),
        network: false,
        guard: Default::default(),
    };
    let out = run_command(&command, CHECK_TIMEOUT, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.stdout, "a b $HOME; ls\n");
    assert_eq!(out.exit_code, Some(0));
}

#[test]
fn much_output_on_both_streams_does_not_hang() {
    let out = sh(
        "head -c 3000000 /dev/zero >&2; head -c 3000000 /dev/zero",
        Duration::from_secs(60),
        &AtomicBool::new(false),
    );
    assert!(out.success());
    assert_eq!((out.stdout.len(), out.stderr.len()), (3000000, 3000000));
}

#[test]
fn a_timeout_kills_the_process_and_its_children() {
    let start = Instant::now();
    let out = sh(
        "sleep 60 & echo $!; wait",
        Duration::from_millis(500),
        &AtomicBool::new(false),
    );
    assert!(out.timed_out);
    assert_eq!(out.exit_code, None);
    assert!(start.elapsed() < Duration::from_secs(20));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!alive(&out.stdout), "child {} survived", out.stdout);
}

#[test]
fn a_child_left_behind_does_not_hang_the_run() {
    let start = Instant::now();
    let out = sh("sleep 60 & echo $!", CHECK_TIMEOUT, &AtomicBool::new(false));
    assert!(out.success());
    assert!(start.elapsed() < Duration::from_secs(20));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!alive(&out.stdout), "child {} survived", out.stdout);
}

#[test]
fn cancel_stops_a_running_command() {
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            cancel.store(true, Ordering::Relaxed);
        });
        sh("sleep 60", CHECK_TIMEOUT, &cancel)
    });
    assert_eq!(out.exit_code, None);
    assert!(!out.timed_out);
    assert!(start.elapsed() < Duration::from_secs(20));
}

// ---- statements accounted for ----

const LEFT_OUT: &str = "1";
const COMPLETE: &str = "2 - 1";

fn reviewed(answers: &[(&'static str, Option<&'static str>)]) -> (Run, FakeLlm, Verified) {
    let run = Run::new();
    let llm = FakeLlm::new(answers);
    let v = run.go(
        Mode::Grep,
        Some(&llm),
        lib(vec![hole_part("f")]),
        &[counted("f")],
        vec![hole_fn("f", LIB)],
    );
    (run, llm, v)
}

#[test]
fn a_statement_left_out_is_asked_again_and_then_named() {
    let (_run, llm, v) = reviewed(&[("f", Some(LEFT_OUT))]);
    assert_eq!(llm.calls("f"), 2);
    // The second call says what was wrong.
    assert_eq!(llm.calls.lock().unwrap()[1].1, 1);
    let f = result(&v, "f");
    assert_eq!(f.status, Status::NeedsReview);
    let account = f.account.as_ref().unwrap();
    assert_eq!(account.by, WrittenBy::Model);
    assert!(!account.accounted());
    let named = "missing: statement 2 (source line 8): the number 2 is nowhere in the code";
    assert!(v.diagnostics.iter().any(|d| {
        d.symbol == Some(id("f")) && d.severity == Severity::Warning && d.message.contains(named)
    }));
}

#[test]
fn a_better_second_body_takes_the_place_of_the_first() {
    let (run, llm, v) = reviewed(&[("f", Some(LEFT_OUT)), ("f", Some(COMPLETE))]);
    assert_eq!(llm.calls("f"), 2);
    assert_eq!(v.check, Check::Passed);
    let account = result(&v, "f").account.clone().unwrap();
    // The first reply missed a statement; that is not the drift check.
    assert!(account.accounted() && !account.corrected);
    assert!(run.read(LIB).contains("\n2 - 1\n"));
}

#[test]
fn a_body_the_drift_check_flagged_and_a_retry_corrected_is_marked() {
    let drifts: &str = "2 - 1 + StatusCode::NOT_FOUND";
    let (_run, llm, v) = reviewed(&[("f", Some(drifts)), ("f", Some(COMPLETE))]);
    assert_eq!(llm.calls("f"), 2);
    let account = result(&v, "f").account.clone().unwrap();
    assert!(account.drift.is_empty() && account.corrected, "{account:?}");
}

#[test]
fn a_second_body_that_does_not_build_is_dropped() {
    let (run, _llm, v) = reviewed(&[("f", Some(LEFT_OUT)), ("f", Some("2 - 1 + BROKEN"))]);
    assert_eq!(v.check, Check::Passed);
    assert!(!run.read(LIB).contains("BROKEN"));
    let f = result(&v, "f");
    assert_eq!(f.status, Status::NeedsReview);
    assert!(f.checked && !f.account.as_ref().unwrap().accounted());
}

#[test]
fn a_clean_body_is_not_asked_twice() {
    let (_run, llm, v) = reviewed(&[("f", Some(COMPLETE))]);
    assert_eq!(llm.calls("f"), 1);
    assert!(result(&v, "f").account.as_ref().unwrap().accounted());
}

#[test]
fn a_function_that_names_a_replaced_type_is_needs_review() {
    let run = Run::new();
    let v = run.go(
        Mode::Grep,
        None,
        lib(vec![
            item_part("T", "BROKEN type\n", "stand-in T\n", &[]),
            rule_part("uses", "let x: T;\n// T in a comment"),
            rule_part("plain", "let tt = 1; // T"),
        ]),
        &[],
        vec![rule_fn("uses", LIB), rule_fn("plain", LIB)],
    );
    assert_eq!(v.check, Check::Passed);
    assert_eq!(result(&v, "uses").status, Status::NeedsReview);
    assert_eq!(result(&v, "plain").status, Status::Converted);
    let named =
        |d: &Diagnostic| d.symbol.as_ref() == Some(&id("uses")) && d.message.contains("struct T");
    assert!(v.diagnostics.iter().any(named), "{:?}", v.diagnostics);
}
