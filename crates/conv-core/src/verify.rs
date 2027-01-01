//! The verify loop (PLAN.md 3.5): fill holes with the LLM, run the checks, map
//! each compiler error to its function, retry within the caps, then stub.
//!
//! The loop ends: retries happen only before the last check round, and every
//! later round must stub at least one more function or it stops as failed.
//!
//! A check command runs programs that its folder names, so it starts only when
//! [`BuildGuard`] holds.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::account::{self, Account};
use crate::convert::{Converter, Llm, LlmError, OutputStore, StoreError};
use crate::fsio::not_special;
use crate::llm::holds_placeholder;
use crate::model::{
    BuildGuard, CheckCommand, CheckOutcome, Code, CommandOutput, Diagnostic, FunctionResult, Hole,
    LlmReply, Location, OutputFile, Part, Patch, Plan, RenderedFile, Severity, Status, SymbolId,
    sha256_hex,
};

/// LLM calls per function after the first one.
pub const LLM_RETRIES: u32 = 2;
/// Failed checks of the whole project that may still be answered by a retry
/// are the ones before this round; from this round on, errors mean a stub.
pub const CHECK_ROUNDS: u32 = 3;
/// Checks that may be answered by stand-ins for generated items.
pub const STAND_IN_ROUNDS: u32 = 40;
/// What is left of a part that is taken out.
const TAKEN_OUT: &str = "// not converted: converter fault, see REPORT.md\n";
/// The converter fault, in the codes of a converter.
const FAULT: &str = "X017";
/// Per check command. The first one downloads the output's dependencies.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(600);

/// Output kept per stream; the rest is read and dropped.
const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;
/// How long the pipes may stay open after a command ended.
const PIPE_GRACE: Duration = Duration::from_secs(1);

pub struct Verify<'a> {
    pub converter: &'a dyn Converter,
    /// `None` leaves every hole as a stub.
    pub llm: Option<&'a dyn Llm>,
    pub store: &'a dyn OutputStore,
    pub plan: &'a Plan,
    /// The output folder that `store` writes into.
    pub out: &'a Path,
    pub timeout: Duration,
    /// Checked between LLM calls and while a command runs.
    pub cancel: &'a AtomicBool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Passed,
    Failed,
    /// A missing tool or a timeout: nothing is known about the output.
    NotRun(String),
    Cancelled,
}

impl Check {
    /// For `Report::check`.
    pub fn outcome(&self) -> CheckOutcome {
        match self {
            Self::Passed => CheckOutcome::Passed,
            Self::Failed => CheckOutcome::Failed,
            Self::NotRun(_) => CheckOutcome::NotRun,
            Self::Cancelled => CheckOutcome::Cancelled,
        }
    }

    /// For `Report::check_reason`.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::NotRun(why) => Some(why),
            _ => None,
        }
    }
}

/// Lints about unused code or naming; they do not make a function Needs
/// review. `unused_must_use` and the like are not among them.
const HARMLESS_LINTS: [&str; 18] = [
    "[dead_code]",
    "[unused_variables]",
    "[unused_imports]",
    "[unused_mut]",
    "[unused_assignments]",
    "[unused_parens]",
    "[unused_braces]",
    "[non_snake_case]",
    "[non_camel_case_types]",
    "[non_upper_case_globals]",
    "unused variable",
    "unused import",
    "does not need to be mutable",
    "is never used",
    "is never read",
    "is never constructed",
    "should have a snake case name",
    "should have an upper ",
];

fn matters(warning: &Diagnostic) -> bool {
    !HARMLESS_LINTS
        .iter()
        .any(|lint| warning.message.contains(lint))
}

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    /// Compared without case: on macOS both are one file.
    #[error(
        "two output files have the path {first} and {second} (from {sources}); nothing was written"
    )]
    DuplicatePath {
        first: String,
        second: String,
        sources: String,
    },
    #[error("{} has two parts, in {first} and {second}; nothing was written", .symbol.0)]
    DuplicatePart {
        symbol: SymbolId,
        first: String,
        second: String,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug)]
pub struct Verified {
    pub check: Check,
    /// As last written, except the files in `kept`.
    pub files: Vec<OutputFile>,
    pub functions: Vec<FunctionResult>,
    /// Why functions were stubbed, LLM trouble, and the last check's messages.
    pub diagnostics: Vec<Diagnostic>,
    /// Output files the user edited; left alone.
    pub kept: Vec<String>,
    /// How often the checks ran.
    pub rounds: u32,
    pub llm_calls: u32,
    /// How many of `llm_calls` the cache answered.
    pub llm_cached: u32,
}

impl Verified {
    /// For `Report::failed`.
    pub fn failed(&self) -> bool {
        self.check == Check::Failed
    }
}

/// `files` are all output files (scaffold and drafts), holes still stubbed;
/// `functions` are the drafts' results. Two files with one path, or one symbol
/// in two parts, is an error before anything is written.
pub fn verify(
    input: &Verify<'_>,
    files: Vec<OutputFile>,
    holes: &[Hole],
    functions: Vec<FunctionResult>,
) -> Result<Verified, VerifyError> {
    unique(&files, input.plan, &functions)?;
    let mut run = Run {
        input,
        files,
        written: BTreeMap::new(),
        kept: BTreeSet::new(),
        attempts: BTreeMap::new(),
        llm_written: BTreeMap::new(),
        stubbed: holes.iter().map(|h| h.symbol.clone()).collect(),
        failed_check: BTreeSet::new(),
        llm_down: false,
        llm_calls: 0,
        llm_cached: 0,
        notes: Vec::new(),
        reviews: BTreeMap::new(),
        stand_in_rounds: 0,
        replaced: BTreeSet::new(),
    };
    // Before any LLM call, so that no call is spent on a file the user owns.
    run.write()?;
    for hole in holes {
        if run.part(&hole.symbol).is_some() {
            run.fill(hole, &[]);
        }
    }
    run.write()?;

    let mut rounds = 0;
    let (mut check, mut messages) = loop {
        if run.cancelled() {
            break (Check::Cancelled, Vec::new());
        }
        rounds += 1;
        let (check, mut messages) = run.check();
        if check != Check::Failed {
            // A stub made above may sit behind a write that stayed.
            if !run.halfway() {
                break (check, messages);
            }
            run.write()?;
            continue;
        }
        if !run.fix(holes, &mut messages, rounds - run.stand_in_rounds) {
            break (check, messages);
        }
        run.write()?;
    };
    run.second_look(holes, &mut check, &mut messages, &mut rounds)?;
    // Code put in after the loop (the second look, or a fix that ended it
    // without a pass) is checked for half-way writes too (finding L9).
    while run.halfway() {
        run.write()?;
        if check == Check::Passed {
            rounds += 1;
            (check, messages) = run.check();
        }
    }
    Ok(run.finish(check, messages, functions, rounds))
}

fn unique(
    files: &[OutputFile],
    plan: &Plan,
    functions: &[FunctionResult],
) -> Result<(), VerifyError> {
    let mut paths = BTreeMap::new();
    for file in files {
        if let Some(first) = paths.insert(file.path.to_lowercase(), file) {
            return Err(VerifyError::DuplicatePath {
                first: first.path.clone(),
                second: file.path.clone(),
                sources: sources(&[first, file], plan, functions),
            });
        }
    }
    let mut symbols = BTreeMap::new();
    for file in files {
        for symbol in file.parts.iter().filter_map(|p| p.symbol.as_ref()) {
            if let Some(first) = symbols.insert(symbol, &file.path) {
                return Err(VerifyError::DuplicatePart {
                    symbol: symbol.clone(),
                    first: first.clone(),
                    second: file.path.clone(),
                });
            }
        }
    }
    Ok(())
}

/// The source files that output files were made from.
fn sources(files: &[&OutputFile], plan: &Plan, functions: &[FunctionResult]) -> String {
    let mut found = BTreeSet::new();
    for file in files {
        let names = plan.names.entries.iter();
        found.extend(
            names
                .filter(|e| e.output_path == file.path)
                .map(|e| e.source_path.as_str()),
        );
        let results = functions.iter().filter(|f| f.output_path == file.path);
        found.extend(results.map(|f| f.source_path.as_str()));
        let ids = file.parts.iter().filter_map(|p| p.symbol.as_ref());
        found.extend(ids.filter_map(|s| Some(s.0.rsplit_once('#')?.0)));
    }
    if found.is_empty() {
        return "no source file".into();
    }
    found.into_iter().collect::<Vec<_>>().join(", ")
}

struct Run<'a> {
    input: &'a Verify<'a>,
    files: Vec<OutputFile>,
    written: BTreeMap<String, String>,
    kept: BTreeSet<String>,
    /// LLM calls made per function.
    attempts: BTreeMap<SymbolId, u32>,
    /// Functions whose text is now the LLM's, with the model.
    llm_written: BTreeMap<SymbolId, String>,
    stubbed: BTreeSet<SymbolId>,
    /// Those of `stubbed` that a failed check put there.
    failed_check: BTreeSet<SymbolId>,
    llm_down: bool,
    llm_calls: u32,
    llm_cached: u32,
    notes: Vec<Diagnostic>,
    /// What the LLM's body accounts for, per function of `llm_written`.
    reviews: BTreeMap<SymbolId, Account>,
    /// Checks that were answered by stand-ins; they take no retry from a function.
    stand_in_rounds: u32,
    /// The types a stand-in took the place of: `struct Order`.
    replaced: BTreeSet<String>,
}

/// The check of a reply's body against what the source says.
fn review(hole: &Hole, reply: &LlmReply) -> Account {
    account::check(&hole.facts, &reply.code)
}

impl Run<'_> {
    fn cancelled(&self) -> bool {
        self.input.cancel.load(Ordering::Relaxed)
    }

    /// The part of a function, unless its file belongs to the user.
    fn part(&self, symbol: &SymbolId) -> Option<&Part> {
        self.files
            .iter()
            .filter(|f| !self.kept.contains(&f.path))
            .flat_map(|f| &f.parts)
            .find(|p| p.symbol.as_ref() == Some(symbol))
    }

    fn note(&mut self, severity: Severity, symbol: &SymbolId, message: String) {
        self.notes.push(Diagnostic {
            symbol: Some(symbol.clone()),
            ..Diagnostic::new(severity, message)
        });
    }

    fn write(&mut self) -> Result<(), StoreError> {
        for file in &self.files {
            if self.kept.contains(&file.path) {
                continue;
            }
            let text = file.render().text;
            if self.written.get(&file.path) == Some(&text) {
                continue;
            }
            match self.input.store.write(&file.path, &text) {
                Ok(()) => {
                    self.written.insert(file.path.clone(), text);
                }
                Err(e @ StoreError::UserEdited(_)) => {
                    self.kept.insert(file.path.clone());
                    self.notes
                        .push(Diagnostic::new(Severity::Warning, e.to_string()));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The converter's checks, and then one look at the final body: no
    /// placeholder of a hidden value reaches the output.
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        let patch = self.input.converter.accept(hole, reply)?;
        if holds_placeholder(&patch.text) {
            return Err(vec![Diagnostic::new(
                Severity::Error,
                "the body still holds the placeholder of a hidden value",
            )]);
        }
        Ok(patch)
    }

    /// Asks the LLM until a reply is accepted and differs from the text there,
    /// or the function's calls are used up. True if the text changed.
    fn fill(&mut self, hole: &Hole, errors: &[Diagnostic]) -> bool {
        let Some(llm) = self.input.llm.filter(|_| self.input.plan.options.llm) else {
            return false;
        };
        let symbol = &hole.symbol;
        let mut errors = errors.to_vec();
        while !self.llm_down && !self.cancelled() {
            let used = self.attempts.entry(symbol.clone()).or_default();
            if *used > LLM_RETRIES {
                break;
            }
            *used += 1;
            self.llm_calls += 1;
            let answer = match llm.complete(hole, &errors, self.input.cancel) {
                Ok(answer) => answer,
                Err(LlmError::Cancelled) => break,
                Err(e) => {
                    self.llm_down = matches!(e, LlmError::Unavailable(_) | LlmError::Refused(_));
                    self.note(Severity::Warning, symbol, e.to_string());
                    continue;
                }
            };
            self.llm_cached += u32::from(answer.cached);
            match self.accept(hole, &answer.reply) {
                Ok(patch) if self.part(symbol).is_some_and(|p| p.text != patch.text) => {
                    for file in &mut self.files {
                        file.replace(symbol, &patch.text);
                    }
                    self.llm_written.insert(symbol.clone(), answer.model);
                    self.reviews
                        .insert(symbol.clone(), review(hole, &answer.reply));
                    return true;
                }
                Ok(_) => errors.push(Diagnostic::new(
                    Severity::Error,
                    "this is the same code as before, which failed",
                )),
                Err(why) => {
                    for d in &why {
                        let message = format!("LLM reply rejected: {}", d.message);
                        self.note(Severity::Warning, symbol, message);
                    }
                    errors.extend(why);
                }
            }
        }
        false
    }

    /// Asks once more for each LLM body in which the review found something.
    /// Only after the checks are done, and the new body stays only if the
    /// review finds less and the checks still pass, so this makes nothing
    /// worse. A function whose findings stay is reported in [`Run::finish`].
    fn second_look(
        &mut self,
        holes: &[Hole],
        check: &mut Check,
        messages: &mut Vec<Diagnostic>,
        rounds: &mut u32,
    ) -> Result<(), StoreError> {
        if !matches!(check, Check::Passed | Check::NotRun(_)) {
            return Ok(());
        }
        let Some(llm) = self.input.llm else {
            return Ok(());
        };
        // ponytail: one check per repaired function; batch them if a large
        // project makes this slow.
        for hole in holes {
            let symbol = &hole.symbol;
            let Some(old) = self.reviews.get(symbol) else {
                continue;
            };
            // Warnings, not errors: the client does not keep such a reply.
            let errors: Vec<Diagnostic> = old
                .findings()
                .map(|m| Diagnostic::new(Severity::Warning, m))
                .collect();
            if errors.is_empty() {
                continue;
            }
            if self.llm_down || self.cancelled() {
                break;
            }
            self.llm_calls += 1;
            let answer = match llm.complete(hole, &errors, self.input.cancel) {
                Ok(answer) => answer,
                Err(LlmError::Cancelled) => break,
                Err(e) => {
                    self.llm_down = matches!(e, LlmError::Unavailable(_) | LlmError::Refused(_));
                    self.note(Severity::Warning, symbol, e.to_string());
                    continue;
                }
            };
            self.llm_cached += u32::from(answer.cached);
            let Ok(patch) = self.accept(hole, &answer.reply) else {
                continue;
            };
            let mut found = review(hole, &answer.reply);
            found.corrected = !old.drift.is_empty();
            if found.findings().count() >= errors.len() {
                continue;
            }
            let before = self.files.clone();
            for file in &mut self.files {
                file.replace(symbol, &patch.text);
            }
            self.write()?;
            if *check == Check::Passed {
                *rounds += 1;
                let (again, said) = self.check();
                if again != Check::Passed {
                    self.files = before;
                    self.write()?;
                    continue;
                }
                *messages = said;
            }
            self.llm_written.insert(symbol.clone(), answer.model);
            self.reviews.insert(symbol.clone(), found);
        }
        Ok(())
    }

    fn stub(&mut self, symbol: &SymbolId, why: &str) -> bool {
        if !self.files.iter_mut().any(|f| f.stub(symbol)) {
            return false;
        }
        self.llm_written.remove(symbol);
        self.reviews.remove(symbol);
        self.stubbed.insert(symbol.clone());
        self.failed_check.insert(symbol.clone());
        let message = format!("stubbed after a failed check: {why}");
        self.note(Severity::Manual, symbol, message);
        true
    }

    /// Stubs what would write and then stop, and what reads who calls without
    /// using it. False if there is none.
    fn halfway(&mut self) -> bool {
        let kept: Vec<String> = self.kept.iter().cloned().collect();
        let converter = &self.input.converter;
        let found = [
            (
                converter.halfway(&self.files, &kept),
                "it writes and then needs a part that is not converted",
            ),
            (
                converter.unread_caller(&self.files, &kept),
                "it reads who calls and the converted code does not use it: it would not ask \
                 who may do this",
            ),
        ];
        let mut changed = false;
        for (symbols, why) in found {
            for symbol in symbols {
                // One made a stub already is not counted again: the loop ends.
                // Not by `stubbed`: every hole starts in it, also one the LLM
                // has written since.
                if self
                    .part(&symbol)
                    .is_none_or(|p| p.stub.as_ref() == Some(&p.text))
                {
                    continue;
                }
                changed |= self.stub(&symbol, why);
            }
        }
        changed
    }

    /// Puts the stand-in of an item in its place, or takes the part out when
    /// it has none that compiles. The parts that cannot stay without it go
    /// too. False if nothing was left to change.
    fn stand_in(&mut self, symbol: &SymbolId, error: &Diagnostic) -> bool {
        let Some(part) = self.part(symbol).cloned() else {
            return false;
        };
        if part.text == TAKEN_OUT {
            return false;
        }
        let stands_in = part
            .item
            .as_ref()
            .and(part.stub.as_deref())
            .filter(|stub| *stub != part.text);
        let how = if stands_in.is_some() {
            "was replaced by a stand-in"
        } else {
            "was taken out"
        };
        let text = stands_in.unwrap_or(TAKEN_OUT).to_owned();
        self.put(symbol, &text);
        let said = &error.message;
        match part.item {
            Some(item) => {
                // Taken out after its stand-in: said once.
                let of = format!("converter fault: the generated {} did", item.name);
                self.notes.retain(|n| {
                    let same = n
                        .location
                        .as_ref()
                        .is_some_and(|at| at.path == item.source_path);
                    !(same && n.message.starts_with(&of))
                });
                let message = format!(
                    "converter fault: the generated {} did not compile and {how}; it is not \
                     converted ({said})",
                    item.name
                );
                self.fault(symbol, message, Some((&item.source_path, item.line)));
                if ["struct ", "enum ", "trait "]
                    .iter()
                    .any(|kind| item.name.starts_with(kind))
                {
                    self.replaced.insert(item.name.clone());
                }
                for other in &item.with {
                    self.take_out(other, &item.name);
                }
            }
            None => {
                self.lost(symbol);
                let message =
                    format!("converter fault: the stub did not compile and {how} ({said})");
                self.fault(symbol, message, None);
            }
        }
        true
    }

    fn take_out(&mut self, symbol: &SymbolId, with: &str) {
        let Some(part) = self.part(symbol) else {
            return;
        };
        if part.text == TAKEN_OUT {
            return;
        }
        let function = part.item.is_none();
        self.put(symbol, TAKEN_OUT);
        if function {
            self.lost(symbol);
            let message = format!("converter fault: taken out with the generated {with}");
            self.fault(symbol, message, None);
        }
    }

    /// Replaces the text of a part and its stub, so that neither a retry nor a
    /// later stub brings the broken code back.
    fn put(&mut self, symbol: &SymbolId, text: &str) {
        let parts = self.files.iter_mut().flat_map(|f| &mut f.parts);
        for part in parts.filter(|p| p.symbol.as_ref() == Some(symbol)) {
            part.text = text.to_owned();
            if part.item.is_none() || text == TAKEN_OUT {
                part.stub = Some(text.to_owned());
            }
        }
    }

    /// A function that no longer has code of its own.
    fn lost(&mut self, symbol: &SymbolId) {
        self.llm_written.remove(symbol);
        self.reviews.remove(symbol);
        self.stubbed.insert(symbol.clone());
        self.failed_check.insert(symbol.clone());
    }

    fn fault(&mut self, symbol: &SymbolId, message: String, at: Option<(&str, u32)>) {
        let names = self.input.plan.names.entries.iter();
        let code = names
            .filter_map(|e| e.rule.0.split_once('-'))
            .next()
            .map(|(prefix, _)| Code::new(format!("{prefix}-{FAULT}")));
        self.notes.push(Diagnostic {
            code,
            symbol: at.is_none().then(|| symbol.clone()),
            location: at.map(|(path, line)| Location {
                path: path.to_owned(),
                line,
                column: 1,
            }),
            ..Diagnostic::new(Severity::Manual, message)
        });
    }

    /// The functions with code of their own that name a replaced type, with
    /// the types each names. Comments do not count.
    fn naming_replaced(&self) -> BTreeMap<SymbolId, Vec<String>> {
        let mut found: BTreeMap<SymbolId, Vec<String>> = BTreeMap::new();
        if self.replaced.is_empty() {
            return found;
        }
        for part in self.files.iter().flat_map(|f| &f.parts) {
            let Some(symbol) = &part.symbol else {
                continue;
            };
            if part.item.is_some() || part.stub.as_ref() == Some(&part.text) {
                continue;
            }
            let words: BTreeSet<&str> = part
                .text
                .lines()
                .map(|line| line.split("//").next().unwrap_or(""))
                .flat_map(|line| line.split(|c: char| !(c.is_alphanumeric() || c == '_')))
                .collect();
            let named = self.replaced.iter().filter(|item| {
                let name = item.rsplit(' ').next().unwrap_or_default();
                words.contains(name)
            });
            let named: Vec<String> = named.cloned().collect();
            if !named.is_empty() {
                found.insert(symbol.clone(), named);
            }
        }
        found
    }

    /// Says what is left when the project cannot be made to build.
    fn left(&self, messages: &[Diagnostic]) -> Option<Diagnostic> {
        const SHOWN: usize = 10;
        let errors: Vec<String> = messages
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .filter_map(|d| {
                let at = d.location.as_ref()?;
                Some(format!("{}:{} {}", at.path, at.line, d.message))
            })
            .collect();
        (!errors.is_empty()).then(|| {
            let message = format!(
                "the new project still does not build. This is a converter fault; {} \
                 item(s) could not be replaced: {}",
                errors.len(),
                errors[..errors.len().min(SHOWN)].join("; ")
            );
            Diagnostic::new(Severity::Error, message)
        })
    }

    /// Runs the commands in order, up to the first that does not succeed.
    fn check(&self) -> (Check, Vec<Diagnostic>) {
        let commands = self.input.converter.checks(self.input.out);
        if commands.is_empty() {
            return (Check::NotRun("no check command".into()), Vec::new());
        }
        let mut messages = Vec::new();
        let mut no_download = None;
        let count = commands.len();
        for (at, mut command) in commands.into_iter().enumerate() {
            relocate(
                &mut command,
                std::env::var_os(BUILD_DIR_ENV).map(PathBuf::from),
            );
            if self.cancelled() {
                return (Check::Cancelled, messages);
            }
            // Looked at here, so that a file added since the folder was
            // opened is found too.
            if let Some(why) = blocked(&command, &self.written) {
                return not_run(why);
            }
            if let Some(dir) = &command.guard.build_output {
                claim(dir, &command.cwd);
            }
            let name = &command.name;
            let output = match run_command(&command, self.input.timeout, self.input.cancel) {
                Ok(output) => output,
                Err(e) => {
                    return not_run(format!("{name}: {} did not start: {e}", command.program));
                }
            };
            if self.cancelled() {
                return (Check::Cancelled, messages);
            }
            if output.exit_code.is_none() {
                let how = if output.timed_out {
                    "timed out"
                } else {
                    "was killed"
                };
                return not_run(format!("{name} {how}"));
            }
            let found = self.input.converter.diagnostics(&output, self.input.plan);
            let located = found
                .iter()
                .any(|d| d.severity == Severity::Error && d.location.is_some());
            messages.extend(found);
            if !output.success() {
                if !located {
                    // Without a download the next command can still do with
                    // what an earlier run fetched.
                    if command.network && at + 1 < count {
                        no_download = Some(failure(&output));
                        continue;
                    }
                    if let Some(why) = no_download {
                        return not_run(why);
                    }
                    if command.network {
                        return not_run(failure(&output));
                    }
                    messages.push(Diagnostic::new(Severity::Error, failure(&output)));
                }
                return (Check::Failed, messages);
            }
        }
        (Check::Passed, messages)
    }

    /// The text of every file that is ours, as it is on disk.
    fn rendered(&self) -> BTreeMap<String, RenderedFile> {
        self.files
            .iter()
            .filter(|f| !self.kept.contains(&f.path))
            .map(|f| (f.path.clone(), f.render()))
            .collect()
    }

    /// Ties a message to the function on its line. True if it points into one
    /// of our files.
    fn locate(&self, rendered: &BTreeMap<String, RenderedFile>, d: &mut Diagnostic) -> bool {
        let Some(at) = &d.location else {
            return false;
        };
        let path = Path::new(&at.path);
        let path = path
            .strip_prefix(self.input.out)
            .or_else(|_| path.strip_prefix("."))
            .unwrap_or(path);
        let Some(file) = path.to_str().and_then(|p| rendered.get(p)) else {
            return false;
        };
        d.symbol = file.symbol_at(at.line).cloned().or(d.symbol.take());
        true
    }

    /// Changes the functions blamed by `messages`. False if nothing changed, so
    /// another check would say the same.
    fn fix(&mut self, holes: &[Hole], messages: &mut [Diagnostic], round: u32) -> bool {
        let rendered = self.rendered();
        let mut blamed: BTreeMap<SymbolId, Vec<Diagnostic>> = BTreeMap::new();
        let mut in_our_files = false;
        for d in messages
            .iter_mut()
            .filter(|d| d.severity == Severity::Error)
        {
            in_our_files |= self.locate(&rendered, d);
            if let Some(symbol) = &d.symbol {
                blamed.entry(symbol.clone()).or_default().push(d.clone());
            }
        }

        // Items first, and stubs that do not compile: what is wrong outside the
        // bodies can be the cause of what is wrong inside one.
        let mut items = false;
        if self.stand_in_rounds < STAND_IN_ROUNDS {
            for (symbol, errors) in &blamed {
                let broken = self
                    .part(symbol)
                    .is_some_and(|p| p.item.is_some() || p.stub.as_ref() == Some(&p.text));
                items |= broken && self.stand_in(symbol, &errors[0]);
            }
        }
        if items {
            self.stand_in_rounds += 1;
            return true;
        }

        let mut changed = false;
        for (symbol, errors) in blamed {
            let Some(part) = self.part(&symbol) else {
                continue;
            };
            if part.item.is_some() || part.stub.as_ref() == Some(&part.text) {
                continue;
            }
            let retried = round < CHECK_ROUNDS
                && holes
                    .iter()
                    .find(|h| h.symbol == symbol)
                    .is_some_and(|hole| self.fill(hole, &errors));
            // A cancelled retry must not turn into a stub.
            changed |= retried || (!self.cancelled() && self.stub(&symbol, &errors[0].message));
        }
        // An error that no function owns can still come from LLM code (an item
        // declared inside a body, say): drop all of it once.
        if !changed && in_our_files {
            let all: Vec<SymbolId> = self.llm_written.keys().cloned().collect();
            for symbol in all {
                changed |= self.stub(
                    &symbol,
                    "the project fails and no single function is at fault",
                );
            }
        }
        changed || self.cancelled()
    }

    fn finish(
        mut self,
        check: Check,
        mut messages: Vec<Diagnostic>,
        mut functions: Vec<FunctionResult>,
        rounds: u32,
    ) -> Verified {
        if check == Check::Failed
            && let Some(left) = self.left(&messages)
        {
            self.notes.push(left);
        }
        let naming = self.naming_replaced();
        let rendered = self.rendered();
        let mut warned = BTreeSet::new();
        for d in messages
            .iter_mut()
            .filter(|d| d.severity == Severity::Warning)
        {
            self.locate(&rendered, d);
            if let Some(symbol) = d.symbol.as_ref().filter(|_| matters(d)) {
                warned.insert(symbol.clone());
            }
        }
        for function in &mut functions {
            let symbol = function.symbol.clone();
            let written = rendered.get(&function.output_path).is_some_and(|file| {
                self.written.contains_key(&file.path)
                    && file.regions.iter().any(|r| r.symbol == symbol)
            });
            function.checked = written && check == Check::Passed;
            if !written {
                function.status = Status::Manual;
                function.llm_model = None;
                function.account = None;
                let message = if self.kept.contains(&function.output_path) {
                    format!("not written: {} is kept", function.output_path)
                } else {
                    format!("no part in any output file ({})", function.output_path)
                };
                self.note(Severity::Error, &symbol, message);
                continue;
            }
            if let Some(model) = self.llm_written.get(&symbol) {
                function.status = Status::NeedsReview;
                function.llm_model = Some(model.clone());
                function.account = self.reviews.remove(&symbol);
                if let Some(account) = &function.account {
                    let findings = account
                        .missing
                        .iter()
                        .map(|p| format!("missing: {p}"))
                        .chain(account.drift.iter().map(|d| format!("drift: {d}")));
                    let untold = (!account.cannot_tell.is_empty()).then(|| {
                        let lines: Vec<String> =
                            account.cannot_tell.iter().map(u32::to_string).collect();
                        format!(
                            "cannot tell whether the statement(s) at source line(s) {} are in the \
                             body",
                            lines.join(", ")
                        )
                    });
                    for message in findings.collect::<Vec<_>>() {
                        self.note(Severity::Warning, &symbol, message);
                    }
                    if let Some(message) = untold {
                        self.note(Severity::Info, &symbol, message);
                    }
                }
            } else if self.stubbed.contains(&symbol) {
                function.status = Status::Manual;
                function.llm_model = None;
                function.account = None;
            }
            if let Some(items) = naming.get(&symbol) {
                function.status = function.status.max(Status::NeedsReview);
                let message = format!(
                    "uses the replaced {}: the converter could not write it, so this function \
                     cannot work as the original does",
                    items.join(", the replaced ")
                );
                self.note(Severity::Warning, &symbol, message);
            }
            if warned.contains(&symbol) {
                function.status = function.status.max(Status::NeedsReview);
            }
            if self.failed_check.contains(&symbol)
                && let Some(code) = stub_code(function, self.input.plan)
            {
                for note in &mut self.notes {
                    if note.severity == Severity::Manual
                        && note.code.is_none()
                        && note.symbol.as_ref() == Some(&symbol)
                    {
                        note.code = Some(code.clone());
                    }
                }
                if !function.codes.contains(&code) {
                    function.codes.push(code);
                }
            }
        }
        if let Check::NotRun(why) = &check {
            self.notes.push(Diagnostic::new(
                Severity::Warning,
                format!("not checked: {why}"),
            ));
        }
        self.notes.extend(messages);
        Verified {
            check,
            files: self.files,
            functions,
            diagnostics: self.notes,
            kept: self.kept.into_iter().collect(),
            rounds,
            llm_calls: self.llm_calls,
            llm_cached: self.llm_cached,
        }
    }
}

/// Why `command` must not start, naming the file. `written` holds the text of
/// every file this run wrote.
fn blocked(command: &CheckCommand, written: &BTreeMap<String, String>) -> Option<String> {
    let guard = &command.guard;
    if *guard == BuildGuard::default() {
        return None;
    }
    let out = &command.cwd;
    let out = out.canonicalize().unwrap_or_else(|_| out.clone());
    // A link counts, wherever it points.
    let there = |path: &Path| path.symlink_metadata().is_ok();
    let refuse = |path: PathBuf| {
        Some(format!(
            "not built: {} was not made by this tool, and the build would use it, which can \
             run a program on this computer. Remove it, or pick another output folder.",
            path.display()
        ))
    };
    if let Some(name) = guard.forbidden.iter().find(|n| there(&out.join(n))) {
        return refuse(out.join(name));
    }
    let own: Vec<PathBuf> = guard
        .users_own
        .iter()
        .filter_map(|dir| dir.canonicalize().ok())
        .collect();
    for folder in out.ancestors().skip(1) {
        for name in &guard.forbidden_above {
            let path = folder.join(name);
            let users = path
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .is_some_and(|p| own.contains(&p));
            if there(&path) && !users {
                return refuse(path);
            }
        }
    }
    let lock = out.join("Cargo.lock");
    if let Err(why) = not_special(&lock) {
        return Some(format!("not built: {}: {why}", lock.display()));
    }
    let plain = |path: &Path| path.symlink_metadata().is_ok_and(|m| m.is_file());
    for name in &guard.exact {
        let path = out.join(name);
        let ours = written.get(name).is_some_and(|text| {
            plain(&path) && fs::read(&path).is_ok_and(|disk| disk == text.as_bytes())
        });
        if !ours {
            return Some(format!(
                "not built: {} is not as this tool writes it (edited by hand, or gone). The \
                 file is left as it is. To have the project checked, move it away and run again.",
                path.display()
            ));
        }
    }
    for (name, ok) in &guard.vetted {
        let path = out.join(name);
        if there(&path) && !(plain(&path) && fs::read_to_string(&path).is_ok_and(|t| ok(&t))) {
            return Some(format!(
                "not built: {} holds more than public crates from crates.io. Remove it and run \
                 again.",
                path.display()
            ));
        }
    }
    None
}

/// An absolute folder here takes all build folders, instead of the place the
/// converter chose. The tests of this repository set it.
pub const BUILD_DIR_ENV: &str = "CONV_BUILD_DIR";

/// A build folder not used for this long is removed; it is only a cache.
const KEEP_BUILD_OUTPUT: Duration = Duration::from_secs(30 * 24 * 3600);

/// Moves the build folder of `command`, in its arguments too, below `base`.
fn relocate(command: &mut CheckCommand, base: Option<PathBuf>) {
    let Some(base) = base.filter(|b| b.is_absolute() && !b.starts_with(&command.cwd)) else {
        return;
    };
    let Some(old) = command.guard.build_output.take() else {
        return;
    };
    let new = base.join(old.file_name().unwrap_or_default());
    let (from, to) = (old.to_string_lossy(), new.to_string_lossy());
    for arg in &mut command.args {
        *arg = arg.replace(&*from, &to);
    }
    command.guard.build_output = Some(new);
}

/// The file in a build output folder that names its output folder.
const ORIGIN: &str = "origin";

/// Notes that `dir` belongs to `out` and is in use, and removes the build
/// folders beside it that are old or whose output folder is gone. Only a folder
/// that proves to be one is removed: its note names the folder that gives its
/// name. Failing only costs disk space or a rebuild.
fn claim(dir: &Path, out: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(ORIGIN), out.as_os_str().as_encoded_bytes());
    let Some(Ok(all)) = dir.parent().map(fs::read_dir) else {
        return;
    };
    for entry in all.flatten() {
        let other = entry.path();
        // Not through a link.
        if other == dir || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let note = other.join(ORIGIN);
        let Ok(origin) = fs::read_to_string(&note) else {
            continue;
        };
        let name = &sha256_hex(origin.as_bytes())[..16];
        if entry.file_name() != name {
            continue;
        }
        let used = note.metadata().and_then(|m| m.modified());
        let old = used.is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age > KEEP_BUILD_OUTPUT)
        });
        if old || !Path::new(&origin).exists() {
            let _ = fs::remove_dir_all(&other);
        }
    }
}

/// `X001` with the prefix the converter uses (`BE`, `NG`), taken from a code it
/// gave the function, else from its name map.
fn stub_code(function: &FunctionResult, plan: &Plan) -> Option<Code> {
    let names = plan.names.entries.iter().map(|e| &e.rule);
    let (prefix, _) = function
        .codes
        .iter()
        .chain(names)
        .next()?
        .0
        .split_once('-')?;
    Some(Code::new(format!("{prefix}-X001")))
}

fn not_run(why: String) -> (Check, Vec<Diagnostic>) {
    (Check::NotRun(why), Vec::new())
}

/// For a failure that names no line: the end of what the command said.
fn failure(output: &CommandOutput) -> String {
    let text = if output.stderr.trim().is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    let lines: Vec<&str> = text.trim().lines().collect();
    format!(
        "{} failed (exit {}): {}",
        output.name,
        output.exit_code.unwrap_or(-1),
        lines[lines.len().saturating_sub(10)..].join("\n")
    )
}

/// All that a check command gets of the environment. The compiled code can read
/// it at compile time, so tokens and keys stay out. Add only what cargo needs.
const CHECK_ENV: &[&str] = &[
    // Finds cargo, rustc and the linker.
    "PATH",
    // Where `~/.cargo` and `~/.rustup` are looked for.
    "HOME",
    // The same two, when they are somewhere else.
    "CARGO_HOME",
    "RUSTUP_HOME",
    // The toolchain the user picked for this shell.
    "RUSTUP_TOOLCHAIN",
    // Temporary files of the compiler and the linker.
    "TMPDIR",
    // The language of tool messages.
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    // The user's limits: parallel jobs, no network.
    "CARGO_BUILD_JOBS",
    "CARGO_NET_OFFLINE",
    // Where the macOS linker and SDK are, when not the default.
    "DEVELOPER_DIR",
    "SDKROOT",
];

/// Added for a command that downloads and compiles nothing: a proxy may carry
/// a password, and compiled code can read the environment.
const NETWORK_ENV: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "CARGO_HTTP_PROXY",
    "CARGO_HTTP_CAINFO",
    "SSL_CERT_FILE",
];

/// Those of the variables that name folders to load programs from.
const FOLDER_ENV: &[&str] = &[
    "HOME",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "TMPDIR",
    "DEVELOPER_DIR",
    "SDKROOT",
];

/// The environment of a command that runs in `cwd`. A relative folder, or one
/// inside `cwd`, would let files of the output folder be run as tools, so it
/// is left out, also as an entry of `PATH`.
fn environment(command: &CheckCommand) -> Vec<(&'static str, OsString)> {
    let cwd = command
        .cwd
        .canonicalize()
        .unwrap_or_else(|_| command.cwd.clone());
    let outside = |dir: &Path| {
        dir.is_absolute()
            && !dir.starts_with(&command.cwd)
            && !dir.canonicalize().is_ok_and(|d| d.starts_with(&cwd))
    };
    let network = if command.network { NETWORK_ENV } else { &[] };
    CHECK_ENV
        .iter()
        .chain(network)
        .filter_map(|&name| {
            let value = std::env::var_os(name)?;
            if name == "PATH" {
                let kept = std::env::split_paths(&value).filter(|d| outside(d));
                return Some((name, std::env::join_paths(kept).ok()?));
            }
            (!FOLDER_ENV.contains(&name) || outside(Path::new(&value))).then_some((name, value))
        })
        .collect()
}

/// Runs one check without a shell, with only `CHECK_ENV` of the environment
/// (and `NETWORK_ENV` for a download). On timeout or cancel the whole process
/// group is killed and `exit_code` is `None`. Errors if it cannot start.
pub fn run_command(
    command: &CheckCommand,
    timeout: Duration,
    cancel: &AtomicBool,
) -> io::Result<CommandOutput> {
    let mut process = Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&command.cwd)
        .env_clear()
        .envs(environment(command))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut process, 0);
    let mut child = process.spawn()?;

    let (done, closed) = mpsc::channel();
    let stdout = drain(child.stdout.take(), done.clone());
    let stderr = drain(child.stderr.take(), done);

    let start = Instant::now();
    let mut timed_out = false;
    // The child is reaped last: until then its id, and so its group's, is its own.
    let killed = loop {
        match ended(&mut child) {
            Ok(true) => break false,
            Ok(false) => {}
            Err(e) => {
                kill_tree(&mut child);
                return Err(e);
            }
        }
        timed_out = start.elapsed() >= timeout;
        if timed_out || cancel.load(Ordering::Relaxed) {
            kill_tree(&mut child);
            break true;
        }
        thread::sleep(Duration::from_millis(20));
    };

    // A child left behind can hold the pipes open for ever.
    let mut open = 2;
    while open > 0 && closed.recv_timeout(PIPE_GRACE).is_ok() {
        open -= 1;
    }
    if open > 0 {
        kill_tree(&mut child);
        while open > 0 && closed.recv_timeout(PIPE_GRACE).is_ok() {
            open -= 1;
        }
    }

    let status = child.wait()?;
    let exit_code = if killed { None } else { status.code() };

    let text = |buffer: Arc<Mutex<Vec<u8>>>| {
        let bytes = buffer.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(CommandOutput {
        name: command.name.clone(),
        exit_code,
        stdout: text(stdout),
        stderr: text(stderr),
        timed_out,
    })
}

/// Reads a pipe on its own thread so that it never fills up.
fn drain(pipe: Option<impl Read + Send + 'static>, done: mpsc::Sender<()>) -> Arc<Mutex<Vec<u8>>> {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&buffer);
    thread::spawn(move || {
        let mut chunk = [0; 8192];
        if let Some(mut pipe) = pipe {
            while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                let mut kept = shared.lock().unwrap_or_else(|e| e.into_inner());
                let room = OUTPUT_LIMIT.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
        let _ = done.send(());
    });
    buffer
}

/// Whether the child has ended, without reaping it.
#[cfg(unix)]
fn ended(child: &mut Child) -> io::Result<bool> {
    unreaped(child).ok_or_else(io::Error::last_os_error)
}

#[cfg(not(unix))]
fn ended(child: &mut Child) -> io::Result<bool> {
    Ok(child.try_wait()?.is_some())
}

/// Whether the child has ended, asked so that it stays to be reaped. `None`:
/// there is no such child of ours any more.
#[cfg(unix)]
fn unreaped(child: &Child) -> Option<bool> {
    const BY_ID: i32 = 1;
    const NO_WAIT: i32 = 1;
    const ENDED: i32 = 4;
    const LEAVE_IT: i32 = if cfg!(target_os = "linux") {
        0x0100_0000
    } else {
        0x20
    };
    unsafe extern "C" {
        fn waitid(kind: i32, id: u32, info: *mut u64, options: i32) -> i32;
    }
    // `siginfo_t`, at most 128 bytes; its first number stays 0 while it runs.
    let mut info = [0u64; 16];
    let options = ENDED | NO_WAIT | LEAVE_IT;
    // SAFETY: the buffer is as large as the system writes.
    let answer = unsafe { waitid(BY_ID, child.id(), info.as_mut_ptr(), options) };
    (answer == 0).then(|| info[0] as u32 != 0)
}

/// Kills the child and, while its id is surely its own, its group (N18). Says
/// whether the group was signalled.
fn kill_tree(child: &mut Child) -> bool {
    // `std` cannot signal a process group.
    #[cfg(unix)]
    let group = unreaped(child).is_some()
        && Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stderr(Stdio::null())
            .status()
            .is_ok();
    #[cfg(not(unix))]
    let group = false;
    let _ = child.kill();
    group
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(out: &Path, users_own: &Path) -> CheckCommand {
        CheckCommand {
            name: "check".into(),
            program: "true".into(),
            args: vec![],
            cwd: out.into(),
            network: false,
            guard: BuildGuard {
                forbidden_above: vec![".tool/config".into()],
                users_own: vec![users_own.into()],
                ..BuildGuard::default()
            },
        }
    }

    /// N18: once a child is reaped, its id may be another program's.
    #[cfg(unix)]
    #[test]
    fn the_group_of_a_reaped_child_is_not_signalled() {
        use std::os::unix::process::CommandExt as _;
        let mut child = Command::new("true").process_group(0).spawn().unwrap();
        while !ended(&mut child).unwrap() {
            thread::sleep(Duration::from_millis(5));
        }
        // Ended and not yet reaped: the id is still its own.
        assert!(kill_tree(&mut child));
        child.wait().unwrap();
        assert!(!kill_tree(&mut child));
    }

    #[cfg(unix)]
    #[test]
    fn what_a_command_left_behind_is_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let mut check = command(tmp.path(), tmp.path());
        check.program = "sh".into();
        check.args = vec!["-c".into(), "sleep 30 & echo $!".into()];
        let done = run_command(&check, Duration::from_secs(20), &AtomicBool::new(false)).unwrap();
        assert_eq!((done.exit_code, done.timed_out), (Some(0), false));
        let left = done.stdout.trim().to_owned();
        let lives = || {
            let asked = Command::new("/bin/kill")
                .args(["-0", &left])
                .stderr(Stdio::null())
                .status();
            asked.unwrap().success()
        };
        let until = Instant::now() + Duration::from_secs(5);
        while lives() {
            assert!(Instant::now() < until, "{left} still lives");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// `out` below a home folder sees the user's own settings above it.
    #[test]
    fn the_users_own_settings_above_the_output_folder_are_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let out = home.join("work/out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir(home.join(".tool")).unwrap();
        fs::write(home.join(".tool/config"), "proxy").unwrap();
        let check = command(&out, &home.join(".tool"));
        assert_eq!(blocked(&check, &BTreeMap::new()), None);

        let planted = home.join("work/.tool/config");
        fs::create_dir(home.join("work/.tool")).unwrap();
        fs::write(&planted, "wrapper").unwrap();
        let why = blocked(&check, &BTreeMap::new()).unwrap();
        assert!(why.contains(&planted.display().to_string()), "{why}");
    }

    /// A build folder of `out` below `cache`, named as the converter does.
    fn built(cache: &Path, out: &Path) -> PathBuf {
        let dir = cache.join(&sha256_hex(out.as_os_str().as_encoded_bytes())[..16]);
        claim(&dir, out);
        dir
    }

    fn age(dir: &Path, days: u64) {
        let file = fs::File::options()
            .write(true)
            .open(dir.join(ORIGIN))
            .unwrap();
        let then = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
        file.set_modified(then).unwrap();
    }

    #[test]
    fn the_build_folder_can_be_moved_with_its_arguments() {
        let mut check = command(Path::new("/out"), Path::new("/home/.tool"));
        check.args = vec!["--target-dir=/home/b/abc".into()];
        check.guard.build_output = Some("/home/b/abc".into());
        for ignored in ["relative", "/out/inside"] {
            relocate(&mut check, Some(ignored.into()));
            assert_eq!(check.args, ["--target-dir=/home/b/abc"], "{ignored}");
        }
        relocate(&mut check, Some("/tmp/t".into()));
        assert_eq!(check.args, ["--target-dir=/tmp/t/abc"]);
        assert_eq!(check.guard.build_output, Some("/tmp/t/abc".into()));
    }

    #[test]
    fn old_build_output_and_that_of_folders_that_are_gone_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let [kept, gone, old, now, cache] =
            ["kept", "gone", "old", "now", "cache"].map(|n| tmp.path().join(n));
        for dir in [&kept, &gone, &old, &now] {
            fs::create_dir(dir).unwrap();
        }
        let [kept_build, gone_build, old_build] = [&kept, &gone, &old].map(|d| built(&cache, d));
        age(&kept_build, 29);
        age(&old_build, 31);
        fs::remove_dir(&gone).unwrap();
        // Not provably ours: no note, or a name the note does not give.
        let [bare, other] = ["0123456789abcdef", "photos"].map(|n| cache.join(n));
        fs::create_dir(&bare).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(other.join(ORIGIN), "/nowhere").unwrap();

        built(&cache, &now);

        assert!(kept_build.is_dir() && bare.is_dir() && other.is_dir());
        assert!(!gone_build.exists() && !old_build.exists());
    }
}
