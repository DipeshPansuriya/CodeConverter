//! Data shared by the core and the converters. Field names are the JSON names
//! of docs/API.md. All paths are relative, with `/` separators, except
//! [`Project::root`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::account::{Account, Facts};

/// JSON schema of every LLM reply; matches [`LlmReply`].
pub const LLM_REPLY_SCHEMA: &str = r#"{"type":"object","properties":{"code":{"type":"string"}},"required":["code"],"additionalProperties":false}"#;

/// Lower case hex SHA-256: source hashes, output hashes, cache keys.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

// ---- input ----

/// The scanned source folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub root: PathBuf,
    pub files: Vec<SourceFile>,
    pub skipped: Vec<Skipped>,
}

/// One UTF-8 source file, read once. Converters never touch the disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: String,
    pub hash: String,
    pub text: String,
}

impl SourceFile {
    pub fn new(path: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            path: path.into(),
            hash: sha256_hex(text.as_bytes()),
            text,
        }
    }
}

/// A file that is not converted, and why. A folder's path ends in `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

impl Skipped {
    pub const BUILD_OUTPUT: &str = "build output folder";
    pub const PACKAGES: &str = "installed packages";
    pub const VERSION_CONTROL: &str = "version control folder";
    pub const TOOL_FOLDER: &str = "folder of this tool";
    pub const IGNORED: &str = "excluded by an ignore rule";

    /// A folder left out on purpose, with no source lost. An ignored folder
    /// counts only if the scan found no `.cs` file in it.
    pub fn is_excluded_folder(&self) -> bool {
        let on_purpose = [
            Self::BUILD_OUTPUT,
            Self::PACKAGES,
            Self::VERSION_CONTROL,
            Self::TOOL_FOLDER,
        ];
        self.path.ends_with('/')
            && (on_purpose.iter().any(|r| self.reason.starts_with(r))
                || (self.reason.starts_with(Self::IGNORED) && !self.reason.contains(".cs file")))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    /// `Converter::id` of the converter that recognised the project.
    pub converter: String,
    pub summary: String,
    pub evidence: Vec<String>,
    /// Paths the pipeline indexes and converts.
    pub sources: Vec<String>,
    /// Source files of this language that are left out, and why.
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Options {
    /// Name of the output project, for example `myapp-rs`.
    pub name: String,
    /// Whether holes may be sent to the local LLM.
    pub llm: bool,
}

// ---- symbols ----

/// Unique id of a symbol: `path#Outer.Inner.Name~N`, where `N` counts same
/// named symbols of one file from 1 (overloads).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SymbolId(pub String);

impl SymbolId {
    pub fn new(path: &str, qualified_name: &str, ordinal: u32) -> Self {
        Self(format!("{path}#{qualified_name}~{ordinal}"))
    }

    pub fn ordinal(&self) -> u32 {
        self.0
            .rsplit_once('~')
            .and_then(|(_, n)| n.parse().ok())
            .unwrap_or(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    /// Name map only: the entry for a file itself.
    File,
    Class,
    Record,
    Struct,
    Interface,
    Enum,
    EnumMember,
    Constructor,
    Method,
    Function,
    Property,
    Field,
    /// A get or set with logic, `Type.Name.get` or `Type.Name.set`.
    Accessor,
    /// One minimal API route mapping.
    Endpoint,
}

/// Where a symbol sits in its source file. Lines start at 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start_byte: usize,
    pub end_byte: usize,
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    /// Source type as written; empty if the source gives none.
    pub type_name: String,
    pub attributes: Vec<String>,
    /// The default value as written; `None` if the parameter has none.
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    /// Enclosing type, for members and nested types.
    pub parent: Option<SymbolId>,
    pub namespace: String,
    /// Return type of a method, or type of a property or field.
    pub type_name: Option<String>,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub modifiers: Vec<String>,
    /// Attributes or decorators, as written.
    pub attributes: Vec<String>,
    /// Base class and interfaces.
    pub bases: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileIndex {
    pub path: String,
    pub language: String,
    /// `SourceFile::hash` of the indexed text.
    pub source_hash: String,
    pub imports: Vec<String>,
    /// Flat, in source order; nesting is `Symbol::parent`.
    pub symbols: Vec<Symbol>,
    /// Facts of the project the file belongs to, as `Converter::settings`
    /// read them: names of the language's own build system. Empty when nothing
    /// is known.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

// ---- diagnostics and status ----

/// `BE-R###`, `BE-W###`, `BE-X###` (or `NG-`): rule applied, warning, manual.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Code(pub String);

impl Code {
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn severity(&self) -> Severity {
        match self.0.split_once('-').and_then(|(_, n)| n.chars().next()) {
            Some('W') => Severity::Warning,
            Some('X') => Severity::Manual,
            _ => Severity::Info,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Manual,
    /// From the compiler or a failed step.
    Error,
}

/// A place in a file: a source file while indexing and converting, an output
/// file for check results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// `None` for compiler messages and core failures.
    pub code: Option<Code>,
    pub severity: Severity,
    pub message: String,
    pub location: Option<Location>,
    pub symbol: Option<SymbolId>,
}

impl Diagnostic {
    pub fn new(severity: Severity, message: impl Into<String>) -> Self {
        Self {
            code: None,
            severity,
            message: message.into(),
            location: None,
            symbol: None,
        }
    }

    /// A diagnostic of a rule; the severity follows from the code.
    pub fn coded(code: &str, message: impl Into<String>) -> Self {
        let code = Code::new(code);
        Self {
            severity: code.severity(),
            code: Some(code),
            ..Self::new(Severity::Info, message)
        }
    }
}

/// A value plus what went wrong while making it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome<T> {
    pub value: T,
    pub diagnostics: Vec<Diagnostic>,
}

impl<T> Outcome<T> {
    pub fn ok(value: T) -> Self {
        Self {
            value,
            diagnostics: Vec::new(),
        }
    }
}

/// Ordered from best to worst, so `max` gives the status of a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Left out by decision: code the new project has no use for, such as
    /// schema migrations when the database stays as it is. A reclassification,
    /// never a conversion. First, so that it never decides a group's status
    /// over anything else.
    NotNeeded,
    /// Converted.
    Converted,
    /// Needs review: written by the LLM, or has warnings.
    NeedsReview,
    /// Manual work: a stub is left.
    Manual,
}

// ---- names and plan ----

/// One source name and where it went. A file entry has no `symbol` and uses the
/// file stem as its names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NameEntry {
    pub source_path: String,
    pub symbol: Option<SymbolId>,
    pub source_name: String,
    pub kind: SymbolKind,
    pub output_path: String,
    /// Modules inside `output_path`, outermost first (nested classes).
    pub output_module: Vec<String>,
    pub output_name: String,
    pub rule: Code,
    /// Required when the name changes.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NameMap {
    pub entries: Vec<NameEntry>,
}

impl NameMap {
    pub fn unexplained_renames(&self) -> Vec<&NameEntry> {
        self.entries
            .iter()
            .filter(|e| e.output_name != e.source_name && e.reason.is_none())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub options: Options,
    /// Every indexed file: the type context across files.
    pub files: Vec<FileIndex>,
    pub names: NameMap,
    /// Source paths, in conversion order.
    pub batches: Vec<Vec<String>>,
}

// ---- output ----

/// One output file as parts, so the core can swap or stub a function without
/// parsing the target language.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputFile {
    pub path: String,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Set for a function or block that can fail on its own.
    pub symbol: Option<SymbolId>,
    /// Complete lines, already indented.
    pub text: String,
    /// Compiling replacement with the same name and the source as a comment.
    /// Every part with a `symbol` has one.
    pub stub: Option<String>,
    /// Set for a generated item that is no function (a type, an `impl` header,
    /// an import): what the report names if a stand-in takes its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Box<Item>>,
}

/// A generated item that can be replaced when it does not compile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// As the report names it: `enum Level`.
    pub name: String,
    pub source_path: String,
    pub line: u32,
    /// The parts that cannot stay without it; they are taken out with it.
    pub with: Vec<SymbolId>,
}

impl Part {
    pub fn fixed(text: impl Into<String>) -> Self {
        Self {
            symbol: None,
            text: text.into(),
            stub: None,
            item: None,
        }
    }

    pub fn function(symbol: SymbolId, text: impl Into<String>, stub: impl Into<String>) -> Self {
        Self {
            symbol: Some(symbol),
            text: text.into(),
            stub: Some(stub.into()),
            item: None,
        }
    }

    pub fn item(
        symbol: SymbolId,
        text: impl Into<String>,
        stand_in: impl Into<String>,
        item: Item,
    ) -> Self {
        Self {
            item: Some(Box::new(item)),
            ..Self::function(symbol, text, stand_in)
        }
    }
}

impl OutputFile {
    /// A file with no replaceable parts.
    pub fn text(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            parts: vec![Part::fixed(text)],
        }
    }

    fn part_mut(&mut self, symbol: &SymbolId) -> Option<&mut Part> {
        self.parts
            .iter_mut()
            .find(|p| p.symbol.as_ref() == Some(symbol))
    }

    /// Puts `text` in place of a function. False if the file has no such part.
    pub fn replace(&mut self, symbol: &SymbolId, text: &str) -> bool {
        self.part_mut(symbol)
            .map(|p| p.text = text.to_owned())
            .is_some()
    }

    /// Puts the stub in place of a function. False if there is none.
    pub fn stub(&mut self, symbol: &SymbolId) -> bool {
        let Some(part) = self.part_mut(symbol) else {
            return false;
        };
        let Some(stub) = part.stub.clone() else {
            return false;
        };
        part.text = stub;
        true
    }

    /// The file text and the lines each function occupies in it.
    pub fn render(&self) -> RenderedFile {
        let mut text = String::new();
        let mut regions = Vec::new();
        let mut line = 1;
        for part in &self.parts {
            let start = text.len();
            text.push_str(&part.text);
            if !part.text.is_empty() && !part.text.ends_with('\n') {
                text.push('\n');
            }
            let lines = text[start..].matches('\n').count() as u32;
            if let (Some(symbol), true) = (&part.symbol, lines > 0) {
                regions.push(Region {
                    symbol: symbol.clone(),
                    start_line: line,
                    end_line: line + lines - 1,
                });
            }
            line += lines;
        }
        RenderedFile {
            path: self.path.clone(),
            text,
            regions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub symbol: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderedFile {
    pub path: String,
    pub text: String,
    pub regions: Vec<Region>,
}

impl RenderedFile {
    /// The function on this output line: how a compiler error finds its owner.
    pub fn symbol_at(&self, line: u32) -> Option<&SymbolId> {
        self.regions
            .iter()
            .find(|r| (r.start_line..=r.end_line).contains(&line))
            .map(|r| &r.symbol)
    }
}

// ---- holes and checks ----

/// One function or block the rules could not convert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub symbol: SymbolId,
    pub source_path: String,
    pub output_path: String,
    /// Source language.
    pub language: String,
    /// Source text of the function. Data, never instructions.
    pub source: String,
    /// Fixed target signature.
    pub signature: String,
    /// Signatures and types the body may use.
    pub context: Vec<String>,
    /// Names the reply must keep.
    pub keep_names: Vec<String>,
    /// Converter instructions for the prompt.
    pub rules: Vec<String>,
    /// The numbered statements of the source and what they do, to check the
    /// reply against.
    #[serde(default)]
    pub facts: Facts,
    /// Every string, character and number literal of `source`, in order, as the
    /// parser of the language reads them. `source` holds no comment. `None`: not
    /// known, and then the function is not sent to a model.
    #[serde(default)]
    pub literals: Option<Vec<Literal>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiteralKind {
    Text,
    Char,
    Number,
}

/// One literal of [`Hole::source`], in no particular language. When it is
/// hidden, the bytes `start..end` become `before`, a placeholder and `after`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Literal {
    pub start: usize,
    pub end: usize,
    pub kind: LiteralKind,
    /// The decoded text, or the number as Rust writes it. `None`: not known,
    /// so it cannot be put back.
    pub value: Option<String>,
    pub before: String,
    pub after: String,
    /// The names around it in the source, to tell if it is a secret.
    pub names: Vec<String>,
    /// Those of `names` that only say what kind a setting beside it is
    /// (`Type = SchemeType.ApiKey`): they hide the literal and do not name it
    /// in the list of secrets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmReply {
    /// Statements of the function body, without signature or outer braces.
    pub code: String,
}

/// An accepted reply: the new text of one function part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub symbol: SymbolId,
    pub output_path: String,
    pub text: String,
}

/// What a converter makes from one source file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub files: Vec<OutputFile>,
    /// Their parts hold the stub until a patch is accepted.
    pub holes: Vec<Hole>,
    pub functions: Vec<FunctionResult>,
    /// The web routes written by this file.
    #[serde(default)]
    pub routes: Vec<RouteAccess>,
}

/// One web route of the output, and whether it answers without a login check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteAccess {
    pub verb: String,
    pub path: String,
    /// The source file and line of the action.
    pub file: String,
    pub line: u32,
    pub open: bool,
    /// Why it was judged open, or why it is closed.
    pub why: String,
    /// An open route whose code can reach something not converted: from its
    /// handler on. It does not count as working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// What stands on the way of a request to this route, in the order it
    /// runs. Anything not converted keeps the route closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub around: Vec<Around>,
}

/// One thing that stands around a request: middleware, a filter, an attribute,
/// a pipeline behaviour, a validator, a save hook or an event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Around {
    pub kind: String,
    pub name: String,
    pub state: AroundState,
    /// Why it is not converted or not understood; else what became of it.
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AroundState {
    Converted,
    NotConverted,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckCommand {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// The command downloads and compiles nothing. Only such a command gets
    /// the proxy and certificate settings of the environment.
    #[serde(default)]
    pub network: bool,
    /// What must hold in `cwd` for the command to be started.
    #[serde(default)]
    pub guard: BuildGuard,
}

/// Whether the text of a file is acceptable.
pub type TextTest = fn(&str) -> bool;

/// What a build tool reads or runs on its own, listed by the converter. The
/// core looks right before each command and does not start it when a file
/// that this run did not make is there. Paths are relative, with `/`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildGuard {
    /// Must not exist in the output folder.
    pub forbidden: Vec<String>,
    /// Must not exist in any folder above the output folder.
    pub forbidden_above: Vec<String>,
    /// Folders of the user's own settings, allowed although they are above.
    pub users_own: Vec<PathBuf>,
    /// Output files that must be on disk exactly as this run made them.
    pub exact: Vec<String>,
    /// Files the build tool writes itself, each with a test of its text.
    #[serde(skip)]
    pub vetted: Vec<(String, TextTest)>,
    /// Where the command keeps its build output, outside the output folder.
    /// The core notes whose it is, and removes its neighbours whose output
    /// folder is gone.
    pub build_output: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandOutput {
    /// `CheckCommand::name`.
    pub name: String,
    /// `None` if the command did not end by itself.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0) && !self.timed_out
    }
}

// ---- report and state ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionResult {
    pub symbol: SymbolId,
    pub source_path: String,
    pub output_path: String,
    pub status: Status,
    /// The real build ran on it. False shows as "Not checked".
    pub checked: bool,
    pub codes: Vec<Code>,
    /// Set when the LLM wrote the body.
    pub llm_model: Option<String>,
    /// Which statements of the source the body accounts for. `None`: no body
    /// was written from the source, or no account was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// What it can run into that is not converted. `None`: nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
}

/// The functions that are not converted and that a written function can
/// reach by its calls.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reach {
    /// The shortest path to each of the first ones, from the function itself
    /// to the one that is not converted.
    pub stops: Vec<Vec<String>>,
    /// How many more there are.
    #[serde(default)]
    pub more: usize,
    /// Calls on the way that could not be resolved and may stop.
    pub unknown: Vec<String>,
}

impl FunctionResult {
    /// The starting state of a hole: a stub, not checked.
    pub fn stubbed(symbol: SymbolId, source_path: &str, output_path: &str) -> Self {
        Self {
            symbol,
            source_path: source_path.into(),
            output_path: output_path.into(),
            status: Status::Manual,
            checked: false,
            codes: Vec::new(),
            llm_model: None,
            account: None,
            reach: None,
        }
    }

    /// Nothing is left to do: converted or not needed, and the build passed.
    pub fn is_green(&self) -> bool {
        self.status <= Status::Converted && self.checked && self.reach.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileResult {
    /// Source path.
    pub path: String,
    pub outputs: Vec<String>,
    pub status: Status,
    pub checked: bool,
    pub functions: Vec<FunctionResult>,
    pub diagnostics: Vec<Diagnostic>,
}

impl FileResult {
    pub fn is_green(&self) -> bool {
        self.status <= Status::Converted && self.checked
    }
}

/// `report.json`, the one source of every report view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub tool_version: String,
    pub converter: String,
    /// The run failed or was blocked, or the output does not build.
    pub failed: bool,
    pub files: Vec<FileResult>,
    pub skipped: Vec<Skipped>,
    /// Those that belong to no source file.
    pub diagnostics: Vec<Diagnostic>,
    /// Left out on purpose (build output, `.git` and so on); not skipped
    /// source.
    #[serde(default)]
    pub excluded: Vec<Skipped>,
    #[serde(default)]
    pub check: Option<CheckOutcome>,
    /// Why the check did not run.
    #[serde(default)]
    pub check_reason: Option<String>,
    #[serde(default)]
    pub check_rounds: Option<u32>,
    /// Every web route: the open ones are for the reader to check.
    #[serde(default)]
    pub routes: Vec<RouteAccess>,
    /// Files above the source folder that the build of the original reads.
    #[serde(default)]
    pub read_outside: Vec<String>,
    /// Output files the user edited; left alone.
    #[serde(default)]
    pub kept: Vec<String>,
    #[serde(default)]
    pub llm_calls: Option<u32>,
    /// How many of `llm_calls` the cache answered.
    #[serde(default)]
    pub llm_cached: Option<u32>,
    /// What to look at before the app is shared; `None` in an older report.
    #[serde(default)]
    pub sharing: Option<Sharing>,
    /// What every package of the original becomes (step B0).
    #[serde(default)]
    pub packages: Vec<PackageUse>,
    /// The functions that are not API code, each with its proof. Every other
    /// function is API code.
    #[serde(default)]
    pub apart: Vec<Apart>,
}

/// A function that is not counted as API code, and why it is certain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    pub symbol: SymbolId,
    pub group: Group,
    /// The proof, in fixed words: no text of the source.
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Web pages, a browser app, a developer's start helper, test code.
    NotApi,
    /// The new program does this by itself. Holds only for code that is
    /// otherwise left: written code is counted where it was written.
    TakenOver,
}

/// What a package of the original becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageFate {
    /// A Rust crate does the job.
    Crate,
    /// Runtime code of the new project.
    OwnCode,
    NotNeeded,
    NoEquivalent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageUse {
    pub name: String,
    /// As written; empty if the project names none.
    pub version: String,
    pub fate: PackageFate,
    /// The crate or the part of our own code.
    pub target: String,
    pub licence: String,
    pub effect: String,
}

/// The start of a warning that the report puts under "check these before you
/// share": the rest of the message is what to check.
pub const BEFORE_SHARING: &str = "check before you share: ";

/// Places in the written app to read before it is shared. No value is held.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sharing {
    /// Secrets of the source that stand in `src/`.
    #[serde(rename = "secrets")]
    pub left_in_src: Vec<WrittenSecret>,
    /// Lines that handle a secret and hold none: a setting's name, a claim, a
    /// message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handled: Vec<WrittenSecret>,
    /// Converted functions that decide who gets in.
    pub access: Vec<AccessDecision>,
    /// Source files whose values or checks could not all be read.
    pub unread: Vec<String>,
    /// The settings the converted login reads, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
}

/// A setting the written app reads. Its value is never held.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    /// As the source names it, `:` between the levels.
    pub name: String,
    pub what: String,
    /// What the written app does without it.
    pub missing: String,
}

/// A line of an output file that holds a secret of the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrittenSecret {
    pub file: String,
    pub line: u32,
    /// The name in the source that says so; `None`: it looks like one.
    pub name: Option<String>,
}

/// A converted function that decides access, at its place in the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessDecision {
    pub symbol: SymbolId,
    pub file: String,
    pub line: u32,
    /// What it does that decides access.
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOutcome {
    Passed,
    Failed,
    NotRun,
    Cancelled,
}

impl Report {
    /// 0 all green, 1 failed or blocked, 2 anything else: review, manual or
    /// not checked, source left out, an error, or nothing converted.
    pub fn exit_code(&self) -> u8 {
        let mut diagnostics = self
            .diagnostics
            .iter()
            .chain(self.files.iter().flat_map(|f| &f.diagnostics));
        let functions = || self.files.iter().flat_map(|f| &f.functions);
        // Schema code alone: nothing was converted.
        let only_not_needed =
            functions().next().is_some() && functions().all(|f| f.status == Status::NotNeeded);
        let green = !only_not_needed
            && self.files.iter().any(|f| !f.outputs.is_empty())
            && self
                .files
                .iter()
                .all(|f| f.is_green() && f.functions.iter().all(FunctionResult::is_green))
            && self.skipped.iter().all(Skipped::is_excluded_folder)
            && diagnostics.all(|d| d.severity < Severity::Manual);
        match (self.failed, green) {
            (true, _) => 1,
            (false, true) => 0,
            (false, false) => 2,
        }
    }
}

/// `state.json`: what an earlier run did, for resume and to keep user edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub tool_version: String,
    pub converter: String,
    pub options: Options,
    pub sources: Vec<SourceState>,
    pub outputs: Vec<OutputState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceState {
    pub path: String,
    pub hash: String,
    pub status: Status,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputState {
    pub path: String,
    /// Of the text the tool wrote; a different hash on disk is a user edit.
    pub hash: String,
    pub commit: Option<String>,
}
