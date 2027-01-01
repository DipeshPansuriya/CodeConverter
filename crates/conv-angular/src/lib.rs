//! Angular: detect an app and draw its graph (PLAN-V2 Track A, A0 and A1).
//! The TypeScript is read in Rust; templates are read by Angular's own compiler
//! in a small Node helper. Nothing of the project is run. No code is generated
//! yet, so [`Angular`] is a converter in name only, for `analyze`.

mod detect;
mod graph;
mod helper;
pub mod react;
mod source;
#[cfg(test)]
mod tests;

use std::path::Path;

use conv_core::convert::Converter;
use conv_core::model::{
    CheckCommand, CommandOutput, Detection, Diagnostic, Draft, FileIndex, Hole, LlmReply, Options,
    Outcome, OutputFile, Patch, Plan, Project, Severity, Skipped, SourceFile,
};

pub use detect::{App, detect};
pub use graph::{Analysis, analyze};

/// Said wherever a conversion of Angular is asked for.
pub const NOT_READY: &str = "converting Angular is not ready yet";

pub struct Angular;

fn refused() -> Vec<Diagnostic> {
    vec![Diagnostic::new(Severity::Error, NOT_READY)]
}

/// Test code is not part of the app.
fn test_code(path: &str) -> bool {
    path.ends_with(".spec.ts")
        || path.ends_with("test-setup.ts")
        || path.split('/').any(|p| p == "e2e" || p == "tests")
}

/// The TypeScript files of the app, and those left out with the reason.
pub(crate) fn sources(project: &Project, app: &App) -> (Vec<String>, Vec<Skipped>) {
    let (mut own, mut left) = (Vec::new(), Vec::new());
    for file in &project.files {
        let path = &file.path;
        if !path.starts_with(&app.folder) || !path.ends_with(".ts") || path.ends_with(".d.ts") {
            continue;
        }
        if test_code(path) {
            left.push(Skipped {
                path: path.clone(),
                reason: "test code, left out".into(),
            });
        } else {
            own.push(path.clone());
        }
    }
    (own, left)
}

impl Converter for Angular {
    fn id(&self) -> &'static str {
        "frontend-angular"
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        let app = detect(project)?;
        let (sources, skipped) = sources(project, &app);
        Some(Detection {
            converter: self.id().into(),
            summary: format!("Angular {} app", app.version),
            evidence: vec![format!(
                "{}package.json: depends on @angular/core",
                app.folder
            )],
            sources,
            skipped,
        })
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        Outcome {
            value: FileIndex {
                path: file.path.clone(),
                language: graph::LANGUAGE.into(),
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
