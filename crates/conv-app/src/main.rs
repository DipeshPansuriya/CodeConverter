//! Command line entry point: `scan`, `analyze`, `convert`, `status`, `report`
//! (docs/API.md).
//!
//! Results go to stdout, progress and errors to stderr. Exit codes: 0 all
//! green, 1 failed or blocked, 2 done with review or manual items.

mod behaviour;
mod live;
mod signal;

use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use conv_angular::Angular;
use conv_backend::csharp::{self, CSharp};
use conv_backend::python::{self, Framework, Python, PythonApp};
use conv_core::PRODUCT_NAME;
use conv_core::convert::{Converter, Llm};
use conv_core::fsio;
use conv_core::graph::Builder;
use conv_core::graph_view::{self, Drawing};
use conv_core::llm::LocalLlm;
use conv_core::model::{CheckOutcome, Project, Report, Severity, Skipped};
use conv_core::pipeline::{self, Request};
use conv_core::progress;
use conv_core::report;
use conv_core::shares;
use conv_core::verify::CHECK_TIMEOUT;
use conv_runner::preflight::{self, Installed};

#[derive(Parser)]
#[command(name = "codeconverter", version, about = "Converts a project to Rust")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// "Before we start": what the old app needs; reads files only
    Preflight {
        source: PathBuf,
        /// Say yes to "May we build and run your old app in a locked box?" [default: no]
        #[arg(long)]
        run_old_app: bool,
    },
    /// Look at a project and count; writes nothing
    Scan { source: PathBuf },
    /// Draw the project graph; builds and runs nothing of the project
    Analyze {
        source: PathBuf,
        /// A new or empty folder, or the folder of an earlier run
        #[arg(long)]
        out: PathBuf,
    },
    /// Convert a project, build the result and report
    Convert {
        source: PathBuf,
        /// A new or empty folder, or the folder of an earlier run
        #[arg(long)]
        out: PathBuf,
        /// Name of the new project [default: the name of the output folder]
        #[arg(long)]
        name: Option<String>,
        /// Do not ask a local model; leave those functions as stubs
        #[arg(long)]
        no_llm: bool,
        /// Say yes to "May we build and run your old app in a locked box?" [default: no]
        #[arg(long)]
        run_old_app: bool,
        /// With `--run-old-app`: do not ask again before the run (for scripts)
        #[arg(long, requires = "run_old_app")]
        yes_run_old_app: bool,
        /// The app's project file, if the folder holds more than one web app
        #[arg(long, requires = "run_old_app")]
        old_app: Option<String>,
        /// A path to read with GET from the running old app; may be repeated
        #[arg(long, requires = "run_old_app")]
        probe: Vec<String>,
    },
    /// Show the converted app in front of the old one: the old app runs in the
    /// locked box, every address is asked, and each answer says who gave it
    Front {
        source: PathBuf,
        /// The converted project, as `convert` wrote it
        #[arg(long)]
        out: PathBuf,
        /// The old app's project, if the folder holds more than one
        #[arg(long)]
        old_app: Option<String>,
        /// Do not ask before the old app is run (for scripts)
        #[arg(long)]
        yes_run_old_app: bool,
    },
    /// Show where a running, finished or stopped run is
    Status { out: PathBuf },
    /// Print the report of the last run
    Report { out: PathBuf },
}

/// For a terminal: no escape codes from file names or source text.
fn plain(text: &str) -> String {
    text.replace(|c: char| c.is_control(), " ")
}

fn listed(title: &str, list: &[Skipped]) {
    if list.is_empty() {
        return;
    }
    println!("{title}: {}", list.len());
    for entry in list {
        println!("  {}: {}", plain(&entry.path), plain(&entry.reason));
    }
}

fn scan(source: &Path) -> Result<u8, Box<dyn Error>> {
    let found = pipeline::inspect(&CSharp, source)?;
    println!("{}", plain(&found.detection.summary));
    for line in &found.detection.evidence {
        println!("  {}", plain(line));
    }
    println!("Source files to convert: {}", found.detection.sources.len());
    println!("Classes, records and structs: {}", found.types);
    println!("Functions: {}", found.functions);
    listed("Source not converted", &found.skipped);
    println!("Other files and folders left out: {}", found.excluded.len());
    Ok(0)
}

fn preflight(source: &Path, run_old_app: bool) -> Result<u8, Box<dyn Error>> {
    let needs = preflight::look(source, &Installed::detect())?;
    for line in needs.lines(run_old_app) {
        println!("{line}");
    }
    Ok(u8::from(!needs.missing.is_empty()))
}

fn draw(project: &Project) -> Drawing {
    Drawing {
        graph: csharp::analyze(project).value,
        on_purpose: CSharp
            .detect(project)
            .map(|found| found.skipped)
            .unwrap_or_default(),
    }
}

/// The Python web framework of a folder that holds no C# project.
fn python_project(source: &Path) -> Option<Framework> {
    // A folder that cannot be read is told by the step that follows.
    let project = conv_core::scan::scan(source).ok()?;
    python::framework(&project).filter(|_| CSharp.detect(&project).is_none())
}

fn draw_python(project: &Project) -> Drawing {
    Drawing {
        graph: python::analyze(project).value,
        on_purpose: Python
            .detect(project)
            .map(|found| found.skipped)
            .unwrap_or_default(),
    }
}

fn not_supported(framework: Framework) -> String {
    format!(
        "this is a {} project, which is not supported yet: of Python only FastAPI is read. \
         Nothing was written.",
        framework.name()
    )
}

/// The Angular app of a folder, and whether a backend we read stands beside it.
fn angular_app(source: &Path) -> Option<(conv_angular::App, bool)> {
    let project = conv_core::scan::scan(source).ok()?;
    let app = conv_angular::detect(&project)?;
    let backend = CSharp.detect(&project).is_some() || python::framework(&project).is_some();
    Some((app, backend))
}

fn draw_angular(project: &Project) -> Drawing {
    let graph = match conv_angular::analyze(project, Path::new("node")) {
        Some(found) => {
            if let Some(why) = &found.no_templates {
                println!("The graph is reduced, no template was read: {why}.");
            }
            found.graph
        }
        None => Builder::default().finish(),
    };
    Drawing {
        graph,
        on_purpose: Angular
            .detect(project)
            .map(|found| found.skipped)
            .unwrap_or_default(),
    }
}

/// The backend's drawing with the Angular app added to it.
fn with_angular(mut backend: Drawing, project: &Project) -> Drawing {
    let front = draw_angular(project);
    let mut all = Builder::default();
    let dropped = backend.graph.dropped + front.graph.dropped;
    for graph in [backend.graph, front.graph] {
        graph.nodes.into_iter().for_each(|node| {
            all.node(node);
        });
        for e in graph.edges {
            all.edge(&e.from, &e.to, e.kind, e.certainty, e.reason.as_deref());
        }
    }
    backend.graph = all.finish();
    backend.graph.dropped += dropped;
    backend
}

fn analyze(source: &Path, out: &Path) -> Result<u8, Box<dyn Error>> {
    let python = python_project(source);
    let done = match (angular_app(source), python) {
        (Some((app, false)), _) => {
            println!("Found: an Angular {} app.", app.version);
            graph_view::analyze(&Angular, &draw_angular, source, out)?
        }
        (Some((app, true)), None) => {
            println!("Found: a C# backend and an Angular {} app.", app.version);
            let both = |p: &Project| with_angular(draw(p), p);
            graph_view::analyze(&CSharp, &both, source, out)?
        }
        (Some((app, true)), Some(Framework::FastApi)) => {
            println!(
                "Found: a Python FastAPI backend and an Angular {} app.",
                app.version
            );
            let both = |p: &Project| with_angular(draw_python(p), p);
            graph_view::analyze(&Python, &both, source, out)?
        }
        (None, None) => graph_view::analyze(&CSharp, &draw, source, out)?,
        (_, Some(Framework::FastApi)) => graph_view::analyze(&Python, &draw_python, source, out)?,
        (_, Some(other)) => return Err(not_supported(other).into()),
    };
    println!(
        "Routes: {}. Functions: {}. Could not be read: {}. Left out on purpose: {}.",
        done.routes, done.functions, done.unread, done.left_out
    );
    if done.routes == 0 {
        println!("No route was read from this project.");
    }
    if done.unread_routes > 0 {
        let s = if done.unread_routes == 1 { "" } else { "s" };
        println!(
            "{} route{s} could not be read: see ANALYSIS.md.",
            done.unread_routes
        );
    }
    for problem in &done.problems {
        println!("Note: {}", plain(&problem.message));
    }
    println!("Open in a browser: {}", done.page.display());
    Ok(u8::from(!done.problems.is_empty()))
}

/// Before anything else: what the reader has to check.
fn routes(report: &Report) {
    if report::no_route(report) {
        println!("{}", report::NO_ROUTE);
    }
    let (title, unread) = report::not_read(report);
    if !unread.is_empty() {
        println!("{title}");
        for route in unread {
            println!(
                "  {} {} ({} line {}): {}",
                plain(&route.verb),
                plain(&route.path),
                plain(&route.file),
                route.line,
                plain(&route.why)
            );
        }
    }
    for found in report::not_converted(report) {
        println!(
            "  {} {}: {}",
            plain(&found.verb),
            plain(&found.path),
            plain(&found.why)
        );
    }
    if report.routes.is_empty() && report.read_outside.is_empty() {
        return;
    }
    println!("{}", report::OPEN_ROUTES);
    let mut open = report.routes.iter().filter(|r| report::opens(r)).peekable();
    if open.peek().is_none() {
        println!("  none");
    }
    for route in open {
        println!(
            "  {} {} ({} line {}): {}",
            plain(&route.verb),
            plain(&route.path),
            plain(&route.file),
            route.line,
            plain(&route.why)
        );
    }
    let stops = report::stopping_routes(report);
    if !stops.is_empty() {
        println!("{}. {}", report::STOPPING, report::STOPPING_SAID);
    }
    for route in stops {
        println!(
            "  {} {} ({} line {}), {}",
            plain(&route.verb),
            plain(&route.path),
            plain(&route.file),
            route.line,
            report::login_of(route)
        );
    }
    let later = report::unconverted(report);
    if !later.is_empty() {
        println!("No guard found, answers 501 until converted");
    }
    for route in later {
        println!(
            "  {} {} ({} line {})",
            plain(&route.verb),
            plain(&route.path),
            plain(&route.file),
            route.line
        );
    }
    if let (closed, Some((why, count))) = report::closed_routes(report) {
        println!(
            "Closed routes: {closed}. Main reason: {} ({count}).",
            plain(&report::plain_reason(why))
        );
    }
    for path in &report.read_outside {
        println!("Read above the source folder: {}", plain(path));
    }
    println!("The new server listens on 127.0.0.1 only, unless ADDR names another address.");
}

fn summary(report: &Report, out: &Path) {
    let web = report.converter.starts_with("backend-");
    if web {
        println!("{}", report::answering(report));
    }
    routes(report);
    for cause in shares::causes(report).iter().filter(|c| c.routes > 0) {
        println!("Waited for: {}", plain(&report::cause_line(cause)));
    }
    let counts = report::counts(report);
    println!(
        "All functions, also those outside the API: Converted {}, Please check {}, Left for you {}, not checked {}",
        counts.converted, counts.needs_review, counts.manual, counts.not_checked
    );
    if let Some(stopping) = counts.stopping() {
        println!("{stopping}");
    }
    if counts.declarations > 0 {
        println!(
            "Declarations without a body: {} (nothing to convert, in no count above)",
            counts.declarations
        );
    }
    if counts.not_needed > 0 {
        println!(
            "Not needed: {} (schema code, reclassified, not converted)",
            counts.not_needed
        );
    }
    match report.check {
        Some(CheckOutcome::Passed) => {
            println!("The new project compiles. That does not mean it behaves the same.");
        }
        Some(CheckOutcome::Failed) => println!("The new project does not build."),
        Some(CheckOutcome::Cancelled) => println!("Cancelled: the output is not finished."),
        Some(CheckOutcome::NotRun) | None => {
            let why = report.check_reason.as_deref().unwrap_or("unknown reason");
            println!("Nothing was checked: {}", plain(why));
            if why.contains("did not start") {
                println!("Is Rust installed, with `cargo` on the PATH?");
            }
        }
    }
    if web {
        println!("{}", report::answering(report));
        for line in shares::plain(report).lines() {
            println!("{}", plain(&line));
        }
    }
    // What no single function shows: no model, nothing committed.
    let notes: BTreeSet<&str> = report
        .diagnostics
        .iter()
        .filter(|d| d.code.is_none() && d.severity > Severity::Info)
        .map(|d| d.message.as_str())
        .collect();
    for note in notes {
        println!("Note: {}", plain(note));
    }
    let settings: Vec<String> = report
        .sharing
        .iter()
        .flat_map(|s| &s.settings)
        .map(|s| plain(&s.name))
        .collect();
    if !settings.is_empty() {
        println!(
            "The login needs these settings before the new app starts: {}. See {}.",
            settings.join(", "),
            conv_core::pipeline::REPORT_MD
        );
    }
    if let Some(line) = report::sharing_line(report) {
        println!("{line}");
    }
    println!("Report: {}", out.join(pipeline::REPORT_MD).display());
    let graph = out.join(graph_view::HTML);
    if graph.is_file() {
        println!("Graph: {}", graph.display());
    }
}

/// How the run of the old app went.
#[derive(Default)]
struct OldRun {
    cancelled: bool,
    /// It was built, started and stopped: it can be compared.
    ran: bool,
}

/// Builds, starts and stops the old app in the locked box, and says how it
/// went. A failure does not end the run.
#[cfg(target_os = "macos")]
fn old_app_run(source: &Path, app: Option<&str>, probes: &[String]) -> OldRun {
    use conv_runner::boxed::{Consent, cancel_on_signal};
    use conv_runner::oldapp::{Ask, try_old_app};

    let Some(consent) = Consent::from_option(true) else {
        return OldRun::default();
    };
    let cancel = cancel_on_signal();
    let ask = Ask { app, probes };
    let trial = try_old_app(consent, source, &ask, cancel, &mut |line| {
        println!("Old app: {}", plain(line));
    });
    let ran = trial.failed.is_none();
    match trial.failed {
        None => println!("Old app: built, started and stopped."),
        Some(failed) => {
            println!(
                "Old app: not run to the end: {}. The conversion goes on without proof.",
                plain(&failed.reason)
            );
            for line in &failed.detail {
                println!("  {}", plain(line));
            }
        }
    }
    if let (Some(folder), Some(why)) = (&trial.folder, &trial.left_behind) {
        println!(
            "Old app: the work folder {} could not be removed: {}",
            folder.display(),
            plain(why)
        );
    }
    OldRun {
        cancelled: cancel.load(std::sync::atomic::Ordering::Relaxed),
        ran,
    }
}

#[cfg(not(target_os = "macos"))]
fn old_app_run(_: &Path, _: Option<&str>, _: &[String]) -> OldRun {
    println!(
        "Old app: not run: the locked box works on macOS only. The conversion goes on without proof."
    );
    OldRun::default()
}

/// Compares the old app with the converted one, if that one was built.
#[cfg(target_os = "macos")]
fn prove(source: &Path, out: &Path, app: Option<&str>, report: &Report) {
    use conv_runner::boxed::{Consent, cancel_on_signal};

    if report.check != Some(CheckOutcome::Passed) {
        println!("Behaviour: not compared: the new project was not built. Nothing is proven.");
        return;
    }
    let Some(consent) = Consent::from_option(true) else {
        return;
    };
    let cancel = cancel_on_signal();
    let done = behaviour::compare_apps(source, out, app, consent, cancel, &mut |line| {
        eprintln!("Behaviour: {}", plain(line));
    });
    match done {
        Ok(kept) => {
            for line in behaviour::lines(&kept) {
                println!("{}", plain(&line));
            }
            let reviewed = conv_runner::compare::front::KARAN_REVIEWED_FRONT;
            for line in behaviour::how_to_start(source, out, app, reviewed) {
                println!("{}", plain(&line));
            }
        }
        Err(e) => println!("Behaviour: not compared: {}. Nothing is proven.", plain(&e)),
    }
}

#[cfg(not(target_os = "macos"))]
fn prove(_: &Path, _: &Path, _: Option<&str>, _: &Report) {}

/// The running app shown, once its security review has passed.
#[cfg(target_os = "macos")]
fn show_front(
    source: &Path,
    out: &Path,
    app: Option<&str>,
    yes: bool,
) -> Result<u8, Box<dyn Error>> {
    use conv_runner::boxed::{Consent, cancel_on_signal};
    use conv_runner::compare::front::{KARAN_REVIEWED_FRONT, NOT_REVIEWED};

    if !KARAN_REVIEWED_FRONT {
        return Err(NOT_REVIEWED.into());
    }
    if conv_runner::BOX_IS_OFF {
        return Err(conv_runner::SWITCHED_OFF.into());
    }
    if !(yes || behaviour::asked(&preflight::box_limits())) {
        println!("Old app: not run: you did not say yes.");
        return Ok(1);
    }
    let Some(consent) = Consent::from_option(true) else {
        return Ok(1);
    };
    let cancel = cancel_on_signal();
    let lines = behaviour::show_front(source, out, app, consent, cancel, &mut |line| {
        eprintln!("Front: {}", plain(line));
    })?;
    for line in lines {
        println!("{}", plain(&line));
    }
    Ok(0)
}

#[cfg(not(target_os = "macos"))]
fn show_front(_: &Path, _: &Path, _: Option<&str>, _: bool) -> Result<u8, Box<dyn Error>> {
    Err("the locked box works on macOS only".into())
}

fn convert(
    source: &Path,
    out: &Path,
    name: Option<String>,
    no_llm: bool,
) -> Result<Report, Box<dyn Error>> {
    let cancel = signal::cancel_on_signal();
    let name = match name {
        Some(name) => name,
        None => std::path::absolute(out)?
            .file_name()
            .map_or_else(|| "app".into(), |n| n.to_string_lossy().into_owned()),
    };
    // The cache folder is made when the first reply is stored.
    let llm = if no_llm {
        None
    } else {
        Some(LocalLlm::from_env(out.join(".converter/cache"))?)
    };
    let live = live::Live::default();
    let show = |event: &progress::Event| live.show(event);
    // Python is converted by rules only: no model is asked.
    let python = python_project(source).is_some().then(PythonApp::default);
    let request = Request {
        converter: python.as_ref().map_or(&CSharp as &dyn Converter, |p| p),
        llm: llm.as_ref().map(|l| l as &dyn Llm),
        source,
        out,
        name,
        timeout: CHECK_TIMEOUT,
        cancel,
        progress: &show,
    };
    let report = if python.is_some() {
        pipeline::convert_drawing(&request, &draw_python)?
    } else {
        pipeline::convert_drawing(&request, &draw)?
    };
    behaviour::forget(out);
    summary(&report, out);
    Ok(report)
}

/// Angular to React: no model, nothing of the project is run or built.
fn convert_angular(
    source: &Path,
    out: &Path,
    app: &conv_angular::App,
) -> Result<u8, Box<dyn Error>> {
    println!(
        "Found: an Angular {} app. Writing a React project.",
        app.version
    );
    let project = conv_core::scan::scan(source)?;
    let done = conv_angular::react::convert(&project, out, Path::new("node"))?;
    for (name, t) in done.tallies() {
        println!(
            "{name}: Converted {}, Please check {}, Left for you {}, of {}",
            t.converted,
            t.please_check,
            t.left_for_you,
            t.total()
        );
    }
    for line in done.not_checked {
        println!("Not checked: {line}");
    }
    println!(
        "Report: {}",
        out.join(conv_angular::react::REPORT_MD).display()
    );
    Ok(done.exit_code())
}

fn status(out: &Path) -> Result<u8, Box<dyn Error>> {
    let log = progress::read(out)
        .map_err(|e| format!("the progress of {} cannot be read: {e}", out.display()))?;
    let text = log
        .as_ref()
        .and_then(live::status)
        .ok_or_else(|| format!("no run is recorded in {}", out.display()))?;
    print!("{text}");
    Ok(0)
}

fn show(out: &Path) -> Result<u8, Box<dyn Error>> {
    let path = out.join(".converter/report.json");
    let text = fsio::read_text(&path)
        .map_err(|e| format!("there is no report in {}: {e}", out.display()))?;
    let kept: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if kept["converter"] == conv_angular::react::CONVERTER {
        let path = out.join(conv_angular::react::REPORT_MD);
        print!("{}", fsio::read_text(&path)?);
        return Ok(0);
    }
    let report: Report = serde_json::from_str(&text)
        .map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
    print!("{}", report::markdown(&report));
    // As `REPORT.md` has it: the section of the front is kept beside the report.
    let kept: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Ok(front) = serde_json::from_value(kept["front"].clone()) {
        print!(
            "{}",
            conv_core::front::section(&front, behaviour::proven(out).as_ref())
        );
    }
    if let Some(kept) = behaviour::kept(out) {
        println!();
        for line in behaviour::lines(&kept) {
            println!("{}", plain(&line));
        }
    }
    Ok(0)
}

fn run(task: Task) -> Result<u8, Box<dyn Error>> {
    match task {
        Task::Preflight {
            source,
            run_old_app,
        } => preflight(&source, run_old_app),
        Task::Scan { source } => scan(&source),
        Task::Analyze { source, out } => analyze(&source, &out),
        Task::Convert {
            source,
            out,
            name,
            no_llm,
            run_old_app,
            yes_run_old_app,
            old_app,
            probe,
        } => {
            if let Some((app, false)) = angular_app(&source) {
                if run_old_app {
                    return Err("an old Angular app is not run yet. Nothing was written.".into());
                }
                return convert_angular(&source, &out, &app);
            }
            if let Some(framework) = python_project(&source)
                && framework != Framework::FastApi
            {
                return Err(not_supported(framework).into());
            }
            if run_old_app && conv_runner::BOX_IS_OFF {
                return Err(conv_runner::SWITCHED_OFF.into());
            }
            let mut old = OldRun::default();
            if run_old_app {
                if yes_run_old_app || behaviour::asked(&preflight::box_limits()) {
                    old = old_app_run(&source, old_app.as_deref(), &probe);
                } else {
                    println!(
                        "Old app: not run: you did not say yes. The conversion goes on without proof."
                    );
                }
            }
            if old.cancelled {
                println!("Cancelled.");
                return Ok(1);
            }
            let report = convert(&source, &out, name, no_llm)?;
            if old.ran {
                prove(&source, &out, old_app.as_deref(), &report);
            }
            Ok(report.exit_code())
        }
        Task::Front {
            source,
            out,
            old_app,
            yes_run_old_app,
        } => show_front(&source, &out, old_app.as_deref(), yes_run_old_app),
        Task::Status { out } => status(&out),
        Task::Report { out } => show(&out),
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            // `--help` and `--version` are not errors; clap would exit 2 for
            // the others, which here means "done".
            let _ = e.print();
            return ExitCode::from(u8::from(e.use_stderr()));
        }
    };
    match run(cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{PRODUCT_NAME}: {}", plain(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn a_python_project_is_analysed() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/python/shapes");
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("out");
        let task = |words: &[&str]| {
            let args = ["codeconverter"].iter().chain(words);
            let args = args.map(std::ffi::OsString::from);
            Cli::try_parse_from(args).unwrap().command
        };
        let (source, to) = (source.to_str().unwrap(), out.to_str().unwrap());
        assert!(run(task(&["analyze", source, "--out", to])).is_ok());
        assert!(out.join(graph_view::HTML).is_file());
        // As for C#: an analysis records no run.
        let status = run(task(&["status", to])).unwrap_err();
        assert!(
            status.to_string().contains("no run is recorded"),
            "{status}"
        );
    }

    #[test]
    fn an_angular_app_is_analysed_and_converted() {
        let shapes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/angular/shapes");
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("out");
        let task = |words: &[&str]| {
            let args = ["codeconverter"].iter().chain(words);
            let args = args.map(std::ffi::OsString::from);
            Cli::try_parse_from(args).unwrap().command
        };
        let to = out.to_str().unwrap();
        let alone = shapes.join("web");
        let source = alone.to_str().unwrap();
        let react = folder.path().join("react");
        let react_to = react.to_str().unwrap();
        assert_eq!(
            run(task(&["convert", source, "--out", react_to, "--no-llm"])).unwrap(),
            2
        );
        assert!(react.join("package.json").is_file() && react.join("REPORT.md").is_file());
        assert!(run(task(&["report", react_to])).is_ok());
        assert!(run(task(&["status", react_to])).is_ok());
        assert!(run(task(&["analyze", source, "--out", to])).is_ok());
        assert!(out.join(graph_view::HTML).is_file());
        let status = run(task(&["status", to])).unwrap_err();
        assert!(
            status.to_string().contains("no run is recorded"),
            "{status}"
        );

        // A folder with both is drawn as both.
        let out = folder.path().join("both");
        let to = out.to_str().unwrap();
        assert!(run(task(&["analyze", shapes.to_str().unwrap(), "--out", to])).is_ok());
        let graph = std::fs::read_to_string(out.join(".converter/graph.json")).unwrap();
        assert!(graph.contains("api/items") && graph.contains("ItemsComponent"));
    }

    #[test]
    fn the_command_line_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn the_old_app_is_not_run_without_an_explicit_yes() {
        let asked = |extra: &[&str]| {
            let args = ["codeconverter", "convert", "s", "--out", "o"];
            let cli = Cli::try_parse_from(args.iter().chain(extra)).unwrap();
            let Task::Convert { run_old_app, .. } = cli.command else {
                panic!("not convert")
            };
            run_old_app
        };
        assert!(!asked(&[]));
        assert!(asked(&["--run-old-app"]));
        // What only means something for a run of the old app needs the yes.
        let args = [
            "codeconverter",
            "convert",
            "s",
            "--out",
            "o",
            "--probe",
            "/x",
        ];
        assert!(Cli::try_parse_from(args).is_err());
    }
}
