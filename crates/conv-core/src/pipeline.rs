//! One run (PLAN.md 3.4): scan, detect, index, plan, scaffold, convert, verify,
//! then `name-map.json`, `report.json`, `REPORT.md`, a commit and `state.json`.
//!
//! Every step is told through [`crate::progress`].
//!
//! With [`convert_drawing`] the project graph is written before the first
//! function and coloured with the results at the end.
//!
//! Holes are filled by [`verify`] only. At the end of every run the index is
//! compared with the results, so that no function can vanish, and every written
//! `.rs` file is looked up in the module tree, so that a file cargo never
//! compiled cannot look checked.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::convert::{Converter, Llm, LlmAnswer, LlmError, OutputStore, StoreError};
use crate::front;
use crate::fsio::{OpenError, OutputFolder, TOOL_DIR};
use crate::git::Repo;
use crate::graph_view::{self, Draw};
use crate::llm::hide_quoted;
use crate::model::{
    AccessDecision, Apart, CheckCommand, CheckOutcome, Code, CommandOutput, Detection, Diagnostic,
    Draft, FileIndex, FileResult, FunctionResult, Hole, LlmReply, Location, Options, Outcome,
    OutputFile, Patch, Plan, Project, Report, Severity, Sharing, Skipped, SourceFile, SourceState,
    State, Status, SymbolId, SymbolKind,
};
use crate::progress::{self, Event, ItemStatus, Recorder};
use crate::report;
use crate::scan::{ScanError, scan};
use crate::share::Values;
use crate::state::{self, StateError, TOOL_VERSION};
use crate::stop;
use crate::verify::{Check, Verified, Verify, VerifyError, verify};

pub const REPORT_MD: &str = "REPORT.md";

/// What stands in `REPORT.md` while a run over an earlier output is writing.
const UNFINISHED: &str = "# Not finished\n\nA new run over this folder has not finished. The files here may be part \
     old and part new: run the conversion again.\n";

/// What one conversion needs.
pub struct Request<'a> {
    pub converter: &'a dyn Converter,
    /// `None` leaves every hole as a stub. Make one per run.
    pub llm: Option<&'a dyn Llm>,
    pub source: &'a Path,
    pub out: &'a Path,
    /// Name of the output project.
    pub name: String,
    /// Per check command.
    pub timeout: Duration,
    pub cancel: &'a AtomicBool,
    /// Every step, for the person waiting; also written to `progress.jsonl`.
    pub progress: &'a (dyn Fn(&Event) + Sync),
}

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("{} is not a project this tool can convert", .0.display())]
    NotRecognised(PathBuf),
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("the run was stopped; the new output was not written")]
    Stopped,
    #[error("the converter stopped with an internal error while {0}")]
    Converter(&'static str),
    #[error(
        "{path} made from {from} would take the place of the project template but lacks \
         {}; nothing was written", .symbol.0
    )]
    LostInReplacement {
        path: String,
        from: String,
        symbol: SymbolId,
    },
    #[error("the written code was refused, so nothing was written: {0}")]
    Refused(String),
    #[error(transparent)]
    Verify(#[from] VerifyError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// What `scan` shows: nothing is written.
#[derive(Debug)]
pub struct Inventory {
    pub detection: Detection,
    pub types: usize,
    pub functions: usize,
    /// Source files left out.
    pub skipped: Vec<Skipped>,
    /// Everything else left out on purpose.
    pub excluded: Vec<Skipped>,
}

/// Scans, detects and counts.
pub fn inspect(converter: &dyn Converter, source: &Path) -> Result<Inventory, PipelineError> {
    let project = scan(source)?;
    let detection = detect(converter, &project)?;
    let (skipped, excluded) = left_out(&project, &detection);
    let (mut types, mut functions) = (0, 0);
    for file in sources(&project, &detection) {
        let Some(index) = guarded(|| converter.index(file)) else {
            continue;
        };
        for symbol in index.value.symbols {
            types += usize::from(matches!(
                symbol.kind,
                SymbolKind::Class | SymbolKind::Record | SymbolKind::Struct
            ));
            functions += usize::from(is_function(symbol.kind));
        }
    }
    Ok(Inventory {
        detection,
        types,
        functions,
        skipped,
        excluded,
    })
}

/// Converts, checks and reports. Once the output folder is open, a run that is
/// cancelled or cannot be checked still ends with a report.
pub fn convert(request: &Request<'_>) -> Result<Report, PipelineError> {
    run(request, None)
}

/// [`convert`], and the graph of the project beside the output. The run does
/// not wait for a reader, and a graph that fails stops nothing.
pub fn convert_drawing(request: &Request<'_>, draw: Draw<'_>) -> Result<Report, PipelineError> {
    run(request, Some(draw))
}

fn run(request: &Request<'_>, draw: Option<Draw<'_>>) -> Result<Report, PipelineError> {
    let progress = Recorder::new(request.progress);
    stop::armed(request.cancel, || {
        stop::catch(|| steps(request, draw, &progress))
    })
    .unwrap_or_else(|stop::Stopped| {
        progress.end(progress::CANCELLED, BTreeMap::new());
        Err(PipelineError::Stopped)
    })
}

fn steps(
    request: &Request<'_>,
    draw: Option<Draw<'_>>,
    progress: &Recorder<'_>,
) -> Result<Report, PipelineError> {
    let converter = request.converter;
    progress.emit("scan", |_| {});
    let project = scan(request.source)?;
    // Before the output folder exists, so that a refusal leaves nothing.
    let detection = detect(converter, &project)?;
    let folder = OutputFolder::open(&project.root, request.out)?;
    folder.keep_source_text_private()?;
    progress.attach(folder.root());
    let earlier = state::load(folder.root())?;

    let mut found = Vec::new();
    let mut indexes: Vec<(&SourceFile, FileIndex)> = Vec::new();
    let mut settings = guarded(|| converter.settings(&project))
        .ok_or(PipelineError::Converter("reading the project settings"))?;
    let unread: BTreeSet<&String> = settings.values().filter_map(|s| s.get("unread")).collect();
    for why in unread {
        found.push(Diagnostic::new(Severity::Info, why.clone()));
    }
    let read_outside: BTreeSet<String> = settings
        .values()
        .filter_map(|s| s.get("outside").cloned())
        .collect();
    let wanted = sources(&project, &detection).count();
    progress.emit("parse", |e| of(e, "file", 0, wanted));
    for (at, file) in sources(&project, &detection).enumerate() {
        stop::point();
        match guarded(|| converter.index(file)) {
            Some(outcome) => {
                found.extend(outcome.diagnostics);
                let mut index = outcome.value;
                index.settings = settings.remove(&file.path).unwrap_or_default();
                progress.language(&index.language);
                indexes.push((file, index));
            }
            None => found.push(broken(&file.path, "reading")),
        }
        progress.emit("parse", |e| {
            of(e, "file", at + 1, wanted);
            e.item = Some(file.path.clone());
        });
    }

    let mut graph = None;
    if let Some(draw) = draw {
        progress.emit("graph", |_| {});
        graph = guarded(|| draw(&project));
        match &graph {
            Some(graph) => {
                let (skipped, _) = left_out(&project, &detection);
                found.extend(graph_view::write(
                    &folder,
                    graph,
                    &skipped,
                    &BTreeMap::new(),
                ));
            }
            None => found.push(Diagnostic::new(
                Severity::Warning,
                "the project graph could not be made",
            )),
        }
    }

    let options = Options {
        name: request.name.clone(),
        llm: request.llm.is_some(),
    };
    let all: Vec<FileIndex> = indexes.iter().map(|(_, i)| i.clone()).collect();
    let functions = all.iter().flat_map(|i| &i.symbols);
    let mut functions = functions.filter(|s| is_function(s.kind)).count();
    progress.count("functions", functions);
    progress.emit("skeleton", |_| {});
    let planned = guarded(|| converter.plan(&all, &options))
        .ok_or(PipelineError::Converter("planning names"))?;
    found.extend(planned.diagnostics);
    let plan = planned.value;
    let scaffold = guarded(|| converter.scaffold(&plan))
        .ok_or(PipelineError::Converter("writing the project files"))?;

    let mut drafts = Vec::new();
    let ordered = in_batch_order(&indexes, &plan);
    let count = ordered.len();
    let mut has_code = 0;
    let mut not_needed = 0;
    // A route mapping answers 501 and a declaration has no body.
    let symbols_of = || all.iter().flat_map(|i| &i.symbols);
    let declared: BTreeSet<&SymbolId> = symbols_of()
        .filter(|s| s.modifiers.iter().any(|m| m == report::NO_BODY))
        .map(|s| &s.id)
        .collect();
    progress.count("declarations", declared.len());
    let mappings: BTreeSet<&SymbolId> = symbols_of()
        .filter(|s| s.kind == SymbolKind::Endpoint)
        .map(|s| &s.id)
        .collect();
    let listed: BTreeSet<&SymbolId> = symbols_of().map(|s| &s.id).collect();
    progress.emit("convert", |e| of(e, "file", 0, count));
    for (at, (file, index)) in ordered.into_iter().enumerate() {
        stop::point();
        let mut items = Vec::new();
        match guarded(|| converter.convert(file, index, &plan)) {
            Some(outcome) => {
                found.extend(outcome.diagnostics);
                let mut draft = outcome.value;
                for function in &mut draft.functions {
                    if declared.contains(&function.symbol) {
                        function.codes.push(Code::new(report::DECLARATION));
                    }
                }
                let stubs = stubbed(&draft.files);
                let holes: BTreeSet<&SymbolId> = draft.holes.iter().map(|h| &h.symbol).collect();
                for function in &draft.functions {
                    let symbol = &function.symbol;
                    // A class the rules made (one per `T` of a generic one) has
                    // functions no index lists; the total has them too.
                    functions += usize::from(!listed.contains(symbol));
                    if report::is_declaration(function) {
                    } else if function.status == Status::NotNeeded {
                        not_needed += 1;
                    } else if !(mappings.contains(symbol)
                        || function.status == Status::Manual && stubs.contains(symbol))
                    {
                        has_code += 1;
                    }
                    let waiting = request.llm.is_some() && holes.contains(symbol);
                    items.push(ItemStatus {
                        id: symbol.0.clone(),
                        status: if waiting {
                            "waiting".into()
                        } else {
                            report::state(function).into()
                        },
                    });
                }
                drafts.push((file.path.clone(), draft));
            }
            None => found.push(broken(&file.path, "converting")),
        }
        progress.count("functions", functions);
        progress.count("has_code", has_code);
        progress.count("not_needed", not_needed);
        progress.emit("convert", |e| {
            of(e, "file", at + 1, count);
            e.item = Some(file.path.clone());
            e.items = items;
        });
    }
    found.extend(scaffold.diagnostics);
    let routes: Vec<_> = drafts.iter().flat_map(|(_, d)| d.routes.clone()).collect();
    let outside: BTreeSet<String> = read_outside
        .iter()
        .flat_map(|v| v.lines())
        .map(str::to_owned)
        .collect();
    let Assembled {
        files,
        holes,
        functions,
    } = assemble(scaffold.value, drafts, &plan, &mut found)?;
    guarded(|| converter.vet(&files))
        .ok_or(PipelineError::Converter("checking the written code"))?
        .map_err(|why| PipelineError::Refused(hide_quoted(&why)))?;

    let mut unread = BTreeSet::new();
    let mut literals = Vec::new();
    for file in sources(&project, &detection) {
        stop::point();
        let (found, whole) = guarded(|| converter.literals(file)).unwrap_or_default();
        literals.extend(found);
        if !whole {
            unread.insert(file.path.clone());
        }
    }
    let values = Values::new(literals);

    let watch = Watch {
        converter,
        llm: request.llm,
        progress,
        holes: holes.len(),
        seen: Mutex::new(Seen {
            has_code,
            ..Seen::default()
        }),
    };
    if watch.llm.is_some() && !holes.is_empty() {
        progress.emit("convert", |e| {
            of(e, "function", 0, holes.len());
            e.provider = Some(PROVIDER.into());
        });
    }
    stop::point();
    // From here files are written: the check looks at Cancel itself, and the
    // run ends with a report that says so.
    stop::disarm();
    if folder.root().join(REPORT_MD).exists() {
        // The report of an earlier run must not stand beside a new, unfinished
        // output, also when this run is killed.
        match folder.write(REPORT_MD, UNFINISHED) {
            Ok(()) | Err(StoreError::UserEdited(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    let mut verified = verify(
        &Verify {
            converter: &watch,
            llm: watch.llm.map(|_| &watch as &dyn Llm),
            store: &folder,
            plan: &plan,
            out: folder.root(),
            timeout: request.timeout,
            cancel: request.cancel,
        },
        files,
        &holes,
        functions,
    )?;

    let model_down = watch
        .seen
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .down;
    progress.emit("report", |_| {});
    for d in &mut verified.diagnostics {
        d.message = values.scrub(&d.message);
    }
    for d in &mut found {
        d.message = values.scrub_secrets(&d.message);
    }

    let written: Vec<String> = verified
        .files
        .iter()
        .map(|f| f.path.clone())
        .filter(|p| !verified.kept.contains(p))
        .collect();
    let mut report = build_report(&Build {
        converter: converter.id(),
        project: &project,
        detection: &detection,
        plan: &plan,
        indexes: &all,
        converted: &found,
        verified: &verified,
        written: &written,
        compiled: &reachable(&folder)?,
    });
    (report.skipped, report.excluded) = left_out(&project, &detection);
    let mut reach = converter.reach(&verified.files, &verified.kept);
    for function in report.files.iter_mut().flat_map(|f| &mut f.functions) {
        let written = matches!(function.status, Status::Converted | Status::NeedsReview);
        if written && !report::is_declaration(function) {
            function.reach = reach.remove(&function.symbol);
        }
    }
    let mut routes = routes;
    converter.settle_routes(&plan, &verified.files, &verified.kept, &mut routes);
    for route in &mut routes {
        route.why = values.scrub_secrets(&route.why);
    }
    report.routes = routes;
    scrub(&mut report, &values);
    report.sharing = Some(sharing(
        converter,
        &values,
        &folder,
        &indexes,
        &verified.files,
        unread,
    )?);
    report.packages = guarded(|| converter.packages(&project))
        .ok_or(PipelineError::Converter("reading the packages"))?;
    report.read_outside = outside.into_iter().collect();
    report.apart = guarded(|| converter.apart(&project, &all)).ok_or(PipelineError::Converter(
        "telling the API code from the rest",
    ))?;
    if let Some(why) = model_down {
        report.diagnostics.push(Diagnostic::new(
            Severity::Warning,
            format!(
                "No local model answered, so some functions are stubs. Start Splash or Ollama \
                 and run again. ({})",
                values.scrub(&why)
            ),
        ));
    }

    for file in &report.files {
        progress.emit("report", |e| {
            e.items = file
                .functions
                .iter()
                .map(|f| ItemStatus {
                    id: f.symbol.0.clone(),
                    status: report::state(f).into(),
                })
                .collect();
        });
    }
    if let Some(graph) = &graph {
        let mut status = graph_view::statuses(folder.root());
        status.insert(graph_view::SAID.into(), report::counts(&report).sentence());
        for problem in graph_view::write(&folder, graph, &report.skipped, &status) {
            if !report.diagnostics.contains(&problem) {
                report.diagnostics.push(problem);
            }
        }
    }

    let name_map = format!("{TOOL_DIR}/name-map.json");
    let report_json = format!("{TOOL_DIR}/report.json");
    let names = serde_json::to_string_pretty(&plan.names).unwrap_or_default();
    let mut commit_paths = written;
    write_own(&folder, &name_map, &names, &mut report, &mut commit_paths)?;
    let front = front::decide(&report, request.source);
    write_reports(
        &folder,
        &report_json,
        &mut report,
        front.as_ref(),
        &mut commit_paths,
    )?;

    let paths: Vec<&str> = commit_paths.iter().map(String::as_str).collect();
    let message = format!("codeconverter: convert {}", one_line(&request.name));
    let commit = match Repo::open(folder.root()).and_then(|r| r.commit(&paths, &message)) {
        Ok(commit) => commit,
        Err(e) => {
            report.diagnostics.push(Diagnostic::new(
                Severity::Warning,
                format!("the output was not committed to git: {e}"),
            ));
            write_reports(
                &folder,
                &report_json,
                &mut report,
                front.as_ref(),
                &mut commit_paths,
            )?;
            None
        }
    };

    // A file this commit did not take keeps the commit of an earlier run.
    let committed: BTreeSet<&str> = commit_paths.iter().map(String::as_str).collect();
    let mut outputs = folder.outputs();
    for output in &mut outputs {
        let before = earlier
            .iter()
            .flat_map(|e| &e.outputs)
            .find(|o| o.path == output.path)
            .and_then(|o| o.commit.clone());
        output.commit = commit
            .clone()
            .filter(|_| committed.contains(output.path.as_str()))
            .or(before);
    }
    let sources = sources(&project, &detection)
        .map(|file| {
            let before = earlier
                .iter()
                .flat_map(|e| &e.sources)
                .find(|s| s.path == file.path)
                .and_then(|s| s.commit.clone());
            SourceState {
                path: file.path.clone(),
                hash: file.hash.clone(),
                status: report
                    .files
                    .iter()
                    .find(|f| f.path == file.path)
                    .map_or(Status::Manual, |f| f.status),
                commit: commit.clone().or(before),
            }
        })
        .collect();
    state::save(
        folder.root(),
        &State {
            tool_version: TOOL_VERSION.into(),
            converter: converter.id().into(),
            options,
            sources,
            outputs,
        },
    )?;

    let state = if report.check == Some(CheckOutcome::Cancelled) {
        progress::CANCELLED
    } else {
        progress::FINISHED
    };
    progress.end(state, measured(&report, &verified));
    Ok(report)
}

/// What `provider` says: the only kind of model so far.
const PROVIDER: &str = "local";

/// What the progress of the checks is made from.
#[derive(Default)]
struct Seen {
    /// Why a model did not answer, so the report can say it once.
    down: Option<String>,
    /// How often the checks started.
    checks: u32,
    /// Functions the model was asked about since the last check.
    asked: BTreeSet<SymbolId>,
    /// Functions whose stub the model has replaced.
    replaced: BTreeSet<SymbolId>,
    /// Functions with code after the rules.
    has_code: usize,
}

/// The converter and the model as [`verify`] sees them: each call is passed on
/// and told as progress.
struct Watch<'a> {
    converter: &'a dyn Converter,
    llm: Option<&'a dyn Llm>,
    progress: &'a Recorder<'a>,
    holes: usize,
    seen: Mutex<Seen>,
}

impl Watch<'_> {
    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A model call: the first pass converts, after a check it repairs.
    fn tell(&self, seen: &Seen, symbol: &SymbolId, done: usize, status: &str) {
        let first = seen.checks == 0;
        let stage = if first { "convert" } else { "repair" };
        self.progress.emit(stage, |e| {
            e.unit = Some("function".into());
            e.done = Some(done as u64);
            e.total = first.then_some(self.holes as u64);
            e.item = Some(short_name(symbol).into());
            e.provider = Some(PROVIDER.into());
            e.items = vec![ItemStatus {
                id: symbol.0.clone(),
                status: status.into(),
            }];
        });
    }
}

impl Llm for Watch<'_> {
    fn complete(
        &self,
        hole: &Hole,
        errors: &[Diagnostic],
        cancel: &AtomicBool,
    ) -> Result<LlmAnswer, LlmError> {
        let Some(llm) = self.llm else {
            return Err(LlmError::Unavailable("no model".into()));
        };
        {
            let mut seen = self.seen();
            if seen.asked.insert(hole.symbol.clone()) {
                self.tell(&seen, &hole.symbol, seen.asked.len() - 1, "working");
            }
        }
        let answer = llm.complete(hole, errors, cancel);
        if let Err(e @ (LlmError::Unavailable(_) | LlmError::Refused(_))) = &answer {
            self.seen().down.get_or_insert_with(|| e.to_string());
        }
        answer
    }
}

impl Converter for Watch<'_> {
    fn id(&self) -> &'static str {
        self.converter.id()
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        self.converter.detect(project)
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        self.converter.index(file)
    }
    fn settings(&self, project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
        self.converter.settings(project)
    }
    fn apart(&self, project: &Project, files: &[FileIndex]) -> Vec<Apart> {
        self.converter.apart(project, files)
    }
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        self.converter.plan(files, opts)
    }
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>> {
        self.converter.scaffold(plan)
    }
    fn convert(&self, file: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft> {
        self.converter.convert(file, index, plan)
    }
    fn vet(&self, files: &[OutputFile]) -> Result<(), String> {
        self.converter.vet(files)
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        let patch = self.converter.accept(hole, reply)?;
        let mut seen = self.seen();
        seen.replaced.insert(hole.symbol.clone());
        self.progress
            .count("has_code", seen.has_code + seen.replaced.len());
        self.tell(&seen, &hole.symbol, seen.asked.len(), "needs_review");
        Ok(patch)
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        let commands = self.converter.checks(out);
        let mut seen = self.seen();
        // A rejected last reply leaves its function counted as in hand.
        if seen.checks == 0 && seen.down.is_none() && !seen.asked.is_empty() {
            let done = seen.asked.len() as u64;
            self.progress.emit("convert", |e| {
                e.unit = Some("function".into());
                e.done = Some(done);
                e.total = Some(self.holes as u64);
                e.provider = Some(PROVIDER.into());
            });
        }
        seen.checks += 1;
        seen.asked.clear();
        self.progress.emit("check", |_| {});
        commands
    }
    fn diagnostics(&self, output: &CommandOutput, plan: &Plan) -> Vec<Diagnostic> {
        self.converter.diagnostics(output, plan)
    }
    fn halfway(&self, files: &[OutputFile], kept: &[String]) -> Vec<SymbolId> {
        self.converter.halfway(files, kept)
    }
    fn unread_caller(&self, files: &[OutputFile], kept: &[String]) -> Vec<SymbolId> {
        self.converter.unread_caller(files, kept)
    }
}

/// `Type.Name` of a symbol.
fn short_name(symbol: &SymbolId) -> &str {
    let name = symbol.0.rsplit_once('#').map_or(&*symbol.0, |(_, n)| n);
    name.rsplit_once('~').map_or(name, |(n, _)| n)
}

fn of(event: &mut Event, unit: &str, done: usize, total: usize) {
    event.unit = Some(unit.into());
    event.done = Some(done as u64);
    event.total = Some(total as u64);
}

/// The functions whose text is their stub. One that the report calls converted
/// has nothing more to write (a declaration, say) and is no stub.
fn stubbed(files: &[OutputFile]) -> BTreeSet<SymbolId> {
    let parts = files.iter().flat_map(|f| &f.parts);
    parts
        .filter(|p| p.stub.as_ref() == Some(&p.text))
        .filter_map(|p| p.symbol.clone())
        .collect()
}

/// The counts at the end of a run: those of the report, then the rungs of the
/// ladder that were measured. A rung nobody measured is left out.
fn measured(report: &Report, verified: &Verified) -> BTreeMap<String, u64> {
    let counts = report::counts(report);
    let stubs = stubbed(&verified.files);
    let written: BTreeSet<&SymbolId> = verified
        .files
        .iter()
        .filter(|f| !verified.kept.contains(&f.path))
        .flat_map(symbols)
        .collect();
    let (mut has_code, mut builds, mut stub) = (0, 0, 0);
    let functions = report.files.iter().flat_map(|f| &f.functions);
    for function in functions.clone() {
        if function.status == Status::NotNeeded || report::is_declaration(function) {
            continue;
        }
        if function.status == Status::Manual && stubs.contains(&function.symbol) {
            stub += 1;
        } else if written.contains(&function.symbol) {
            has_code += 1;
            builds += usize::from(function.checked);
        }
    }
    let mut all = vec![
        ("functions", functions.count()),
        ("converted", counts.converted),
        ("needs_review", counts.needs_review),
        ("manual", counts.manual),
        ("not_needed", counts.not_needed),
        ("not_checked", counts.not_checked),
        ("stops", counts.stops),
        ("untold", counts.untold),
        ("has_code", has_code),
        ("stubbed", stub),
        ("declarations", counts.declarations),
        ("routes", report::routes_found(report)),
    ];
    if matches!(
        report.check,
        Some(CheckOutcome::Passed | CheckOutcome::Failed)
    ) {
        let passed = report.check == Some(CheckOutcome::Passed);
        all.push(("builds", builds));
        all.push(("project_builds", usize::from(passed)));
    }
    all.into_iter()
        .map(|(name, value)| (name.to_owned(), value as u64))
        .collect()
}

/// `None` if the converter panicked: one bad file is one red row.
fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    // A stop is not an error of the converter: it goes on up.
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => Some(done),
        Err(panic) if panic.is::<stop::Stopped>() => resume_unwind(panic),
        Err(_) => None,
    }
}

fn broken(path: &str, doing: &str) -> Diagnostic {
    let mut d = Diagnostic::new(
        Severity::Error,
        format!("the converter stopped with an internal error while {doing} this file"),
    );
    d.location = Some(Location {
        path: path.into(),
        line: 1,
        column: 1,
    });
    d
}

pub(crate) fn detect(
    converter: &dyn Converter,
    project: &Project,
) -> Result<Detection, PipelineError> {
    guarded(|| converter.detect(project))
        .ok_or(PipelineError::Converter("looking at the project"))?
        .ok_or_else(|| PipelineError::NotRecognised(project.root.clone()))
}

fn sources<'a>(
    project: &'a Project,
    detection: &'a Detection,
) -> impl Iterator<Item = &'a SourceFile> {
    let wanted: BTreeSet<&str> = detection.sources.iter().map(String::as_str).collect();
    project
        .files
        .iter()
        .filter(move |f| wanted.contains(f.path.as_str()))
}

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, extension) = name.rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

/// Splits what was not converted into source that is missing from the output
/// and everything else.
pub(crate) fn left_out(project: &Project, detection: &Detection) -> (Vec<Skipped>, Vec<Skipped>) {
    let listed: BTreeSet<&str> = detection
        .sources
        .iter()
        .map(String::as_str)
        .chain(detection.skipped.iter().map(|s| s.path.as_str()))
        .collect();
    let languages: BTreeSet<String> = listed.iter().copied().filter_map(extension).collect();
    let is_source = |path: &str| extension(path).is_some_and(|e| languages.contains(&e));

    let mut skipped = detection.skipped.clone();
    let mut excluded = Vec::new();
    for entry in &project.skipped {
        let lost = if entry.path.ends_with('/') {
            !entry.is_excluded_folder()
        } else {
            // `?` is an entry that could not be read; a link without an
            // extension may be a folder of source.
            is_source(&entry.path)
                || entry.path.ends_with('?')
                || (entry.reason.starts_with("symbolic link") && extension(&entry.path).is_none())
        };
        if lost {
            skipped.push(entry.clone());
        } else {
            excluded.push(entry.clone());
        }
    }
    for file in &project.files {
        if listed.contains(file.path.as_str()) {
            continue;
        }
        let (list, reason) = if is_source(&file.path) {
            (&mut skipped, "not part of the project that was converted")
        } else {
            (&mut excluded, "not source code")
        };
        list.push(Skipped {
            path: file.path.clone(),
            reason: reason.into(),
        });
    }
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    skipped.dedup_by(|a, b| a.path == b.path);
    excluded.sort_by(|a, b| a.path.cmp(&b.path));
    (skipped, excluded)
}

/// The files in the order of the plan; any it does not name come last.
fn in_batch_order<'a>(
    indexes: &'a [(&'a SourceFile, FileIndex)],
    plan: &Plan,
) -> Vec<(&'a SourceFile, &'a FileIndex)> {
    let mut left: BTreeMap<&str, (&SourceFile, &FileIndex)> = indexes
        .iter()
        .map(|(file, index)| (file.path.as_str(), (*file, index)))
        .collect();
    let mut ordered: Vec<_> = plan
        .batches
        .iter()
        .flatten()
        .filter_map(|path| left.remove(path.as_str()))
        .collect();
    ordered.extend(left.into_values());
    ordered
}

/// What [`verify`] is given.
struct Assembled {
    files: Vec<OutputFile>,
    holes: Vec<Hole>,
    functions: Vec<FunctionResult>,
}

/// Scaffold and drafts as one list. A draft file with the path of a scaffold
/// file takes its place completely, and says so; it must have every symbol the
/// scaffold file had. Two drafts with one path stay two, which `verify`
/// refuses, ignoring case. A source file that got no output file (its conversion
/// failed) gets an empty one, so that the module that names it still builds.
fn assemble(
    scaffold: Vec<OutputFile>,
    drafts: Vec<(String, Draft)>,
    plan: &Plan,
    found: &mut Vec<Diagnostic>,
) -> Result<Assembled, PipelineError> {
    let mut files = scaffold;
    let mut replaceable: BTreeMap<String, usize> = files
        .iter()
        .enumerate()
        .map(|(at, f)| (f.path.clone(), at))
        .collect();
    let mut holes = Vec::new();
    let mut functions = Vec::new();
    for (source, draft) in drafts {
        for file in draft.files {
            match replaceable.remove(&file.path) {
                Some(at) => {
                    let kept: BTreeSet<&SymbolId> = symbols(&file).collect();
                    if let Some(lost) = symbols(&files[at]).find(|s| !kept.contains(s)) {
                        return Err(PipelineError::LostInReplacement {
                            path: file.path.clone(),
                            from: source,
                            symbol: lost.clone(),
                        });
                    }
                    found.push(Diagnostic::new(
                        Severity::Info,
                        format!(
                            "{} holds the content made from {source} instead of the empty \
                             project template",
                            file.path
                        ),
                    ));
                    files[at] = file;
                }
                None => files.push(file),
            }
        }
        holes.extend(draft.holes);
        functions.extend(draft.functions);
    }
    let made: BTreeSet<String> = files.iter().map(|f| f.path.clone()).collect();
    for entry in &plan.names.entries {
        if entry.symbol.is_none() && !made.contains(&entry.output_path) {
            files.push(OutputFile::text(
                entry.output_path.clone(),
                "// This file could not be converted. See REPORT.md.\n",
            ));
        }
    }
    Ok(Assembled {
        files,
        holes,
        functions,
    })
}

fn symbols(file: &OutputFile) -> impl Iterator<Item = &SymbolId> {
    file.parts.iter().filter_map(|p| p.symbol.as_ref())
}

fn is_function(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Constructor
            | SymbolKind::Method
            | SymbolKind::Function
            | SymbolKind::Accessor
            | SymbolKind::Endpoint
    )
}

/// The `.rs` files cargo compiles: those a `mod` line leads to from the root.
// Line by line, because `core` has no Rust parser. The writer puts each `mod x;`
// on a line of its own, outside inline modules.
fn reachable(store: &dyn OutputStore) -> Result<BTreeSet<String>, StoreError> {
    let mut seen = BTreeSet::new();
    let mut queue = vec!["src/main.rs".to_owned(), "src/lib.rs".to_owned()];
    while let Some(path) = queue.pop() {
        if seen.contains(&path) {
            continue;
        }
        let Some(text) = store.read(&path)? else {
            continue;
        };
        seen.insert(path.clone());
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let below = match name {
            "main.rs" | "lib.rs" | "mod.rs" => dir.to_owned(),
            _ => format!("{dir}/{}", name.trim_end_matches(".rs")),
        };
        let mut given: Option<String> = None;
        for line in text.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("#[path = \"") {
                given = rest
                    .split_once("\"]")
                    .map(|(p, _)| p.replace("\\\"", "\"").replace("\\\\", "\\"));
                continue;
            }
            if line.starts_with("#[") || line.starts_with("//") {
                continue;
            }
            let module = ["mod ", "pub mod ", "pub(crate) mod "]
                .iter()
                .find_map(|start| line.strip_prefix(start))
                .and_then(|rest| rest.split_once(';'))
                .map(|(name, _)| name.trim().trim_start_matches("r#"));
            if let Some(module) = module {
                match &given {
                    Some(file) => queue.push(format!("{dir}/{file}")),
                    None => {
                        queue.push(format!("{below}/{module}.rs"));
                        queue.push(format!("{below}/{module}/mod.rs"));
                    }
                }
            }
            given = None;
        }
    }
    Ok(seen)
}

struct Build<'a> {
    converter: &'a str,
    project: &'a Project,
    detection: &'a Detection,
    plan: &'a Plan,
    indexes: &'a [FileIndex],
    /// Diagnostics from before the checks.
    converted: &'a [Diagnostic],
    verified: &'a Verified,
    /// Output files written in this run.
    written: &'a [String],
    compiled: &'a BTreeSet<String>,
}

/// The source file a diagnostic belongs to.
fn owner<'a>(d: &Diagnostic, sources: &BTreeSet<&'a str>) -> Option<&'a str> {
    let symbol = d.symbol.as_ref().and_then(|s| s.0.rsplit_once('#'));
    let path = symbol
        .map(|(path, _)| path)
        .or_else(|| d.location.as_ref().map(|l| l.path.as_str()))?;
    sources.get(path).copied()
}

fn build_report(input: &Build<'_>) -> Report {
    let verified = input.verified;
    let passed = verified.check == Check::Passed;
    let paths: BTreeSet<&str> = sources(input.project, input.detection)
        .map(|f| f.path.as_str())
        .collect();
    let output_of: BTreeMap<&str, &str> = input
        .plan
        .names
        .entries
        .iter()
        .filter(|e| e.symbol.is_none())
        .map(|e| (e.source_path.as_str(), e.output_path.as_str()))
        .collect();

    let mut functions: Vec<FunctionResult> = verified.functions.clone();
    let mut added: Vec<Diagnostic> = Vec::new();

    // No function may vanish.
    let known: BTreeSet<SymbolId> = functions.iter().map(|f| f.symbol.clone()).collect();
    for index in input.indexes {
        for symbol in index.symbols.iter().filter(|s| is_function(s.kind)) {
            if known.contains(&symbol.id) {
                continue;
            }
            let output = output_of.get(index.path.as_str()).copied().unwrap_or("");
            functions.push(FunctionResult::stubbed(
                symbol.id.clone(),
                &index.path,
                output,
            ));
            let mut d = Diagnostic::new(
                Severity::Error,
                "the converter gave no result for this function: it may be missing from the output",
            );
            d.symbol = Some(symbol.id.clone());
            added.push(d);
        }
    }

    // A file outside the module tree was never compiled.
    let orphans: BTreeSet<&str> = input
        .written
        .iter()
        .map(String::as_str)
        .filter(|p| p.ends_with(".rs") && !input.compiled.contains(*p))
        .collect();
    for path in &orphans {
        added.push(Diagnostic::new(
            Severity::Error,
            format!("{path} is not part of the project's modules, so it was never compiled"),
        ));
    }
    for function in &mut functions {
        if orphans.contains(function.output_path.as_str()) {
            function.checked = false;
            function.status = Status::Manual;
        }
    }

    // What the converter said colours its function; what `verify` said is
    // already in the status.
    let project_wide = |d: &Diagnostic| {
        d.code
            .as_ref()
            .is_some_and(|c| report::is_project_wide(&c.0))
    };
    // What was reclassified stays so: a note on it colours nothing.
    let not_needed: BTreeSet<SymbolId> = functions
        .iter()
        .filter(|f| f.status == Status::NotNeeded)
        .map(|f| f.symbol.clone())
        .collect();
    let dropped = |d: &Diagnostic| d.symbol.as_ref().is_some_and(|s| not_needed.contains(s));
    for d in input
        .converted
        .iter()
        .filter(|d| !project_wide(d) && !dropped(d))
    {
        let status = match d.severity {
            Severity::Info => continue,
            Severity::Warning => Status::NeedsReview,
            Severity::Manual | Severity::Error => Status::Manual,
        };
        for function in &mut functions {
            if Some(&function.symbol) == d.symbol.as_ref() {
                function.status = function.status.max(status);
            }
        }
    }
    for function in &mut functions {
        function.codes.retain(|c| !report::is_project_wide(&c.0));
    }

    let mut of_file: BTreeMap<&str, Vec<Diagnostic>> = BTreeMap::new();
    let mut once = BTreeSet::new();
    let all = input.converted.iter().chain(&verified.diagnostics).cloned();
    for d in all.chain(added) {
        if project_wide(&d) {
            if once.insert(d.code.clone()) {
                of_file.entry("").or_default().push(Diagnostic {
                    location: None,
                    symbol: None,
                    ..d
                });
            }
            continue;
        }
        let file = owner(&d, &paths).unwrap_or("");
        of_file.entry(file).or_default().push(d);
    }

    let files = paths
        .iter()
        .map(|&path| {
            let functions: Vec<FunctionResult> = functions
                .iter()
                .filter(|f| f.source_path == path)
                .cloned()
                .collect();
            let diagnostics = of_file.remove(path).unwrap_or_default();
            let mut outputs: BTreeSet<String> = functions
                .iter()
                .map(|f| f.output_path.clone())
                .chain(output_of.get(path).map(|p| (*p).to_owned()))
                .collect();
            outputs.retain(|p| input.written.contains(p) || verified.kept.contains(p));
            let compiled = !outputs.is_empty()
                && outputs
                    .iter()
                    .all(|p| input.compiled.contains(p) && input.written.contains(p));
            let status = functions
                .iter()
                .map(|f| f.status)
                .chain(diagnostics.iter().filter(|d| !dropped(d)).filter_map(
                    |d| match d.severity {
                        Severity::Info => None,
                        // Trouble with the model is told per function already.
                        Severity::Warning => d.code.as_ref().map(|_| Status::NeedsReview),
                        Severity::Manual | Severity::Error => Some(Status::Manual),
                    },
                ))
                .max()
                .unwrap_or(if outputs.is_empty() {
                    Status::Manual
                } else {
                    Status::Converted
                });
            FileResult {
                path: path.to_owned(),
                checked: passed && compiled && functions.iter().all(|f| f.checked),
                outputs: outputs.into_iter().collect(),
                status,
                functions,
                diagnostics,
            }
        })
        .collect();

    Report {
        tool_version: TOOL_VERSION.into(),
        converter: input.converter.into(),
        failed: verified.failed() || verified.check == Check::Cancelled,
        files,
        skipped: Vec::new(),
        diagnostics: of_file.remove("").unwrap_or_default(),
        excluded: Vec::new(),
        check: Some(verified.check.outcome()),
        check_reason: verified.check.reason().map(str::to_owned),
        check_rounds: Some(verified.rounds),
        routes: Vec::new(),
        read_outside: Vec::new(),
        kept: verified.kept.clone(),
        llm_calls: Some(verified.llm_calls),
        llm_cached: Some(verified.llm_cached),
        sharing: None,
        packages: Vec::new(),
        apart: Vec::new(),
    }
}

/// What the checks and the model said of a function holds no hidden value.
fn scrub(report: &mut Report, values: &Values) {
    if let Some(why) = &mut report.check_reason {
        *why = values.scrub(why);
    }
    let functions = report.files.iter_mut().flat_map(|f| &mut f.functions);
    for account in functions.filter_map(|f| f.account.as_mut()) {
        for finding in account.missing.iter_mut().chain(&mut account.drift) {
            *finding = values.scrub(finding);
        }
    }
}

/// The places to read before the written app is shared.
fn sharing(
    converter: &dyn Converter,
    values: &Values,
    store: &dyn OutputStore,
    indexes: &[(&SourceFile, FileIndex)],
    files: &[OutputFile],
    mut unread: BTreeSet<String>,
) -> Result<Sharing, StoreError> {
    let mut found = Sharing::default();
    let source_code = files.iter().filter(|f| f.path.starts_with("src/"));
    // As on the disk, so that a file the user keeps is looked at too.
    for path in source_code.map(|f| &f.path).collect::<BTreeSet<_>>() {
        if let Some(text) = store.read(path)? {
            let (secrets, handled) = values.written_apart(path, &text);
            found.left_in_src.extend(secrets);
            found.handled.extend(handled);
        }
    }
    let stubs = stubbed(files);
    let converted: BTreeSet<&SymbolId> = files
        .iter()
        .flat_map(symbols)
        .filter(|s| !stubs.contains(*s))
        .collect();
    for (file, index) in indexes {
        let Some(decides) = guarded(|| converter.access_decisions(file, index)).flatten() else {
            unread.insert(file.path.clone());
            continue;
        };
        for (symbol, why) in decides {
            if !converted.contains(&symbol) {
                continue;
            }
            let at = index.symbols.iter().find(|s| s.id == symbol);
            found.access.push(AccessDecision {
                line: at.map_or(1, |s| s.span.start_line),
                file: file.path.clone(),
                symbol,
                why,
            });
        }
    }
    found.unread = unread.into_iter().collect();
    found.settings = converter.login_settings(files);
    Ok(found)
}

/// Writes a file of the tool and lists it for the commit. One the user edited
/// is left alone and reported.
fn write_own(
    folder: &OutputFolder,
    path: &str,
    text: &str,
    report: &mut Report,
    commit: &mut Vec<String>,
) -> Result<(), StoreError> {
    match folder.write(path, text) {
        Ok(()) => {
            if !commit.iter().any(|p| p == path) {
                commit.push(path.to_owned());
            }
            Ok(())
        }
        Err(e @ StoreError::UserEdited(_)) => {
            if !report.kept.iter().any(|p| p == path) {
                report.kept.push(path.to_owned());
                report
                    .diagnostics
                    .push(Diagnostic::new(Severity::Warning, e.to_string()));
            }
            commit.retain(|p| p != path);
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// `REPORT.md` first, so that `report.json` can say if it was kept.
fn write_reports(
    folder: &OutputFolder,
    report_json: &str,
    report: &mut Report,
    front: Option<&front::Front>,
    commit: &mut Vec<String>,
) -> Result<(), StoreError> {
    let mut markdown = report::markdown(report);
    if let Some(front) = front {
        markdown.push_str(&front::section(front, None));
    }
    write_own(folder, REPORT_MD, &markdown, report, commit)?;
    let mut json = serde_json::to_string_pretty(report).unwrap_or_default();
    if let Some(front) = front {
        json = front::added(&json, front);
    }
    write_own(folder, report_json, &json, report, commit)
}

fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}
