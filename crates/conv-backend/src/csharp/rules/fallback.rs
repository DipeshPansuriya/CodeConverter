//! What can be replaced when a generated item does not compile: a written file
//! is cut into one part per item outside the function bodies, each with the
//! stand-in that takes its place. `conv_core::verify` puts it there when the
//! build blames that part. The text of the file does not change here.
//!
//! A stand-in holds names the writer chose and nothing of the source. A type
//! becomes an enum with no variant: no value of it can exist, so nothing can
//! serve or accept it.

use std::collections::BTreeMap;

use conv_core::model::{Item, OutputFile, Part, Plan, SymbolId, SymbolKind};
use syn::spanned::Spanned;

use crate::rustgen::{Layout, allow_lint};

/// What is left of a part with no stand-in.
const NOTHING: &str = "// not converted: converter fault, see REPORT.md\n";
/// Derives a type with no variant can have. `Default` it cannot.
const DERIVES: [&str; 7] = [
    "Debug",
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "Hash",
    "serde :: Serialize",
];

/// The source file and line a generated name was written for.
pub(super) type Origins = BTreeMap<String, (String, u32)>;

/// Where each name written to `output` comes from.
pub(super) fn origins(plan: &Plan, output: &str) -> Origins {
    let layout = Layout::new(plan);
    let mut found = Origins::new();
    for file in &plan.files {
        for symbol in &file.symbols {
            let at = (file.path.clone(), symbol.span.start_line);
            if let Some(handler) = layout.handler_name(&symbol.id) {
                found.insert(handler.to_owned(), at.clone());
            }
            let Some(placed) = layout.placed(&symbol.id) else {
                continue;
            };
            let name = placed.name.trim_start_matches("r#").to_owned();
            let is_type = matches!(
                symbol.kind,
                SymbolKind::Class
                    | SymbolKind::Record
                    | SymbolKind::Struct
                    | SymbolKind::Interface
                    | SymbolKind::Enum
            );
            // A type wins over a member of the same name.
            if placed.output_path == output && (is_type || !found.contains_key(&name)) {
                found.insert(name, at);
            }
        }
    }
    found
}

/// One stretch of lines that becomes a part of its own.
struct Unit {
    start: usize,
    end: usize,
    name: String,
    /// The generated name, to find the source by.
    of: String,
    stand_in: String,
    with: Vec<usize>,
    /// Lines of the function parts that go with it.
    takes: Vec<usize>,
    /// Set on the units of an `impl` of this type.
    implements: Option<String>,
    /// A struct or enum of this name.
    declares: Option<String>,
}

struct Cut<'a> {
    units: Vec<Unit>,
    lines: &'a [&'a str],
    /// Lines that a function part owns, 1-based.
    owned: BTreeMap<usize, SymbolId>,
    routes: bool,
}

fn lines_of(node: &impl Spanned) -> (usize, usize) {
    let span = node.span();
    (span.start().line, span.end().line)
}

/// The names of the derives of an item that a stand-in keeps.
fn derives(attributes: &[syn::Attribute]) -> String {
    let mut kept = Vec::new();
    for attribute in attributes.iter().filter(|a| a.path().is_ident("derive")) {
        let _ = attribute.parse_nested_meta(|meta| {
            let name = meta
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>()
                .join(" :: ");
            if DERIVES.contains(&name.as_str()) || name == "serde :: Deserialize" {
                kept.push(name.replace(' ', ""));
            }
            Ok(())
        });
    }
    if kept.is_empty() {
        String::new()
    } else {
        format!("#[derive({})]\n", kept.join(", "))
    }
}

fn last_name(path: &syn::Path) -> Option<String> {
    path.segments.last().map(|s| s.ident.to_string())
}

fn type_name(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => last_name(&path.path),
        _ => None,
    }
}

/// The types of the file that an `impl` is about: the one it is for, and those
/// named by the trait, as in `impl From<Level> for i32`.
fn implemented(item: &syn::ItemImpl) -> Vec<String> {
    let mut names: Vec<String> = type_name(&item.self_ty).into_iter().collect();
    let arguments =
        item.trait_
            .as_ref()
            .and_then(|(path, _)| match &path.segments.last()?.arguments {
                syn::PathArguments::AngleBracketed(a) => Some(&a.args),
                _ => None,
            });
    for argument in arguments.into_iter().flatten() {
        if let syn::GenericArgument::Type(ty) = argument {
            names.extend(type_name(ty));
        }
    }
    names
}

impl Cut<'_> {
    fn owns(&self, start: usize, end: usize) -> bool {
        self.owned.range(start..=end).next().is_some()
    }

    fn unit(&mut self, range: (usize, usize), name: String, of: &str, stand_in: String) -> usize {
        self.units.push(Unit {
            start: range.0,
            end: range.1,
            name,
            of: of.trim_start_matches("r#").to_owned(),
            stand_in,
            with: Vec::new(),
            takes: Vec::new(),
            implements: None,
            declares: None,
        });
        self.units.len() - 1
    }

    /// The first line from `start` that opens a block.
    fn opening(&self, start: usize, end: usize) -> usize {
        (start..=end)
            .find(|n| self.lines[n - 1].trim_end().ends_with('{'))
            .unwrap_or(start)
    }

    /// The header of a block with its members and the closing line: what is
    /// inside goes when the header goes. The units made are returned.
    fn block(
        &mut self,
        range: (usize, usize),
        name: String,
        of: &str,
        stand_in: String,
        inner: impl FnOnce(&mut Self),
    ) -> Option<usize> {
        let (start, end) = range;
        let open = self.opening(start, end);
        if open >= end {
            return (!self.owns(start, end)).then(|| self.unit(range, name, of, stand_in));
        }
        let header = self.unit((start, open), name.clone(), of, stand_in);
        inner(self);
        self.unit((end, end), name, of, NOTHING.into());
        self.units[header].with = (header + 1..self.units.len()).collect();
        self.units[header].takes = self
            .owned
            .range(open + 1..end)
            .map(|(line, _)| *line)
            .collect();
        Some(header)
    }

    fn item(&mut self, item: &syn::Item) {
        let (start, end) = lines_of(item);
        match item {
            syn::Item::Use(_) => {
                let of = self.lines[start - 1]
                    .trim()
                    .trim_end_matches(';')
                    .rsplit("::")
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                self.unit((start, end), format!("import of {of}"), &of, NOTHING.into());
            }
            syn::Item::Struct(s) => self.declaration(item, "struct", &s.ident, &s.attrs),
            syn::Item::Enum(e) => self.declaration(item, "enum", &e.ident, &e.attrs),
            syn::Item::Static(s) if !self.owns(start, end) => {
                let of = s.ident.to_string();
                self.unit((start, end), format!("static {of}"), &of, NOTHING.into());
            }
            syn::Item::Const(c) if !self.owns(start, end) && c.ident != "CONV_PORT" => {
                let of = c.ident.to_string();
                self.unit((start, end), format!("constant {of}"), &of, NOTHING.into());
            }
            syn::Item::Fn(f) if !self.owns(start, end) => {
                let of = f.sig.ident.to_string();
                if of == "main" || of == "router" {
                    return;
                }
                let handler = self.routes && (of.starts_with("route_") || of.starts_with("map_"));
                let stand_in = if handler { closed(&of) } else { NOTHING.into() };
                let what = if handler { "route handler" } else { "function" };
                self.unit((start, end), format!("{what} {of}"), &of, stand_in);
            }
            syn::Item::Trait(t) => {
                let of = t.ident.to_string();
                let stand_in = format!("pub trait {of}: Send + Sync {{}}\n");
                self.block((start, end), format!("trait {of}"), &of, stand_in, |_| {});
            }
            syn::Item::Impl(i) => {
                let types = implemented(i);
                let of = type_name(&i.self_ty).unwrap_or_default();
                let trait_name = i.trait_.as_ref().and_then(|(p, _)| last_name(p));
                let name = match &trait_name {
                    Some(t) => format!("impl of {t} for {of}"),
                    None => format!("impl of {of}"),
                };
                let from = self.units.len();
                self.block((start, end), name, &of, NOTHING.into(), |cut| {
                    for member in &i.items {
                        let range = lines_of(member);
                        let member = match member {
                            syn::ImplItem::Fn(f) => f.sig.ident.to_string(),
                            syn::ImplItem::Const(c) => c.ident.to_string(),
                            syn::ImplItem::Type(t) => t.ident.to_string(),
                            _ => continue,
                        };
                        if !cut.owns(range.0, range.1) {
                            let name = format!("member {of}::{member}");
                            cut.unit(range, name, &member, NOTHING.into());
                        }
                    }
                });
                for unit in &mut self.units[from..] {
                    unit.implements = types.first().cloned();
                }
                // `impl From<Level> for i32` goes with `Level`.
                if let (Some(unit), Some(other)) = (self.units.get_mut(from), types.get(1)) {
                    unit.implements = Some(other.clone());
                    for unit in &mut self.units[from + 1..] {
                        unit.implements = Some(other.clone());
                    }
                }
            }
            syn::Item::Mod(m) => {
                let Some((_, items)) = &m.content else {
                    return;
                };
                let of = m.ident.to_string();
                self.block(
                    (start, end),
                    format!("module {of}"),
                    &of,
                    NOTHING.into(),
                    |cut| {
                        for item in items {
                            cut.item(item);
                        }
                    },
                );
            }
            _ => {}
        }
    }

    fn declaration(
        &mut self,
        item: &syn::Item,
        kind: &str,
        ident: &syn::Ident,
        attributes: &[syn::Attribute],
    ) {
        let range = lines_of(item);
        let of = ident.to_string();
        let stand_in = format!("{}pub enum {of} {{}}\n", derives(attributes));
        let at = self.unit(range, format!("{kind} {of}"), &of, stand_in);
        self.units[at].declares = Some(of);
    }
}

/// A route handler that answers 501, whatever it was.
fn closed(name: &str) -> String {
    format!(
        "{}async fn {name}() -> crate::conv_runtime::AppResult<axum::response::Response> {{\n    Err(crate::conv_runtime::AppError::not_converted(\"BE-X017\"))\n}}\n",
        allow_lint(name).unwrap_or_default()
    )
}

/// Cuts the fixed parts of a file into items. A file that does not parse stays
/// as it is.
pub(super) fn split(file: &mut OutputFile, source: &str, origins: &Origins) {
    let rendered = file.render();
    let Ok(parsed) = syn::parse_file(&rendered.text) else {
        return;
    };
    let lines: Vec<&str> = rendered.text.split_inclusive('\n').collect();
    let owned = rendered
        .regions
        .iter()
        .flat_map(|r| (r.start_line..=r.end_line).map(|n| (n as usize, r.symbol.clone())))
        .collect();
    let mut cut = Cut {
        units: Vec::new(),
        lines: &lines,
        owned,
        routes: file.path == "src/conv_routes.rs",
    };
    for item in &parsed.items {
        cut.item(item);
    }

    // A type takes its `impl` blocks and their functions with it.
    let ids: Vec<SymbolId> = cut
        .units
        .iter()
        .map(|u| SymbolId(format!("item!{}:{}", file.path, u.start)))
        .collect();
    let mut with: Vec<Vec<SymbolId>> = Vec::new();
    for unit in &cut.units {
        let mut all: Vec<usize> = unit.with.clone();
        let mut takes = unit.takes.clone();
        if let Some(declared) = &unit.declares {
            for (at, other) in cut.units.iter().enumerate() {
                if other.implements.as_ref() == Some(declared) {
                    all.push(at);
                    takes.extend(&other.takes);
                }
            }
        }
        let mut found: Vec<SymbolId> = all.iter().map(|at| ids[*at].clone()).collect();
        found.extend(takes.iter().filter_map(|line| cut.owned.get(line).cloned()));
        found.dedup();
        with.push(found);
    }

    let mut starts: BTreeMap<usize, usize> = BTreeMap::new();
    for (at, unit) in cut.units.iter().enumerate() {
        starts.insert(unit.start, at);
    }
    let by_symbol: BTreeMap<SymbolId, Part> = file
        .parts
        .iter()
        .filter_map(|p| Some((p.symbol.clone()?, p.clone())))
        .collect();
    let mut parts = Vec::new();
    let mut fixed = String::new();
    let mut line = 1;
    while line <= lines.len() {
        let (next, part) = if let Some(symbol) = cut.owned.get(&line) {
            let end = rendered
                .regions
                .iter()
                .find(|r| &r.symbol == symbol)
                .map_or(line, |r| r.end_line as usize);
            (end + 1, by_symbol[symbol].clone())
        } else if let Some(&at) = starts.get(&line) {
            let unit = &cut.units[at];
            let text = lines[unit.start - 1..unit.end].concat();
            let (source_path, line) = origins
                .get(&unit.of)
                .cloned()
                .unwrap_or_else(|| (source.to_owned(), 1));
            let item = Item {
                name: unit.name.clone(),
                source_path,
                line,
                with: with[at].clone(),
            };
            let part = Part::item(ids[at].clone(), text, unit.stand_in.clone(), item);
            (unit.end + 1, part)
        } else {
            fixed.push_str(lines[line - 1]);
            line += 1;
            continue;
        };
        if !fixed.is_empty() {
            parts.push(Part::fixed(std::mem::take(&mut fixed)));
        }
        parts.push(part);
        line = next;
    }
    if !fixed.is_empty() {
        parts.push(Part::fixed(fixed));
    }
    file.parts = parts;
}
