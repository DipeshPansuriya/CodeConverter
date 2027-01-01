//! C# ASP.NET to Rust Axum. This file only wires the trait to the modules.

mod accept;
mod actions;
#[cfg(test)]
mod actions_tests;
mod analyze;
mod appsettings;
mod data;
mod detect;
#[cfg(test)]
mod discovery_tests;
mod endpoints_fast;
mod gate;
#[cfg(test)]
mod gate_tests;
mod hosts;
mod index;
mod lexical;
#[cfg(test)]
mod limit_tests;
mod mapped;
mod msbuild;
#[cfg(test)]
mod naming_tests;
mod packages;
#[cfg(test)]
mod route_convert_tests;
mod rules;
mod syntax;

pub use analyze::analyze;

/// The classes made for each `T` of a generic repository, over the program that
/// is converted: the conversion and the graph both ask here, so that each made
/// function that is counted has its box.
fn made_classes(project: &Project) -> (data::generics::Closed, BTreeMap<String, String>) {
    let Some(found) = detect::detect(project) else {
        return Default::default();
    };
    let split = hosts::split(project, &found);
    let seen = split.as_ref().map_or(project, |s| &s.view);
    let held: BTreeSet<&str> = seen.files.iter().map(|f| f.path.as_str()).collect();
    let sources = found.sources.iter();
    let here: Vec<String> = sources
        .filter(|s| held.contains(s.as_str()))
        .cloned()
        .collect();
    data::generics::expand(seen, &here)
}
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use conv_core::convert::Converter;
use conv_core::model::{
    Apart, BEFORE_SHARING, CheckCommand, CommandOutput, Detection, Diagnostic, Draft, FileIndex,
    FunctionResult, Hole, Literal, LlmReply, Options, Outcome, OutputFile, PackageUse, Patch, Plan,
    Project, Reach, RouteAccess, Setting, Severity, SourceFile, Status, Symbol, SymbolId,
    SymbolKind,
};

use crate::rustgen;

pub struct CSharp;

impl Converter for CSharp {
    fn id(&self) -> &'static str {
        "backend-csharp"
    }
    fn detect(&self, project: &Project) -> Option<Detection> {
        detect::detect(project)
    }
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex> {
        index::index(file)
    }
    fn apart(&self, project: &Project, files: &[FileIndex]) -> Vec<Apart> {
        rules::apart(project, files)
    }
    fn packages(&self, project: &Project) -> Vec<PackageUse> {
        packages::used(project)
    }
    fn settings(&self, project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut settings = detect::settings(project);
        // Several programs (2.13k): the new app is one of them. All that is
        // asked of the project is then asked of what that one is built from.
        let found = detect::detect(project);
        let split = found
            .as_ref()
            .and_then(|found| hosts::split(project, found));
        let seen = split.as_ref().map_or(project, |s| &s.view);
        let here: Option<Vec<String>> = found.as_ref().map(|found| {
            let held: BTreeSet<&str> = seen.files.iter().map(|f| f.path.as_str()).collect();
            let sources = found.sources.iter();
            sources
                .filter(|s| held.contains(s.as_str()))
                .cloned()
                .collect()
        });
        // One answer for the whole project: the routes may open, or why not.
        let judged = gate::judge(seen);
        // Another program that may stand in front closes every route (2.13k).
        let front = hosts::front(project, split.as_ref().map(|s| s.main.as_str()));
        let behind = front.is_none().then(|| hosts::behind(project)).flatten();
        let (key, value) = match front.or(judged.closed) {
            None => ("routes", "open".to_owned()),
            Some(why) => ("routes_closed", why),
        };
        let port = detect::port(seen);
        let hosts = match appsettings::allowed_hosts(seen) {
            Ok(appsettings::Hosts::Only(names)) => Some(names.join(";")),
            _ => None,
        };
        // The mappings are read over the whole project, and kept once.
        if let (Some(found), Some(here)) = (&found, &here) {
            let kept = here.iter().find(|s| settings.contains_key(*s));
            // Every mapping is listed; the checks put on controller routes are
            // those of the converted program.
            let mut mapped = mapped::of(project, &found.sources);
            if split.is_some() {
                mapped.controllers = mapped::of(seen, here).controllers;
            }
            let table = serde_json::to_string(&mapped);
            if let (Some(kept), Ok(table)) = (kept.cloned(), table)
                && let Some(facts) = settings.get_mut(&kept)
            {
                facts.insert(rustgen::MAPPED.to_owned(), table);
            }
        }
        // What returns a copy, and who changes it: over the whole project too.
        if let Some(here) = &here {
            let table = rules::copies(seen, here);
            let kept = here.iter().find(|s| settings.contains_key(*s));
            if !table.returned.is_empty()
                && let (Some(kept), Ok(table)) = (kept.cloned(), serde_json::to_string(&table))
                && let Some(facts) = settings.get_mut(&kept)
            {
                facts.insert(rules::COPIES.to_owned(), table);
            }
        }
        let pipeline = rules::pipeline(seen);
        let held = pipeline.blocked.clone();
        // What the program registers, read over the whole project.
        if let Some(here) = &here {
            let table = rules::registrations(seen, here);
            let kept = here.iter().find(|s| settings.contains_key(*s));
            if let (Some(kept), Ok(table)) = (kept.cloned(), serde_json::to_string(&table))
                && let Some(facts) = settings.get_mut(&kept)
            {
                facts.insert(rules::WIRING.to_owned(), table);
            }
        }
        // What two types of one name are told apart by.
        if let Ok(names) = serde_json::to_string(&data::names::Seen::of_project(seen)) {
            for facts in settings.values_mut() {
                facts.insert(data::names::NAMES.to_owned(), names.clone());
            }
        }
        // One class for each `T` a generic repository is used with (2.15c).
        if here.is_some() {
            let (table, texts) = made_classes(project);
            if table != Default::default()
                && let Ok(table) = serde_json::to_string(&table)
            {
                for facts in settings.values_mut() {
                    facts.insert(data::generics::GENERICS.to_owned(), table.clone());
                }
            }
            for (path, text) in texts {
                if let Some(facts) = settings.get_mut(&path) {
                    facts.insert(data::generics::EXPANDED.to_owned(), text);
                }
            }
        }
        // What stands around every request, over the files of the web app.
        let around = found.as_ref().zip(here.as_ref()).and_then(|(found, here)| {
            let files = here.iter().cloned().collect();
            let mut around = rules::application(seen, &files, pipeline, &settings);
            if let Some(split) = &split {
                let files = found.sources.iter().cloned().collect();
                let every = rules::pipeline(project);
                around.every_step = rules::application(project, &files, every, &settings).steps;
                around.elsewhere = split.elsewhere.clone();
            }
            serde_json::to_string(&around).ok()
        });
        // The token writer and the password hasher, only beside a converted login.
        let token = around.as_deref().and_then(rules::token_of);
        let database = data::database(seen);
        let model = data::facts(project);
        for facts in settings.values_mut() {
            if let Some(model) = &model {
                facts.insert(data::query::MODEL.to_owned(), model.clone());
            }
            if let Some(dialect) = database {
                facts.insert(rustgen::DATABASE.to_owned(), dialect.to_owned());
            }
            if let Some(token) = &token {
                facts.insert(rules::TOKEN.to_owned(), token.clone());
            }
            if let Some(around) = &around {
                if rules::cors_any(around) {
                    facts.insert(rustgen::CORS.to_owned(), "any".to_owned());
                }
                facts.insert(rules::AROUND.to_owned(), around.clone());
            }
            if let Some(held) = &held {
                facts.insert(rules::BEHAVIOURS.to_owned(), held.clone());
            }
            facts.insert(key.to_owned(), value.clone());
            if let Some(behind) = &behind {
                facts.insert(hosts::BEHIND_FACT.to_owned(), behind.clone());
            }
            if !judged.outside.is_empty() {
                facts.insert("outside".to_owned(), judged.outside.join("\n"));
            }
            if let Some(hosts) = &hosts {
                facts.insert(rustgen::HOSTS.to_owned(), hosts.clone());
            }
            if let Some(port) = port {
                facts.insert("port".to_owned(), port.to_string());
            }
        }
        if let Some(split) = &split {
            for (path, why) in &split.elsewhere {
                if let Some(facts) = settings.get_mut(path) {
                    facts.remove("routes");
                    facts.insert("routes_closed".to_owned(), why.clone());
                }
            }
            if let Some(facts) = settings.get_mut(&split.program) {
                let named = format!("{}|{}", split.main, split.others.join("`, `"));
                facts.insert(hosts::MAIN.to_owned(), named);
            }
        }
        // A getter that stays a stub: its class must not be written as JSON.
        let unready = self.unready_getters(project, &settings);
        if !unready.is_empty() {
            for facts in settings.values_mut() {
                facts.insert(rules::UNREADY.to_owned(), unready.join("\n"));
            }
        }
        // What a saving body may call after its save must be all there.
        let ready = self.ready_classes(project, &settings);
        if !ready.is_empty() {
            for facts in settings.values_mut() {
                facts.insert(rules::READY.to_owned(), ready.join("\n"));
            }
        }
        settings
    }
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
        // The classes made of templates are indexed like any other.
        let mut files = files.to_vec();
        for index in &mut files {
            let Some(text) = index.settings.get(data::generics::EXPANDED) else {
                continue;
            };
            let longer = SourceFile::new(index.path.clone(), text.clone());
            let held: BTreeSet<SymbolId> = index.symbols.iter().map(|s| s.id.clone()).collect();
            let made = index::index(&longer).value.symbols;
            index
                .symbols
                .extend(made.into_iter().filter(|s| !held.contains(&s.id)));
        }
        let files = files.as_slice();
        let mut plan = rustgen::plan(files, opts);
        let left = files
            .iter()
            .find_map(|f| f.settings.get(data::generics::GENERICS))
            .and_then(|t| serde_json::from_str::<data::generics::Closed>(t).ok());
        for note in left.into_iter().flat_map(|c| c.notes) {
            let note = format!("specification not converted: {note}");
            plan.diagnostics
                .push(Diagnostic::new(Severity::Warning, note));
        }
        let named = files.iter().find_map(|f| f.settings.get(hosts::MAIN));
        plan.diagnostics
            .extend(named.map(String::as_str).map(hosts::told));
        let behind = files
            .iter()
            .find_map(|f| f.settings.get(hosts::BEHIND_FACT));
        plan.diagnostics.extend(
            behind.map(|b| Diagnostic::new(Severity::Warning, format!("{BEFORE_SHARING}{b}"))),
        );
        plan
    }
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>> {
        rustgen::scaffold(plan)
    }
    fn convert(&self, file: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft> {
        rules::convert(file, index, plan)
    }
    fn literals(&self, file: &SourceFile) -> (Vec<Literal>, bool) {
        rules::source_literals(file)
    }
    fn access_decisions(
        &self,
        file: &SourceFile,
        index: &FileIndex,
    ) -> Option<Vec<(SymbolId, String)>> {
        Some(rules::access_decisions(file, index))
    }
    fn login_settings(&self, files: &[OutputFile]) -> Vec<Setting> {
        rules::login_settings(files)
    }
    fn settle_routes(
        &self,
        plan: &Plan,
        files: &[OutputFile],
        kept: &[String],
        routes: &mut [RouteAccess],
    ) {
        rules::settle_routes(plan, files, kept, routes);
    }
    fn reach(&self, files: &[OutputFile], kept: &[String]) -> BTreeMap<SymbolId, Reach> {
        crate::rustgen::reach::Calls::of(files, kept).all()
    }
    fn halfway(&self, files: &[OutputFile], kept: &[String]) -> Vec<SymbolId> {
        crate::rustgen::reach::Calls::of(files, kept).halfway(files)
    }
    fn unread_caller(&self, files: &[OutputFile], kept: &[String]) -> Vec<SymbolId> {
        crate::rustgen::reach::Calls::of(files, kept).unread_caller(files)
    }
    fn vet(&self, files: &[OutputFile]) -> Result<(), String> {
        few_enough(files)?;
        files.iter().try_for_each(|file| {
            conv_core::stop::point();
            vet(file)
        })
    }
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
        accept::accept(hole, reply)
    }
    fn checks(&self, out: &Path) -> Vec<CheckCommand> {
        rustgen::checks(out)
    }
    fn diagnostics(&self, output: &CommandOutput, plan: &Plan) -> Vec<Diagnostic> {
        rustgen::diagnostics(output, plan)
    }
}

impl CSharp {
    /// `Namespace.Class.Property` of each getter the rules leave as a stub.
    /// The files that declare one are converted once more to know which.
    fn unready_getters(
        &self,
        project: &Project,
        settings: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Vec<String> {
        let getter = |index: &FileIndex| {
            index
                .symbols
                .iter()
                .any(|s| s.kind == SymbolKind::Accessor && s.name == "get")
        };
        let mut unready = Vec::new();
        for (_, functions) in self.converted(project, settings, getter) {
            for function in functions {
                let name = rules::qualified(&function.symbol).strip_suffix(".get");
                if let Some(name) = name.filter(|_| function.status == Status::Manual) {
                    unready.push(name.to_owned());
                }
            }
        }
        unready.sort();
        unready
    }

    /// Of the classes `data/reader.rs` and `data/service.rs` took, those whose
    /// every method is converted.
    fn ready_classes(
        &self,
        project: &Project,
        settings: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Vec<String> {
        let facts: Option<data::query::Facts> = settings
            .values()
            .find_map(|f| f.get(data::query::MODEL))
            .and_then(|text| serde_json::from_str(text).ok());
        let Some(facts) = facts.filter(|f| !f.readers.is_empty()) else {
            return Vec::new();
        };
        let wanted: BTreeSet<&str> = facts
            .readers
            .iter()
            .map(|r| r.class.as_str())
            .chain(facts.mappers.iter().map(String::as_str))
            .chain(facts.apart.iter().map(String::as_str))
            .collect();
        let class = |s: &&Symbol| s.kind == SymbolKind::Class && wanted.contains(s.name.as_str());
        let declares = |index: &FileIndex| index.symbols.iter().any(|s| class(&s));
        let mut ready = Vec::new();
        for (index, functions) in self.converted(project, settings, declares) {
            for one in index.symbols.iter().filter(class) {
                let whole = index
                    .symbols
                    .iter()
                    .filter(|m| m.kind == SymbolKind::Method && m.parent.as_ref() == Some(&one.id))
                    .all(|m| {
                        functions
                            .iter()
                            .any(|f| f.symbol == m.id && f.status != Status::Manual)
                    });
                if whole {
                    ready.push(one.name.clone());
                }
            }
        }
        ready.sort();
        ready
    }

    /// The files `wanted` picks, converted ahead of the run.
    fn converted(
        &self,
        project: &Project,
        settings: &BTreeMap<String, BTreeMap<String, String>>,
        wanted: impl Fn(&FileIndex) -> bool,
    ) -> Vec<(FileIndex, Vec<FunctionResult>)> {
        let Some(found) = detect::detect(project) else {
            return Vec::new();
        };
        let indexes: Vec<(&SourceFile, FileIndex)> = project
            .files
            .iter()
            .filter(|f| found.sources.contains(&f.path))
            .map(|file| {
                let mut index = self.index(file).value;
                index.settings = settings.get(&file.path).cloned().unwrap_or_default();
                (file, index)
            })
            .collect();
        if !indexes.iter().any(|(_, index)| wanted(index)) {
            return Vec::new();
        }
        let files: Vec<FileIndex> = indexes.iter().map(|(_, i)| i.clone()).collect();
        let options = Options {
            name: "app".to_owned(),
            llm: false,
        };
        let plan = self.plan(&files, &options).value;
        indexes
            .iter()
            .filter(|(_, index)| wanted(index))
            .map(|(file, index)| {
                let found = rules::convert(file, index, &plan).value.functions;
                (index.clone(), found)
            })
            .collect()
    }
}

/// Building the output takes memory with every type: 10,000 take more than
/// 4 GB, 20,000 more than 7 GB.
const MOST_TYPES: usize = 5_000;

fn few_enough(files: &[OutputFile]) -> Result<(), String> {
    let declares = |line: &str| {
        let line = line.trim_start();
        line.starts_with("pub struct ") || line.starts_with("pub enum ")
    };
    let types: usize = files
        .iter()
        .map(|f| f.render().text.lines().filter(|l| declares(l)).count())
        .sum();
    if types <= MOST_TYPES {
        return Ok(());
    }
    Err(format!(
        "the project has {types} types to write and at most {MOST_TYPES} are built in one run; \
         nothing was written. Convert it in parts, one folder of projects at a time"
    ))
}

/// Without the one line that holds a number of the writer's own.
fn without_port(text: &str) -> String {
    let port = |line: &str| {
        line.strip_prefix(rustgen::PORT_LINE)
            .and_then(|rest| rest.strip_suffix(';'))
            .is_some_and(|n| n.parse::<u16>().is_ok())
    };
    let kept: Vec<&str> = text.split('\n').filter(|line| !port(line)).collect();
    kept.join("\n")
}

/// One output file as it will be written. What is fixed in this tool is left
/// out of the check: `Cargo.toml`, the runtime and the `main` function.
fn vet(file: &OutputFile) -> Result<(), String> {
    let text = file.render().text;
    let text = match file.path.as_str() {
        "Cargo.toml" => return Ok(()),
        "src/conv_runtime.rs" if text == rustgen::RUNTIME => return Ok(()),
        "src/conv_auth.rs" if text == rustgen::LOGIN_MODULE => return Ok(()),
        "src/conv_front.rs" if rustgen::is_front_module(&text) => return Ok(()),
        "src/conv_token.rs" if text == rustgen::PASSWORDS_MODULE => return Ok(()),
        "src/conv_db.rs" if rustgen::is_database_module(&text) => return Ok(()),
        "src/main.rs" => without_port(&text.replacen(rustgen::MAIN_FN, "", 1)),
        path if path.ends_with(".rs") => text,
        path => return Err(format!("{path}: not a file the writer writes")),
    };
    accept::generated(&text).map_err(|why| format!("{}: {why}", file.path))
}
