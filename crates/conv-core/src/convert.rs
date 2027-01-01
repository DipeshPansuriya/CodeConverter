//! The interfaces between the core, the converters and the parallel lanes
//! (PLAN.md 3.3).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::model::{
    Apart, CheckCommand, CommandOutput, Detection, Diagnostic, Draft, FileIndex, Hole, Literal,
    LlmReply, Options, Outcome, OutputFile, PackageUse, Patch, Plan, Project, Reach, RouteAccess,
    Setting, SourceFile, SymbolId,
};

/// One source language to one target. Implementations do not panic, do not
/// write files and do not start processes.
pub trait Converter: Send + Sync {
    /// For example `backend-csharp`.
    fn id(&self) -> &'static str;
    fn detect(&self, project: &Project) -> Option<Detection>;
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex>;
    /// Project facts by source path, which no single source file shows. The
    /// core puts them into `FileIndex::settings`. The key `unread` says what
    /// could not be read; the report shows each such text once.
    fn settings(&self, _project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
        BTreeMap::new()
    }
    /// The functions that are not API code. Only what the project proves; an
    /// unsure one is left out.
    fn apart(&self, _project: &Project, _files: &[FileIndex]) -> Vec<Apart> {
        Vec::new()
    }
    /// Every package the project uses, and what it becomes.
    fn packages(&self, _project: &Project) -> Vec<PackageUse> {
        Vec::new()
    }
    /// Name map and ordered batches.
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan>;
    /// The project files that belong to no single source file.
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>>;
    /// Output files by rules, plus holes for the LLM.
    fn convert(&self, file: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft>;
    /// The last look at the output before the first file is written; `Err`
    /// says what is refused, and the run stops.
    fn vet(&self, _files: &[OutputFile]) -> Result<(), String> {
        Ok(())
    }
    /// After the build: a route that is `open` and runs no converted code is
    /// taken out of the open ones. `files` are as written; what is in `kept`
    /// is the user's. Never sets `open`.
    fn settle_routes(
        &self,
        _plan: &Plan,
        _files: &[OutputFile],
        _kept: &[String],
        _routes: &mut [RouteAccess],
    ) {
    }
    /// The functions of the written output that can reach, by their calls, one
    /// that is not converted. `files` are as written; what is in `kept` is the
    /// user's.
    fn reach(&self, _files: &[OutputFile], _kept: &[String]) -> BTreeMap<SymbolId, Reach> {
        BTreeMap::new()
    }
    /// The functions of the written output that write to a database and can
    /// still reach a part that is not converted: they would stop half way, so
    /// each is made a stub too. `files` are as written; what is in `kept` is
    /// the user's.
    fn halfway(&self, _files: &[OutputFile], _kept: &[String]) -> Vec<SymbolId> {
        Vec::new()
    }
    /// The functions of the written output that read who calls and do not use
    /// it: the source decided by it who may do what. Each is made a stub.
    fn unread_caller(&self, _files: &[OutputFile], _kept: &[String]) -> Vec<SymbolId> {
        Vec::new()
    }
    /// Every literal of a source file, to find secrets in the output and to
    /// keep them out of messages. `false`: not all of the file was read.
    fn literals(&self, _file: &SourceFile) -> (Vec<Literal>, bool) {
        (Vec::new(), false)
    }
    /// The settings the written login reads, told from the written files.
    fn login_settings(&self, _files: &[OutputFile]) -> Vec<Setting> {
        Vec::new()
    }
    /// The functions of a file that decide who gets in (answer 401 or 403,
    /// compare with a fixed value, read the user, token or role), each with
    /// what it does. `None`: this converter cannot tell.
    fn access_decisions(
        &self,
        _file: &SourceFile,
        _index: &FileIndex,
    ) -> Option<Vec<(SymbolId, String)>> {
        None
    }
    /// Checks a reply and turns it into the new text of the function.
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>>;
    /// The core runs these in order.
    fn checks(&self, out: &Path) -> Vec<CheckCommand>;
    /// Reads check output; locations are relative to the output folder.
    fn diagnostics(&self, output: &CommandOutput, plan: &Plan) -> Vec<Diagnostic>;
}

/// The local LLM, as the verify loop and the pipeline see it.
pub trait Llm: Send + Sync {
    /// `errors` is empty on the first try; on a retry it says what was wrong.
    /// Once `cancel` is true it returns [`LlmError::Cancelled`] within about a
    /// second, also while the model is still working.
    fn complete(
        &self,
        hole: &Hole,
        errors: &[Diagnostic],
        cancel: &AtomicBool,
    ) -> Result<LlmAnswer, LlmError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmAnswer {
    pub reply: LlmReply,
    pub model: String,
    pub cached: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("no local LLM answers: {0}")]
    Unavailable(String),
    #[error("the LLM did not answer in time")]
    Timeout,
    #[error("the LLM reply is not usable: {0}")]
    BadReply(String),
    /// Non-loopback URL or a cloud model.
    #[error("refused: {0}")]
    Refused(String),
    #[error("cancelled")]
    Cancelled,
}

/// The output folder; the only way the core writes. Paths are relative to it.
pub trait OutputStore: Send + Sync {
    /// `None` if the file does not exist.
    fn read(&self, path: &str) -> Result<Option<String>, StoreError>;
    /// Atomic. Refuses paths outside the folder and files the user edited.
    fn write(&self, path: &str, content: &str) -> Result<(), StoreError>;
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0} is outside the output folder")]
    Outside(String),
    #[error("{0} was edited by hand and is kept")]
    UserEdited(String),
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}
