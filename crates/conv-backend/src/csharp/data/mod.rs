//! The database as the C# source describes it (row 2901): entity classes,
//! `DbContext`, attributes, EF Core conventions and fluent configuration.
//!
//! Nothing is guessed. What the reader does not understand makes the entity
//! "not certain" with the reason, and nothing may be generated for it.

// The query rules (part 2) read the rest of the model; today the tests do.
#![allow(dead_code)]

mod address;
mod build;
mod chains;
mod config;
mod dialect;
pub(crate) mod extensions;
mod fluent;
pub(crate) mod generics;
mod layers;
pub(crate) mod names;
pub(crate) mod query;
mod read;
pub(crate) mod reader;
pub(crate) mod save_hook;
mod service;
pub(crate) mod shape;
mod specifications;
#[cfg(test)]
mod spelled_tests;
#[cfg(test)]
mod tests;
mod transaction;
pub(crate) mod writes;

use conv_core::model::{Project, SourceFile};

pub(crate) use dialect::Dialect;

#[derive(Debug, Clone, Default)]
pub(crate) struct Column {
    /// Property path: `Title`, or `Owner.Title` for an owned type.
    pub property: String,
    pub name: String,
    /// C# type without `?`.
    pub cs: String,
    pub nullable: bool,
    pub max_length: Option<u32>,
    pub precision: Option<(u8, u8)>,
    pub unicode: bool,
    /// `HasColumnType` or `TypeName`, as written.
    pub column_type: Option<String>,
    /// The type EF stores for an enum or a converted value (`int`, `string`).
    pub stored_as: Option<String>,
    pub generated: Generated,
    pub converter: Option<&'static str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Generated {
    #[default]
    Never,
    Identity,
    /// A GUID key: EF makes the value before the insert.
    Client,
    HiLo(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnDelete {
    /// EF writes no `ON DELETE` clause (client set null).
    None,
    Cascade,
    Restrict,
    SetNull,
}

#[derive(Debug, Clone)]
pub(crate) struct Foreign {
    pub columns: Vec<String>,
    /// The class of the other entity.
    pub principal: String,
    pub table: String,
    pub on_delete: OnDelete,
    /// The navigation on this entity that the columns serve.
    pub reference: Option<String>,
    /// The navigation back, on the other entity.
    pub inverse: Option<String>,
    pub one_to_one: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Entity {
    pub class: String,
    pub context: String,
    pub table: String,
    pub schema: Option<String>,
    pub columns: Vec<Column>,
    /// Column names.
    pub key: Vec<String>,
    pub foreign: Vec<Foreign>,
    /// Unique indexes and alternate keys, column names.
    pub unique: Vec<Vec<String>>,
    /// Of those, the alternate keys: EF never changes one.
    pub alternate: Vec<Vec<String>>,
    /// `HasQueryFilter`, as written. A query rule translates it or refuses.
    pub filters: Vec<String>,
    /// Why nothing may be generated for this entity. Empty: certain.
    pub uncertain: Vec<String>,
}

impl Entity {
    pub fn certain(&self) -> bool {
        self.uncertain.is_empty()
    }

    pub(super) fn doubt(&mut self, why: impl Into<String>) {
        let why = why.into();
        if !self.uncertain.contains(&why) {
            self.uncertain.push(why);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DataModel {
    /// The dialect of the generated project, only where the source is clear.
    pub dialect: Option<Dialect>,
    /// Every provider the source calls.
    pub found: Vec<Dialect>,
    pub dialect_note: String,
    pub entities: Vec<Entity>,
}

impl DataModel {
    /// A `Db` module is written only for a clear dialect and a certain entity.
    pub fn database(&self) -> Option<Dialect> {
        self.dialect
            .filter(|_| self.entities.iter().any(Entity::certain))
    }

    /// "Your database as the tool reads it": no row data and no addresses.
    pub fn describe(&self) -> String {
        let mut out = format!(
            "Your database as the tool reads it\n{}\n",
            self.dialect_note
        );
        for e in &self.entities {
            let table = match &e.schema {
                Some(schema) => format!("{schema}.{}", e.table),
                None => e.table.clone(),
            };
            let state = if e.certain() {
                "certain"
            } else {
                "NOT CERTAIN"
            };
            out += &format!("- {table} ({}, {}): {state}\n", e.class, e.context);
            for why in &e.uncertain {
                out += &format!("    because: {why}\n");
            }
            for filter in &e.filters {
                out += &format!("    global filter: {filter}\n");
            }
            if !e.certain() {
                continue;
            }
            for c in &e.columns {
                let kind = self.dialect.map_or_else(|| c.cs.clone(), |d| d.store(e, c));
                let null = if c.nullable { "null" } else { "required" };
                let key = if e.key.contains(&c.name) { ", key" } else { "" };
                out += &format!("    {} {kind} {null}{key}\n", c.name);
            }
        }
        out
    }
}

/// The database of the generated project, only where the source is clear about
/// both the provider and at least one entity.
pub(super) fn database(project: &Project) -> Option<&'static str> {
    of_project(project).database().map(Dialect::key)
}

/// What the query rules read, as the setting [`query::MODEL`].
pub(super) fn facts(project: &Project) -> Option<String> {
    let model = of_project(project);
    let dialect = model.database()?;
    let sources = wanted(project);
    let address = address::of(&read::Code::of(&sources, &[]), dialect);
    let mut facts = query::Facts::of(&model, address)?;
    facts.mapper_options = sources.iter().any(|f| f.text.contains("MapperDefaults"));
    let code = read::Code::of(&sources, &[]);
    facts.chains = chains::of(&code);
    facts.changers = chains::changers(&code);
    facts.writes = writes::of(&model, &code, &sources);
    // Every file, not only those of the data: a service may be declared anywhere.
    let all: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".cs"))
        .collect();
    facts.apart = service::apart(&all);
    facts.extensions = extensions::of(&all).unwrap_or_default();
    (facts.readers, facts.mappers) = reader::readers(&all, &facts.tables);
    facts.saves = sources.iter().any(|f| f.text.contains("SaveChanges"));
    let layered = read::Code::of(&all, &[]);
    facts.held = layers::held(&layered);
    // Also over the classes made for each `T`: their methods are asked by name.
    let here: Vec<String> = all.iter().map(|f| f.path.clone()).collect();
    let (_, mut texts) = generics::expand(project, &here);
    let made: Vec<SourceFile> = all
        .iter()
        .map(|f| match texts.remove(&f.path) {
            Some(text) => SourceFile::new(f.path.clone(), text),
            None => (*f).clone(),
        })
        .collect();
    let made: Vec<&SourceFile> = made.iter().collect();
    facts.given = layers::given(&read::Code::of(&made, &[]));
    facts.faces = layers::faces(&layered);
    serde_json::to_string(&facts).ok()
}

fn wanted(project: &Project) -> Vec<&SourceFile> {
    let wanted = super::detect::detect(project).map_or_else(Vec::new, |d| d.sources);
    project
        .files
        .iter()
        .filter(|f| wanted.contains(&f.path))
        .collect()
}

/// The model of the folder that `detect` would convert.
pub(super) fn of_project(project: &Project) -> DataModel {
    let sources = wanted(project);
    let projects: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".csproj") || f.path.ends_with("Directory.Build.props"))
        .collect();
    model(&sources, &projects)
}

/// Reads the model from the C# files of the project (tests left out by the caller).
pub(crate) fn model(sources: &[&SourceFile], projects: &[&SourceFile]) -> DataModel {
    let code = read::Code::of(sources, projects);
    let (dialect, found, dialect_note) = dialect::of(&code);
    let entities = build::entities(&code);
    DataModel {
        dialect,
        found,
        dialect_note,
        entities,
    }
}
