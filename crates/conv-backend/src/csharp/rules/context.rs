//! What the model is told about one C# function (PLAN-V2 section 5): the types
//! it touches and how each dependency is written in Rust. Names, types and
//! signatures only, never a value of the source.

use std::collections::BTreeSet;

use conv_core::llm::context::{FunctionContext, Part};
use conv_core::model::{Symbol, SymbolId, SymbolKind};
use tree_sitter::Node;

use super::body::{self, text, walk};
use super::constructs;
use super::items::File;
use super::types::{Kind, Ty, has};
use crate::rustgen::ident;

/// A function that touches more types than this is told the first ones.
const MAX_TYPES: usize = 24;

const AVAILABLE: &[&str] = &[
    "crates: std, axum, tokio, serde, serde_json, tracing, chrono, uuid, rust_decimal. No regex, \
     itertools, lazy_static, once_cell, anyhow or thiserror.",
    "errors: `AppError` is a struct with no variants: `AppError::new(status, \"Kind\", message)` or \
     `AppError::internal(\"Kind\")`; status is `axum::http::StatusCode::..`. Return it with \
     `return Err(..)`.",
    "decimal: `rust_decimal::Decimal::from(n)` is the whole number n; `Decimal::new(m, s)` is m \
     divided by 10 to the power s; zero is `Decimal::ZERO`.",
    "rounding: `x.round_dp_with_strategy(2, \
     rust_decimal::RoundingStrategy::MidpointAwayFromZero)`.",
    "traits: no extension methods such as `group_by` or `sorted_by`; use std iterators, `sort_by` \
     on a Vec, and `BTreeMap` to group.",
    "text: `crate::conv_runtime::ordinal_upper(&s)` folds case as OrdinalIgnoreCase does.",
];

/// Every class and enum inside a type.
fn inside(ty: &Ty, found: &mut Vec<SymbolId>) {
    match ty {
        Ty::Class(id) | Ty::Enum(id) => found.push(id.clone()),
        Ty::Vec(t) | Ty::Set(t) | Ty::Option(t) => inside(t, found),
        Ty::Map(k, v) => {
            inside(k, found);
            inside(v, found);
        }
        Ty::Response(Some(t)) => inside(t, found),
        _ => {}
    }
}

struct Told<'f, 'a, 't> {
    file: &'f File<'a, 't>,
    words: BTreeSet<&'f str>,
    out: FunctionContext,
    queue: Vec<SymbolId>,
    seen: BTreeSet<SymbolId>,
}

impl<'a> Told<'_, 'a, '_> {
    fn rust(&self, ty: &Ty) -> String {
        self.file.project.rust(ty, &self.file.uses)
    }

    /// The type as text, noting what it holds for later.
    fn touch(&mut self, ty: &Ty) -> String {
        inside(ty, &mut self.queue);
        self.rust(ty)
    }

    fn path(&self, id: &SymbolId) -> String {
        self.file.project.name(id, &self.file.uses)
    }

    /// `name: Type` of the parameters, as the output writes them.
    fn params(&mut self, member: &Symbol, scope: &Symbol) -> Vec<String> {
        member
            .params
            .iter()
            .filter(|p| p.type_name != "CancellationToken")
            .map(|p| {
                let ty = self.file.project.ty(&p.type_name, Some(scope));
                let ty = ty.map_or_else(|| "(no Rust type)".into(), |t| self.touch(&t));
                format!("{}: {ty}", ident(&p.name))
            })
            .collect()
    }

    /// One touched type: its fields, how it is built, its statics and the
    /// properties that are methods now.
    fn class(&mut self, class: &'a Symbol) {
        let path = self.path(&class.id);
        let name = &class.name;
        let kind = self.file.project.kind(class);
        let members = self.file.project.members(&class.id).to_vec();
        if kind == Kind::Enum {
            let variants: Vec<String> = members
                .iter()
                .map(|m| {
                    let placed = self.file.project.layout.placed(&m.id);
                    let name = placed.map_or_else(|| ident(&m.name), |p| p.name.clone());
                    format!("{path}::{name}")
                })
                .collect();
            self.out.add(
                Part::Fields,
                &format!("enum `{name}`: {}", variants.join(", ")),
            );
            return;
        }
        if kind == Kind::Exception {
            for ctor in members.iter().filter(|m| m.kind == SymbolKind::Constructor) {
                let placed = self.file.project.layout.placed(&ctor.id);
                let new = placed.map_or_else(|| "new".into(), |p| p.name.clone());
                let params = self.params(ctor, class).join(", ");
                self.out.add(
                    Part::Constructor,
                    &format!("`{path}::{new}({params}) -> AppError`"),
                );
                self.out.add(
                    Part::Usage,
                    &format!("`return Err({path}::{new}(..));` to throw `{name}`"),
                );
            }
            return;
        }
        let mut fields = Vec::new();
        let mut unbuilt = false;
        for field in self.file.project.fields(class) {
            let Some(ty) = &field.ty else {
                unbuilt = true;
                continue;
            };
            // Only what the source names is followed further.
            let ty = if self.words.contains(field.source.as_str()) {
                self.touch(ty)
            } else {
                self.rust(ty)
            };
            fields.push(format!("{}: {ty}", field.name));
        }
        if kind == Kind::Static {
            fields.clear();
        }
        if !fields.is_empty() {
            let list = fields.join(", ");
            self.out.add(
                Part::Fields,
                &format!("`{name}` = `{path}` with fields {list}"),
            );
        }
        if kind == Kind::Data && !fields.is_empty() && !unbuilt {
            let all: Vec<&str> = fields.iter().filter_map(|f| f.split(':').next()).collect();
            self.out.add(
                Part::Constructor,
                &format!(
                    "`{name}` is built with a struct literal of all fields: `{path} {{ {} }}`",
                    all.join(", ")
                ),
            );
            for ctor in members.iter().filter(|m| m.kind == SymbolKind::Constructor) {
                let params = self.params(ctor, class).join(", ");
                self.out.add(
                    Part::Constructor,
                    &format!(
                        "the C# `new {name}({params})` has no Rust call to rely on; set the same \
                         values in the struct literal"
                    ),
                );
            }
        }
        for member in &members {
            if has(member, "static") || has(member, "const") {
                self.shared(class, member);
            } else if member.kind == SymbolKind::Accessor {
                self.property(class, member);
            }
        }
    }

    fn property(&mut self, class: &Symbol, accessor: &Symbol) {
        let Some(placed) = self.file.project.layout.placed(&accessor.id) else {
            return;
        };
        let method = placed.name.clone();
        let ty = accessor
            .type_name
            .as_deref()
            .and_then(|t| self.file.project.ty(t, Some(class)));
        let ty = ty.map_or_else(|| "(no Rust type)".into(), |t| self.touch(&t));
        let class = &class.name;
        self.out.add(
            Part::Property,
            &if accessor.name == "set" {
                format!("`{class}` set is a method: `value.{method}({ty})?`")
            } else {
                format!(
                    "`{class}.{method}` is a method, not a field: `value.{method}()?` gives {ty}"
                )
            },
        );
    }

    /// A `static` or `const` field. The declared type is the one the writer
    /// gives it; the start value is left out.
    fn shared(&mut self, class: &Symbol, field: &Symbol) {
        if field.kind != SymbolKind::Field || !self.words.contains(field.name.as_str()) {
            return;
        }
        let Some(placed) = self.file.project.layout.placed(&field.id) else {
            return;
        };
        let name = placed.name.clone();
        let Some(written) = body::static_item(self.file, class, field) else {
            return;
        };
        if let Some(ty) = field
            .type_name
            .as_deref()
            .and_then(|t| self.file.project.ty(t, Some(class)))
        {
            inside(&ty, &mut self.queue);
        }
        let declared = written
            .split_once(&format!(" {name}: "))
            .and_then(|(_, rest)| rest.split_once(" ="))
            .map_or("", |(ty, _)| ty.trim());
        if has(field, "const") {
            let owner = self.path(&class.id);
            self.out
                .add(Part::Static, &format!("`{owner}::{name}`: {declared}"));
            return;
        }
        self.out.add(
            Part::Static,
            &format!("`{name}`: {declared} (not `self.{name}`)"),
        );
        if declared.contains("std::sync::Mutex") {
            self.out.add(
                Part::Usage,
                &format!(
                    "`let mut guard = {name}.lock().unwrap_or_else(std::sync::PoisonError::into_inner);`"
                ),
            );
        }
    }

    /// A method the source names, with the exact way to call it.
    fn call(&mut self, class: &'a Symbol, method: &Symbol) {
        let Some((is_async, ret)) = self.file.project.returns(method, Some(class)) else {
            return;
        };
        let params = self.params(method, class);
        let ret = self.touch(&ret);
        let placed = self.file.project.layout.placed(&method.id);
        let name = placed.map_or_else(|| ident(&method.name), |p| p.name.clone());
        let fixed = has(method, "static") || self.file.project.kind(class) == Kind::Static;
        let owner = self.path(&class.id);
        let wait = if is_async { ".await" } else { "" };
        let args: Vec<&str> = params.iter().filter_map(|p| p.split(':').next()).collect();
        let args = args.join(", ");
        self.out.add(
            Part::Call,
            &format!(
                "{}fn {}::{name}({}) -> AppResult<{ret}>",
                if is_async { "async " } else { "" },
                class.name,
                params.join(", "),
            ),
        );
        self.out.add(
            Part::Usage,
            &if fixed {
                format!("`{owner}::{name}({args}){wait}?`")
            } else {
                format!("`value.{name}({args}){wait}?` on a `{}`", class.name)
            },
        );
    }
}

/// The `use` lines, the fields of `self`, then every part of the context.
pub(super) fn of(file: &File<'_, '_>, owner: &Symbol, node: Node<'_>) -> Vec<String> {
    let words: BTreeSet<&str> = text(file, node)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .collect();
    let project = &file.project;
    let mut preamble: Vec<String> = file.uses.iter().cloned().collect();
    let checked = file.index.settings.get("CheckForOverflowUnderflow");
    if checked.is_some_and(|v| v != "false") {
        preamble.push(
            "Integer arithmetic is checked: use checked_add and the like and return an OverflowException."
                .into(),
        );
    }
    let mut queue = Vec::new();
    for field in project.fields(owner) {
        if let Some(ty) = &field.ty {
            preamble.push(format!(
                "self.{}: {}",
                field.name,
                project.rust(ty, &file.uses)
            ));
            if words.contains(field.source.as_str()) {
                inside(ty, &mut queue);
            }
        }
    }
    let here = file
        .index
        .symbols
        .iter()
        .find(|s| s.span.start_byte == node.start_byte() && s.span.end_byte == node.end_byte());
    let copied = here.and_then(|s| file.copies.calls.get(&s.id));
    for name in copied.into_iter().flatten() {
        preamble.push(format!(
            "`{name}` returns a copy here, where C# returns the stored object: a change to the \
             result is lost, so make none."
        ));
    }
    let mut told = Told {
        file,
        words,
        out: FunctionContext::new(preamble),
        queue,
        seen: BTreeSet::new(),
    };
    for line in AVAILABLE {
        told.out.add(Part::Available, line);
    }
    // The class itself: its statics, constants and properties.
    for member in project.members(&owner.id) {
        if has(member, "static") || has(member, "const") {
            told.shared(owner, member);
        } else if member.kind == SymbolKind::Accessor && told.words.contains(accessor_of(member)) {
            told.property(owner, member);
        }
    }
    // Types the source names, and those of its signature.
    let named: Vec<SymbolId> = told
        .words
        .iter()
        .filter_map(|w| project.find(w, Some(owner)))
        .map(|s| s.id.clone())
        .collect();
    told.queue.extend(named);
    for n in walk(node) {
        if n.kind() == "parameter"
            && let Some(written) = n.child_by_field_name("type")
            && let Some(ty) = project.ty(text(file, written), Some(owner))
        {
            inside(&ty, &mut told.queue);
        }
    }
    for symbol in project.files.iter().flat_map(|f| &f.symbols) {
        if symbol.kind != SymbolKind::Method || !told.words.contains(symbol.name.as_str()) {
            continue;
        }
        if let Some(class) = symbol.parent.as_ref().and_then(|p| project.symbol(p)) {
            if project.kind(class) == Kind::Interface {
                let path = told.path(&class.id);
                told.out.add(
                    Part::Available,
                    &format!(
                        "trait `{path}`: bring it in by its full path to call `{}`",
                        symbol.name
                    ),
                );
            }
            told.call(class, symbol);
        }
    }
    answers(&mut told, owner, node);
    checks(&mut told, node);
    let mut at = 0;
    while at < told.queue.len() && told.seen.len() < MAX_TYPES {
        let id = told.queue[at].clone();
        at += 1;
        if told.seen.insert(id.clone())
            && let Some(class) = project.symbol(&id)
        {
            told.class(class);
        }
    }
    told.out.lines()
}

/// The Rust form of the tests the source makes, where a near one is weaker.
fn checks(told: &mut Told<'_, '_, '_>, node: Node<'_>) {
    let found = constructs::checks(node, &told.file.source.text);
    let mut say = |line: &str| told.out.add(Part::Usage, line);
    if found.blank > 0 {
        // Rust's `trim` and .NET's `Trim()` both take Unicode white space.
        say(
            "`string.IsNullOrWhiteSpace(s)` is true for a text of blanks too: `s.trim().is_empty()`, \
             never `s.is_empty()`; for an `Option<String>` \
             `s.as_deref().map_or(true, |v| v.trim().is_empty())`. `trim` and `char::is_whitespace` \
             take the same characters as .NET (neither takes U+200B or U+FEFF).",
        );
    }
    if found.empty > 0 {
        say(
            "`string.IsNullOrEmpty(s)`: `s.is_empty()` without `trim`; for an `Option<String>` \
             `s.as_deref().map_or(true, |v| v.is_empty())`.",
        );
    }
    if found.single {
        say(
            "`Single` and `SingleOrDefault` fail on a second match: take two, and return an error \
             when there is a second; `find` alone is `First`.",
        );
    }
}

/// The status each response helper of ASP.NET answers with, and how: a body
/// that only says "answer" would send 200.
const HELPERS: &[(&str, &str, &str)] = &[
    ("NoContent", "204", "NO_CONTENT"),
    ("Accepted", "202", "ACCEPTED"),
    ("BadRequest", "400", "BAD_REQUEST"),
    ("Unauthorized", "401", "UNAUTHORIZED"),
    ("NotFound", "404", "NOT_FOUND"),
    ("Conflict", "409", "CONFLICT"),
    ("UnprocessableEntity", "422", "UNPROCESSABLE_ENTITY"),
];

fn answers(told: &mut Told<'_, '_, '_>, owner: &Symbol, node: Node<'_>) {
    for call in walk(node)
        .into_iter()
        .filter(|n| n.kind() == "invocation_expression")
    {
        let name = call
            .child_by_field_name("function")
            .map_or("", |f| text(told.file, f));
        let Some((_, status, constant)) = HELPERS.iter().find(|h| h.0 == name) else {
            continue;
        };
        let members = told.file.project.members(&owner.id);
        if members.iter().any(|m| m.name == name) {
            continue;
        }
        let bare = call
            .child_by_field_name("arguments")
            .is_none_or(|a| a.named_child_count() == 0);
        told.out.add(
            Part::Usage,
            &if bare {
                format!(
                    "`{name}()` answers {status}: `Ok(axum::response::IntoResponse::into_response(\
                     axum::http::StatusCode::{constant}))`"
                )
            } else {
                format!(
                    "`{name}(..)` answers {status}: the answer carries \
                     `axum::http::StatusCode::{constant}`"
                )
            },
        );
    }
}

/// The property name of an accessor, from its id `path#Type.Name.get~1`.
fn accessor_of(accessor: &Symbol) -> &str {
    let id = accessor.id.0.rsplit_once('#').map_or("", |(_, n)| n);
    let id = id.rsplit_once('~').map_or(id, |(n, _)| n);
    let property = id.rsplit_once('.').map_or(id, |(n, _)| n);
    property.rsplit_once('.').map_or(property, |(_, n)| n)
}
