//! Python: detect, index and graph a FastAPI project, and write it in Rust
//! (PLAN-V2 Phase 7). Read only: nothing of the source is run. [`Python`] is
//! the converter of `analyze`; [`PythonApp`] the one of `convert`.

mod analyze;
#[cfg(test)]
mod convert_tests;
mod data;
mod detect;
mod index;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod review_tests;
mod rules;
mod rustgen;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unmatched_tests;

use std::path::Path;

use conv_core::convert::Converter;
use conv_core::model::{
    CheckCommand, CommandOutput, Detection, Diagnostic, Draft, FileIndex, Hole, LlmReply, Options,
    Outcome, OutputFile, Patch, Plan, Project, Severity, SourceFile,
};

pub use analyze::analyze;
pub use detect::{Framework, framework};
pub use rustgen::PythonApp;

/// Said by the converter that only reads.
const NOT_READY: &str = "this converter only reads Python";

pub struct Python;

fn refused() -> Vec<Diagnostic> {
    vec![Diagnostic::new(Severity::Error, NOT_READY)]
}

impl Converter for Python {
    fn id(&self) -> &'static str {
        "backend-python"
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        detect::detect(project)
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        Outcome {
            value: FileIndex {
                path: file.path.clone(),
                language: index::LANGUAGE.into(),
                source_hash: file.hash.clone(),
                imports: Vec::new(),
                symbols: Vec::new(),
                settings: Default::default(),
            },
            diagnostics: refused(),
        }
    }
    fn plan(&self, _files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        Outcome {
            value: Plan {
                options: opts.clone(),
                files: Vec::new(),
                names: Default::default(),
                batches: Vec::new(),
            },
            diagnostics: refused(),
        }
    }
    fn scaffold(&self, _plan: &Plan) -> Outcome<Vec<OutputFile>> {
        Outcome {
            value: Vec::new(),
            diagnostics: refused(),
        }
    }
    fn convert(&self, _file: &SourceFile, _index: &FileIndex, _plan: &Plan) -> Outcome<Draft> {
        Outcome {
            value: Draft {
                files: Vec::new(),
                holes: Vec::new(),
                functions: Vec::new(),
                routes: Vec::new(),
            },
            diagnostics: refused(),
        }
    }
    fn accept(&self, _hole: &Hole, _reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        Err(refused())
    }
    fn checks(&self, _out: &Path) -> Vec<CheckCommand> {
        Vec::new()
    }
    fn diagnostics(&self, _output: &CommandOutput, _plan: &Plan) -> Vec<Diagnostic> {
        refused()
    }
}
