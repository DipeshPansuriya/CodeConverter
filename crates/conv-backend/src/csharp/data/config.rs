//! What a context's fluent code says, per entity class, before conventions.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::OnDelete;
use super::fluent::{Call, chain, lambda, names, statements};
use super::read::{Class, Code, all, children, short_type, string_of, text};
use crate::csharp::syntax;

#[derive(Debug, Clone, Default)]
pub(super) struct Prop {
    pub column: Option<String>,
    pub column_type: Option<String>,
    pub max_length: Option<u32>,
    pub precision: Option<(u8, u8)>,
    pub unicode: Option<bool>,
    pub required: Option<bool>,
    pub never_generated: bool,
    pub hilo: Option<String>,
    pub stored_as: Option<String>,
    pub converter: Option<&'static str>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Relation {
    /// The class whose builder wrote it, and its navigation (`HasOne`/`HasMany`).
    pub owner: String,
    pub navigation: Option<String>,
    pub many: bool,
    pub inverse: Option<String>,
    pub inverse_many: bool,
    /// The other class where the call names it.
    pub other: Option<String>,
    pub foreign: Vec<String>,
    pub dependent: Option<String>,
    pub on_delete: Option<OnDelete>,
    pub required: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Settings {
    pub table: Option<String>,
    pub schema: Option<String>,
    pub key: Vec<String>,
    pub props: BTreeMap<String, Prop>,
    pub ignored: BTreeSet<String>,
    pub unique: Vec<Vec<String>>,
    pub alternate: Vec<Vec<String>>,
    /// Owned navigation to the configuration of the owned type.
    pub owned: BTreeMap<String, Settings>,
    pub required_navigations: BTreeMap<String, bool>,
    pub filters: Vec<String>,
    pub doubts: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Config {
    pub entities: BTreeMap<String, Settings>,
    pub relations: Vec<Relation>,
    pub ignored_classes: BTreeSet<String>,
    pub schema: Option<String>,
    /// Doubts about every entity of the context.
    pub doubts: Vec<String>,
}

fn literal(args: &[Node<'_>], at: usize, source: &str) -> Option<String> {
    string_of(*args.get(at)?, source)
}

fn number(args: &[Node<'_>], at: usize, source: &str) -> Option<u32> {
    text(*args.get(at)?, source).parse().ok()
}

/// A switch of a call: on when not given. A value that is not `true` or
/// `false` is not known.
fn flag(call: &Call<'_>, source: &str, doubts: &mut Vec<String>) -> bool {
    match call.args.first().map(|a| text(*a, source)) {
        None | Some("true") => true,
        Some("false") => false,
        Some(_) => {
            doubts.push(format!("a value of {} that is not a literal", call.name));
            true
        }
    }
}

/// `navigation.SetPropertyAccessMode(PropertyAccessMode.X)`: it says how EF
/// reads a field, and nothing of the tables.
fn sets_access_mode(statement: Node<'_>, parameter: &str, source: &str) -> bool {
    let found = syntax::tokens(statement, source);
    let written: Vec<&str> = found.iter().map(|(t, _)| *t).collect();
    let Some(at) = written.len().checked_sub(6) else {
        return false;
    };
    let (receiver, call) = written.split_at(at);
    let Some((dot, receiver)) = receiver.split_last() else {
        return false;
    };
    // `?.` may be read as two tokens.
    let receiver = receiver.strip_suffix(&["?"]).unwrap_or(receiver);
    matches!(
        call,
        [
            "SetPropertyAccessMode",
            "(",
            "PropertyAccessMode",
            ".",
            _,
            ")"
        ]
    ) && matches!(*dot, "." | "?.")
        && (matches!(receiver, [_] | [_, "!"])
            || receiver.starts_with(&[parameter, ".", "Metadata"]))
}

/// `var x = builder.Metadata.FindNavigation(..)`.
fn finds_navigation(statement: Node<'_>, parameter: &str, source: &str) -> bool {
    statement.kind() == "local_declaration_statement"
        && all(statement)
            .into_iter()
            .filter(|n| n.kind() == "variable_declarator")
            .all(|n| {
                children(n).last().is_some_and(|value| {
                    syntax::canonical(*value, source)
                        .starts_with(&format!("{parameter}.Metadata.FindNavigation("))
                })
            })
}

fn short(node: Node<'_>, source: &str) -> String {
    let line = text(node, source)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    line.chars().take(80).collect()
}

/// `v => v` and `v => DateTime.SpecifyKind(v, DateTimeKind.Utc)` change no
/// stored value: they only mark what is read as UTC.
fn utc_converter(args: &[Node<'_>], source: &str) -> bool {
    let [write, read] = args else { return false };
    let plain = |node: Node<'_>| {
        lambda(node, source).map(|(p, body)| {
            let body = syntax::canonical(body, source);
            (p, body)
        })
    };
    let (Some((w, written)), Some((r, got))) = (plain(*write), plain(*read)) else {
        return false;
    };
    written == w && got == format!("DateTime.SpecifyKind({r},DateTimeKind.Utc)")
}

/// The calls of a `Property(..)` chain.
fn property(prop: &mut Prop, calls: &[Call<'_>], source: &str, doubts: &mut Vec<String>) {
    for call in calls {
        match call.name.as_str() {
            "HasColumnName" => match literal(&call.args, 0, source) {
                Some(name) => prop.column = Some(name),
                None => doubts.push("a column name that is not a literal".into()),
            },
            "HasColumnType" => match literal(&call.args, 0, source) {
                Some(kind) => prop.column_type = Some(kind),
                None => doubts.push("a column type that is not a literal".into()),
            },
            "HasMaxLength" => match number(&call.args, 0, source) {
                Some(n) => prop.max_length = Some(n),
                None => doubts.push("a maximum length that is not a number".into()),
            },
            "HasPrecision" => {
                let p = number(&call.args, 0, source).and_then(|p| u8::try_from(p).ok());
                let s = number(&call.args, 1, source)
                    .and_then(|s| u8::try_from(s).ok())
                    .unwrap_or(0);
                match p {
                    Some(p) => prop.precision = Some((p, s)),
                    None => doubts.push("a precision that is not a number".into()),
                }
            }
            "IsRequired" => prop.required = Some(flag(call, source, doubts)),
            "IsUnicode" => prop.unicode = Some(flag(call, source, doubts)),
            "ValueGeneratedNever" => prop.never_generated = true,
            "UseHiLo" => {
                prop.hilo = Some(literal(&call.args, 0, source).unwrap_or_default());
            }
            "HasConversion" if utc_converter(&call.args, source) => prop.converter = Some("utc"),
            "HasConversion" if call.args.is_empty() && call.generics.len() == 1 => {
                match call.generics[0].as_str() {
                    kept @ ("string" | "int" | "long" | "short" | "byte") => {
                        prop.stored_as = Some(kept.to_owned());
                    }
                    other => doubts.push(format!("a value converter to {other}")),
                }
            }
            "HasConversion" => doubts.push("a value converter that is not understood".into()),
            "ValueGeneratedOnAdd"
            | "UseIdentityColumn"
            | "HasComment"
            | "HasField"
            | "UsePropertyAccessMode"
            | "Metadata" => {}
            other => doubts.push(format!("the call {other} is not understood")),
        }
    }
}

fn relation(owner: &str, calls: &[Call<'_>], source: &str, doubts: &mut Vec<String>) -> Relation {
    let mut r = Relation {
        owner: owner.to_owned(),
        ..Relation::default()
    };
    for call in calls {
        let named = names(&call.args, source).into_iter().next();
        let generic = call.generics.first().cloned();
        match call.name.as_str() {
            "HasOne" | "HasMany" => {
                r.many = call.name == "HasMany";
                r.navigation = named;
                r.other = generic;
            }
            "WithOne" | "WithMany" => {
                r.inverse_many = call.name == "WithMany";
                r.inverse = named;
            }
            "HasForeignKey" => {
                r.foreign = names(&call.args, source);
                r.dependent = generic;
                if r.foreign.is_empty() {
                    doubts.push("a foreign key that is not understood".into());
                }
            }
            "OnDelete" => {
                let how = call.args.first().map_or("", |a| text(*a, source));
                r.on_delete = match how.rsplit('.').next().unwrap_or_default() {
                    "Cascade" => Some(OnDelete::Cascade),
                    "Restrict" | "NoAction" => Some(OnDelete::Restrict),
                    "SetNull" => Some(OnDelete::SetNull),
                    "ClientSetNull" => Some(OnDelete::None),
                    other => {
                        doubts.push(format!("the delete behaviour {other} is not understood"));
                        None
                    }
                };
            }
            "IsRequired" => r.required = Some(flag(call, source, doubts)),
            "HasConstraintName" => {}
            other => doubts.push(format!("the call {other} is not understood")),
        }
    }
    r
}

impl Config {
    fn of(&mut self, class: &str) -> &mut Settings {
        self.entities.entry(class.to_owned()).or_default()
    }

    /// One chain on an entity builder: `Property(..)...`, `HasKey(..)`, ...
    fn entity_chain(&mut self, class: &str, calls: &[Call<'_>], source: &str) {
        let Some(first) = calls.first() else { return };
        let rest = &calls[1..];
        let mut doubts = Vec::new();
        match first.name.as_str() {
            "HasOne" | "HasMany" => {
                let r = relation(class, calls, source, &mut doubts);
                self.relations.push(r);
            }
            "OwnsOne" => {
                let nav = names(&first.args, source).into_iter().next();
                // The last lambda with a call configures; the first names the property.
                let body = first.args.get(1).and_then(|a| lambda(*a, source));
                match nav {
                    Some(nav) => {
                        let mut inner = Config::default();
                        if let Some((parameter, body)) = body {
                            inner.body("", &parameter, body, source);
                        }
                        let mut settings = inner.entities.remove("").unwrap_or_default();
                        if !inner.relations.is_empty() || !inner.doubts.is_empty() {
                            doubts.push("an owned type with more than columns".into());
                        }
                        settings.doubts.append(&mut doubts);
                        self.of(class).owned.insert(nav, settings);
                    }
                    None => doubts.push("an owned type that is not named".into()),
                }
            }
            "Property" => {
                let mut prop = Prop::default();
                if let Some(name) = names(&first.args, source).into_iter().next() {
                    let settings = self.of(class);
                    prop = settings.props.get(&name).cloned().unwrap_or(prop);
                    property(&mut prop, rest, source, &mut doubts);
                    settings.props.insert(name, prop);
                } else {
                    doubts.push("a property that is not named".into());
                }
            }
            "HasKey" | "HasAlternateKey" | "HasIndex" => {
                let columns = names(&first.args, source);
                if columns.is_empty() {
                    doubts.push(format!("the call {} names no property", first.name));
                }
                let unique = first.name == "HasAlternateKey"
                    || rest
                        .iter()
                        .any(|c| c.name == "IsUnique" && flag(c, source, &mut doubts));
                if first.name == "HasKey" {
                    self.of(class).key = columns;
                } else if unique {
                    if first.name == "HasAlternateKey" {
                        self.of(class).alternate.push(columns.clone());
                    }
                    self.of(class).unique.push(columns);
                }
            }
            "ToTable" => {
                let settings = self.of(class);
                match literal(&first.args, 0, source) {
                    Some(table) => settings.table = Some(table),
                    None => doubts.push("a table name that is not a literal".into()),
                }
                if let Some(schema) = literal(&first.args, 1, source) {
                    settings.schema = Some(schema);
                }
                if first.args.len() > 1 && literal(&first.args, 1, source).is_none()
                    || !rest.is_empty()
                {
                    doubts.push("table settings that are not understood".into());
                }
            }
            "Ignore" => {
                let ignored = names(&first.args, source);
                self.of(class).ignored.extend(ignored);
            }
            "Navigation" => {
                if let Some(nav) = names(&first.args, source).into_iter().next() {
                    for call in rest {
                        match call.name.as_str() {
                            "IsRequired" => {
                                let value = flag(call, source, &mut doubts);
                                self.of(class)
                                    .required_navigations
                                    .insert(nav.clone(), value);
                            }
                            "UsePropertyAccessMode" | "HasField" | "AutoInclude" => {
                                if call.name == "AutoInclude" {
                                    doubts.push("an auto-included navigation".into());
                                }
                            }
                            other => doubts.push(format!("the call {other} is not understood")),
                        }
                    }
                }
            }
            "HasQueryFilter" => {
                let filter = first
                    .args
                    .last()
                    .map_or_else(String::new, |a| short(*a, source));
                self.of(class).filters.push(filter);
            }
            "HasComment" => {}
            "WithOwner" if first.args.is_empty() && rest.is_empty() => {}
            other => doubts.push(format!("the call {other} is not understood")),
        }
        self.of(class).doubts.append(&mut doubts);
    }

    /// The statements of a builder lambda or a `Configure` method.
    fn body(&mut self, class: &str, parameter: &str, body: Node<'_>, source: &str) {
        self.of(class);
        let (good, other) = statements(body);
        for statement in other {
            if !finds_navigation(statement, parameter, source) {
                let line = short(statement, source);
                self.of(class).doubts.push(format!(
                    "configured by code that is not a plain call: {line}"
                ));
            }
        }
        for statement in good {
            let line = short(statement, source);
            match chain(statement, source) {
                Some((root, calls)) if root == parameter => {
                    self.entity_chain(class, &calls, source);
                }
                _ if sets_access_mode(statement, parameter, source) => {}
                _ => self
                    .of(class)
                    .doubts
                    .push(format!("configuration that is not understood: {line}")),
            }
        }
    }

    /// An `IEntityTypeConfiguration<T>` class.
    pub(super) fn apply(&mut self, code: &Code<'_>, config: &Class, entity: &str) {
        let source = code.source(config.file);
        let methods = code.method(config, "Configure");
        let [method] = methods.as_slice() else {
            self.of(entity)
                .doubts
                .push(format!("{} has no single Configure method", config.name));
            return;
        };
        let parameter = all(*method)
            .into_iter()
            .find(|n| n.kind() == "parameter")
            .and_then(|p| p.child_by_field_name("name"))
            .map(|n| text(n, source));
        let body = method.child_by_field_name("body");
        match (parameter, body) {
            (Some(parameter), Some(body)) => self.body(entity, parameter, body, source),
            _ => self
                .of(entity)
                .doubts
                .push(format!("{} is not understood", config.name)),
        }
    }

    /// Every `IEntityTypeConfiguration<T>` class of one project.
    fn assembly(&mut self, code: &Code<'_>, project: &str) {
        for class in code.classes.values() {
            if class.project == project
                && let Some(entity) = configures(class)
            {
                self.apply(code, class, &entity);
            }
        }
    }

    /// `OnModelCreating` of a context class.
    pub(super) fn model_creating(&mut self, code: &Code<'_>, context: &Class) {
        let source = code.source(context.file);
        for method in code.method(context, "ConfigureConventions") {
            if let Some(body) = method.child_by_field_name("body")
                && !statements(body).0.is_empty()
            {
                self.doubts
                    .push("the context changes EF's conventions".into());
            }
        }
        for method in code.method(context, "OnModelCreating") {
            let parameter = all(method)
                .into_iter()
                .find(|n| n.kind() == "parameter")
                .and_then(|p| p.child_by_field_name("name"))
                .map(|n| text(n, source));
            let (Some(parameter), Some(body)) = (parameter, method.child_by_field_name("body"))
            else {
                self.doubts.push("OnModelCreating is not understood".into());
                continue;
            };
            let (good, other) = statements(body);
            for statement in other {
                let line = short(statement, source);
                self.doubts.push(format!(
                    "OnModelCreating has code that is not a plain call: {line}"
                ));
            }
            for statement in good {
                self.context_chain(code, context, parameter, statement);
            }
        }
    }

    fn context_chain(&mut self, code: &Code<'_>, context: &Class, parameter: &str, node: Node<'_>) {
        let source = code.source(context.file);
        let line = short(node, source);
        let unknown = format!("configuration that is not understood: {line}");
        let Some((root, calls)) = chain(node, source) else {
            self.doubts.push(unknown);
            return;
        };
        if root == "base" && calls.len() == 1 && calls[0].name == "OnModelCreating" {
            return;
        }
        let Some(first) = calls.first().filter(|_| root == parameter) else {
            self.doubts.push(unknown);
            return;
        };
        match first.name.as_str() {
            "Entity" => {
                let Some(class) = first.generics.first().map(|g| short_type(g)) else {
                    self.doubts.push(unknown);
                    return;
                };
                self.of(&class);
                if let Some(argument) = first.args.first() {
                    match lambda(*argument, source) {
                        Some((builder, body)) => self.body(&class, &builder, body, source),
                        None => self.of(&class).doubts.push(unknown),
                    }
                }
                if calls.len() > 1 {
                    self.entity_chain(&class, &calls[1..], source);
                }
            }
            "ApplyConfigurationsFromAssembly" => {
                let written = first.args.first().map_or("", |a| text(*a, source));
                let project = if written.contains("GetExecutingAssembly") {
                    Some(context.project.clone())
                } else {
                    written
                        .strip_prefix("typeof(")
                        .and_then(|w| w.split(')').next())
                        .and_then(|name| code.classes.get(&short_type(name)))
                        .map(|c| c.project.clone())
                };
                match project {
                    Some(project) if first.args.len() == 1 => self.assembly(code, &project),
                    _ => self.doubts.push(unknown),
                }
            }
            "ApplyConfiguration" => {
                let written = first.args.first().map_or("", |a| text(*a, source));
                let found = written
                    .strip_prefix("new ")
                    .and_then(|w| w.split('(').next())
                    .and_then(|name| code.classes.get(&short_type(name.trim())))
                    .and_then(|c| configures(c).map(|e| (c, e)));
                match found {
                    Some((class, entity)) => self.apply(code, class, &entity),
                    None => self.doubts.push(unknown),
                }
            }
            "HasDefaultSchema" => match literal(&first.args, 0, source) {
                Some(schema) => self.schema = Some(schema),
                None => self.doubts.push(unknown),
            },
            "Ignore" => match first.generics.first() {
                Some(class) => {
                    self.ignored_classes.insert(short_type(class));
                }
                None => self.doubts.push(unknown),
            },
            "HasSequence" => {}
            _ => self.doubts.push(unknown),
        }
    }
}

/// The entity an `IEntityTypeConfiguration<T>` class configures.
fn configures(class: &Class) -> Option<String> {
    class.bases.iter().find_map(|b| {
        b.strip_prefix("IEntityTypeConfiguration<")
            .map(|t| short_type(t.trim_end_matches('>')))
    })
}
