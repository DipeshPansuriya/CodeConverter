//! FastAPI to Axum. Everything is made from the whole project at once, when the
//! settings are read; `scaffold` and `convert` hand it out.

mod access;
pub(in crate::python) mod database;
mod login;
pub(super) mod models;
mod routes;
mod settings;
mod surface;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use conv_core::convert::Converter;
use conv_core::model::{
    CheckCommand, Code, CommandOutput, Detection, Diagnostic, Draft, FileIndex, FunctionResult,
    Hole, LlmReply, Options, Outcome, OutputFile, Part, Patch, Plan, Project, Severity, SourceFile,
    Span, Status, Symbol, SymbolId, SymbolKind,
};

use crate::rustgen as target;

use super::index::{self, Index};
use super::rules::Rules;
use super::{Python, analyze, detect};
use models::{Models, one};

const RUNTIME: &str = include_str!("conv_py.rs");

/// What was made from the project.
#[derive(Default)]
struct App {
    fixed: Vec<(String, String)>,
    /// By source path.
    symbols: BTreeMap<String, Vec<Symbol>>,
    drafts: BTreeMap<String, Draft>,
    notes: Vec<String>,
    /// A converted function reads the database.
    reads: bool,
    /// A route checks a login.
    login: bool,
}

/// The converter of one FastAPI project.
#[derive(Default)]
pub struct PythonApp {
    made: Mutex<App>,
}

/// `app/api/users.py` as `py_app_api_users`.
fn module_name(path: &str, taken: &mut BTreeSet<String>) -> String {
    let plain: String = path
        .trim_end_matches(".py")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let mut name = format!("py_src_{plain}");
    while !taken.insert(name.clone()) {
        name.push('_');
    }
    name
}

/// Pydantic 2, by what the project imports or pins.
fn pydantic_two(project: &Project) -> bool {
    project.files.iter().any(|f| {
        let name = f.path.rsplit('/').next().unwrap_or("");
        let source = name.ends_with(".py")
            && (f.text.contains("pydantic_settings") || f.text.contains("model_config"));
        let pinned = (name.starts_with("requirements") || name == "pyproject.toml")
            && f.text.lines().any(|l| {
                let l = l.replace([' ', '"', '\''], "");
                l.starts_with("pydantic-settings") || l.starts_with("pydantic==2")
            });
        source || pinned
    })
}

fn build(project: &Project) -> App {
    let (paths, _) = detect::sources(project);
    let wanted: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    let mut files: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| wanted.contains(f.path.as_str()))
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let parsed = index::parse(&files);
    let index = Index::new(&parsed);
    let mut app = App::default();

    // Every function has an id and a Rust place.
    let mut taken = BTreeSet::new();
    let module_of: Vec<String> = index
        .modules
        .iter()
        .map(|m| module_name(&m.file.path, &mut taken))
        .collect();
    let mut paths_of = BTreeMap::new();
    let mut names_of = Vec::new();
    let mut counts: BTreeMap<(usize, &str), u32> = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (at, f) in index.functions.iter().enumerate() {
        let n = counts.entry((f.module, f.qualified.as_str())).or_default();
        *n += 1;
        let path = &index.modules[f.module].file.path;
        let id = SymbolId::new(path, &f.qualified, *n);
        let mut name: String = f
            .qualified
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            name = format!("f{name}");
        }
        while !used.insert((f.module, name.clone())) {
            name.push('_');
        }
        let name = crate::rustgen::ident(&name);
        paths_of.insert(at, format!("crate::{}::{name}", module_of[f.module]));
        let text = &index.modules[f.module].file.text;
        let start = f.body.parent().unwrap_or(f.body);
        let line =
            |byte: usize| u32::try_from(text[..byte].matches('\n').count() + 1).unwrap_or(u32::MAX);
        let span = Span {
            start_byte: start.start_byte(),
            end_byte: start.end_byte(),
            start_line: line(start.start_byte()),
            end_line: line(start.end_byte()),
        };
        app.symbols.entry(path.clone()).or_default().push(Symbol {
            id: id.clone(),
            name: f.qualified.clone(),
            kind: if f.class.is_some() {
                SymbolKind::Method
            } else {
                SymbolKind::Function
            },
            parent: None,
            namespace: index.modules[f.module].name.clone(),
            type_name: None,
            type_params: Vec::new(),
            params: Vec::new(),
            modifiers: Vec::new(),
            attributes: Vec::new(),
            bases: Vec::new(),
            span,
        });
        names_of.push((id, name, span));
    }

    let two = pydantic_two(project);
    let mut models = Models::new(&index, two);
    let mut reader = Models::new(&index, two);
    let settings = settings::file(&mut reader);
    let handlers = access::handlers(&index);
    let table = analyze::route_table(&index);
    let database = database::Database::read(project, &index);
    let project_of = routes::Project {
        index: &index,
        handlers: &handlers,
        closed: access::project_closed(&index)
            .or_else(|| surface::unknown(project, &index))
            .or_else(|| (!access::routes_reviewed()).then(|| access::UNDER_REVIEW.to_owned())),
        database: &database,
        source: project,
    };
    let mut rules = Rules {
        models: &models,
        paths: &paths_of,
        done: BTreeMap::new(),
        http_errors: handlers.http.is_some(),
        database: &database,
    };
    let mut served = BTreeSet::new();
    let made = routes::routes(&project_of, &table, &mut rules, &mut reader, &mut served);

    // Every function: converted, or a stub with the reason.
    let mut mods = BTreeSet::new();
    let mut reads = false;
    for (at, f) in index.functions.iter().enumerate() {
        let (id, name, span) = &names_of[at];
        let path = index.modules[f.module].file.path.clone();
        let output = format!("src/{}.rs", module_of[f.module]);
        mods.insert(module_of[f.module].clone());
        let what = one(&f.qualified);
        let origin = format!("{}:{}-{}", one(&path), span.start_line, span.end_line);
        let result = if !f.decorators.is_empty() && !served.contains(&at) {
            Err("a decorated function that no open route runs".to_owned())
        } else {
            rules.function(at)
        };
        let message = format!("BE-X001: {what} not converted")
            .replace('{', "(")
            .replace('}', ")");
        let stub = format!(
            "\n// BE-X001: not converted. source: {origin}\npub fn {name}() -> ! {{\n    unimplemented!({message:?})\n}}\n"
        );
        let mut function = FunctionResult::stubbed(id.clone(), &path, &output);
        let text = match result {
            Ok(done) => {
                function.status = Status::Converted;
                let params: Vec<String> = done
                    .params
                    .iter()
                    .map(|(n, ty)| {
                        format!("{}: {}", crate::rustgen::ident(n), models.rust(ty, false))
                    })
                    .collect();
                let mut params = params;
                if done.session {
                    params.insert(0, "session: &mut crate::conv_db::Session".to_owned());
                    reads = true;
                }
                let word = if done.asynchronous { "async " } else { "" };
                format!(
                    "\n// source: {origin}\npub {word}fn {name}({}) -> Result<{}, crate::conv_py::Stop> {{\n{}}}\n",
                    params.join(", "),
                    models.rust(&done.returns, false),
                    done.body
                )
            }
            Err(why) => {
                function.codes = vec![Code::new("BE-X001")];
                format!("\n// {}{stub}", one(&why))
            }
        };
        let draft = app.drafts.entry(path.clone()).or_insert_with(|| Draft {
            files: vec![OutputFile::text(
                &output,
                format!("//! Functions of {}.\n", one(&path)),
            )],
            holes: Vec::new(),
            functions: Vec::new(),
            routes: Vec::new(),
        });
        draft.files[0]
            .parts
            .push(Part::function(id.clone(), text, stub));
        draft.functions.push(function);
    }
    for (file, route) in made.routes {
        app.drafts
            .entry(file)
            .or_insert_with(|| Draft {
                files: Vec::new(),
                holes: Vec::new(),
                functions: Vec::new(),
                routes: Vec::new(),
            })
            .routes
            .push(route);
    }

    app.notes = notes(project, &names_of.len());
    let name_mods: Vec<String> = mods.into_iter().map(|m| format!("mod {m};\n")).collect();
    let main = format!(
        "mod conv_py;\nmod py_models;\nmod py_settings;\n{}",
        name_mods.concat()
    );
    let made_login = made.login;
    app.fixed = vec![
        ("main".to_owned(), main),
        ("src/conv_py.rs".to_owned(), RUNTIME.to_owned()),
        ("src/conv_routes.rs".to_owned(), made.file),
        ("src/py_models.rs".to_owned(), models.file()),
        ("src/py_settings.rs".to_owned(), settings),
    ];
    let guarded = made_login.is_some();
    if let Some(rule) = made_login {
        app.fixed[0].1.push_str("mod py_login;\n");
        app.fixed.push((
            "src/py_login.rs".to_owned(),
            login::RUNTIME.to_owned() + &rule,
        ));
        app.login = true;
    }
    if reads || guarded {
        app.reads = true;
        let module = target::database_module("postgres") + database::EXTENSION;
        app.fixed[0].1.push_str("mod conv_db;\nmod py_db;\n");
        app.fixed.push((target::DATABASE_FILE.to_owned(), module));
        app.fixed
            .push(("src/py_db.rs".to_owned(), database::RUNTIME.to_owned()));
    }
    let _ = &mut models;
    app
}

/// What the report says about the whole project.
fn notes(project: &Project, _functions: &usize) -> Vec<String> {
    let mut notes = Vec::new();
    let graph = analyze::analyze(project).value;
    let tables: BTreeSet<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.id.starts_with("t:") || n.id.starts_with("table:"))
        .map(|n| n.id.as_str())
        .collect();
    let touching: BTreeSet<&str> = graph
        .edges
        .iter()
        .filter(|e| tables.contains(e.to.as_str()) && e.from.starts_with("f:"))
        .map(|e| e.from.trim_start_matches("f:"))
        .collect();
    if !touching.is_empty() {
        notes.push(format!(
            "Functions that touch a table ({}): {}. Only reads are converted; the rest are stubs with the reason.",
            touching.len(),
            touching.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    let migrations: Vec<&str> = project
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| {
            p.ends_with(".py") && (p.contains("migrations/") || p.contains("alembic/versions/"))
        })
        .collect();
    if !migrations.is_empty() {
        notes.push(format!(
            "Migrations are left out; no table is created or changed: {}.",
            migrations.join(", ")
        ));
    }
    notes.push(
        "The answers to a wrong input follow the documentation of FastAPI and pydantic 1: \
         UNVERIFIED against the running Python app. CORS, start-up jobs, the documentation \
         pages and the redirect of a slash at the end are not converted."
            .into(),
    );
    notes
}

impl PythonApp {
    fn made(&self) -> std::sync::MutexGuard<'_, App> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Converter for PythonApp {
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
                symbols: self
                    .made()
                    .symbols
                    .get(&file.path)
                    .cloned()
                    .unwrap_or_default(),
                settings: Default::default(),
            },
            diagnostics: Vec::new(),
        }
    }
    fn settings(&self, project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
        *self.made() = build(project);
        BTreeMap::new()
    }
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        Outcome {
            value: Plan {
                options: opts.clone(),
                files: files.to_vec(),
                names: Default::default(),
                batches: vec![files.iter().map(|f| f.path.clone()).collect()],
            },
            diagnostics: Vec::new(),
        }
    }
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>> {
        let app = self.made();
        let name = target::package_name(&plan.options.name);
        let mut mods = String::new();
        let mut files = Vec::new();
        for (path, text) in &app.fixed {
            match path.as_str() {
                "main" => mods = text.clone(),
                _ => files.push(OutputFile::text(path, text.clone())),
            }
        }
        let drafted: Vec<String> = app
            .drafts
            .values()
            .flat_map(|d| d.files.iter().map(|f| f.path.clone()))
            .collect();
        let written = ["src/main.rs", "src/conv_runtime.rs"]
            .into_iter()
            .chain(files.iter().map(|f| f.path.as_str()))
            .chain(drafted.iter().map(String::as_str));
        let front = target::front_module(written);
        let mut crates = if app.reads {
            target::database_dependencies("postgres").to_owned()
        } else {
            String::new()
        };
        if app.login {
            let common = target::cargo_toml(&name, &crates);
            for line in login::DEPENDENCIES {
                let package = line.split('=').next().unwrap_or(line);
                if !common.lines().any(|l| l.starts_with(package)) {
                    crates.push_str(line);
                }
            }
        }
        files.insert(
            0,
            OutputFile::text("Cargo.toml", target::cargo_toml(&name, &crates)),
        );
        // uvicorn's own port.
        files.insert(
            1,
            OutputFile::text("src/main.rs", target::main_rs(&mods, 8000)),
        );
        files.insert(2, OutputFile::text("src/conv_runtime.rs", target::RUNTIME));
        files.insert(3, OutputFile::text(target::FRONT_FILE, front));
        let diagnostics = app
            .notes
            .iter()
            .map(|n| Diagnostic::new(Severity::Warning, n.clone()))
            .collect();
        Outcome {
            value: files,
            diagnostics,
        }
    }
    fn convert(&self, file: &SourceFile, _index: &FileIndex, _plan: &Plan) -> Outcome<Draft> {
        let draft = self.made().drafts.get(&file.path).cloned();
        Outcome {
            value: draft.unwrap_or_else(|| Draft {
                files: Vec::new(),
                holes: Vec::new(),
                functions: Vec::new(),
                routes: Vec::new(),
            }),
            diagnostics: Vec::new(),
        }
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        Python.accept(hole, reply)
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        target::checks(out)
    }
    fn diagnostics(&self, output: &CommandOutput, plan: &Plan) -> Vec<Diagnostic> {
        target::diagnostics(output, plan)
    }
}
