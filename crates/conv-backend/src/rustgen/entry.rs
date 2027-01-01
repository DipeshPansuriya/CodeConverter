//! What the entry file declares: the stubs of its top-level functions for
//! `main.rs`, and `Program_types.rs` for its types (rule book 2.15). The C#
//! rules replace both with what they write from the source.

use std::collections::BTreeMap;

use conv_core::model::{FileIndex, OutputFile, Part, Plan, Symbol, SymbolKind};

use super::ident::{allow_lint, allow_type_lint};
use super::layout::{Layout, MAIN, marked};
use super::stub::{clean, origin};

/// A function with no parameters that panics: the source is not at hand.
fn location_stub(layout: &Layout, path: &str, symbol: &Symbol, indent: &str) -> Option<Part> {
    let name = &layout.placed(&symbol.id)?.name;
    let code = if marked(symbol) {
        "BE-X015"
    } else if symbol.kind == SymbolKind::Function {
        "BE-X014"
    } else {
        "BE-X001"
    };
    let allow = allow_lint(name).map_or_else(String::new, |a| format!("{indent}{a}"));
    // Braces are doubled: the message is a format string.
    let message = format!("{code}: {} not converted", clean(&symbol.name));
    let message = format!("{message:?}").replace('{', "{{").replace('}', "}}");
    let text = format!(
        "\n{indent}{}{allow}{indent}pub fn {name}() -> crate::conv_runtime::AppResult<()> {{\n{indent}    unimplemented!({message})\n{indent}}}\n",
        origin(code, path, symbol),
    );
    Some(Part::function(symbol.id.clone(), text.clone(), text))
}

fn entry_file<'a>(plan: &'a Plan, layout: &Layout) -> Option<&'a FileIndex> {
    plan.files
        .iter()
        .find(|f| layout.output_path(&f.path) == Some(MAIN))
}

/// The stubs of the top-level functions of the entry file (`BE-X014`). Those of
/// other files are written with their file.
pub(super) fn entry_functions(plan: &Plan, layout: &Layout) -> Vec<Part> {
    let Some(file) = entry_file(plan, layout) else {
        return Vec::new();
    };
    file.symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::Function)
        .filter_map(|s| location_stub(layout, &file.path, s, ""))
        .collect()
}

#[derive(Default)]
struct Module {
    parts: Vec<Part>,
    below: BTreeMap<String, Module>,
}

impl Module {
    fn write(self, out: &mut Vec<Part>) {
        out.extend(self.parts);
        for (name, module) in self.below {
            let allow = allow_lint(&name).unwrap_or_default();
            out.push(Part::fixed(format!("{allow}pub mod {name} {{\n")));
            module.write(out);
            out.push(Part::fixed("}\n"));
        }
    }
}

/// The types of the entry file as empty types, each function a stub. `None` if
/// the entry file declares no type.
pub(super) fn entry_types(plan: &Plan, layout: &Layout) -> Option<OutputFile> {
    use SymbolKind::{Accessor, Class, Constructor, Enum, Interface, Method, Record, Struct};
    let file = entry_file(plan, layout)?;
    let path = layout.types_path()?;
    let mut root = Module::default();
    for symbol in &file.symbols {
        if !matches!(symbol.kind, Class | Record | Struct | Interface | Enum) {
            continue;
        }
        let Some(placed) = layout.placed(&symbol.id) else {
            continue;
        };
        let home = layout.writes_struct(&symbol.id) && layout.is_home(&symbol.id);
        let members = file
            .symbols
            .iter()
            .filter(|s| s.parent.as_ref() == Some(&symbol.id));
        let name = &placed.name;
        let allow = allow_type_lint(name).unwrap_or_default();
        let module = placed.module.iter().fold(&mut root, |module, below| {
            module.below.entry(below.clone()).or_default()
        });
        match symbol.kind {
            Enum if home => {
                let mut text = format!("{allow}pub enum {name} {{\n");
                for member in members.filter_map(|m| layout.placed(&m.id)) {
                    let allow = allow_type_lint(&member.name).unwrap_or_default();
                    text.push_str(&format!("{allow}{},\n", member.name));
                }
                text.push_str("}\n");
                module.parts.push(Part::fixed(text));
            }
            // Its methods are lines of the trait, which the C# rules write.
            Interface if home => {
                let text = format!("{allow}pub trait {name}: Send + Sync {{}}\n");
                module.parts.push(Part::fixed(text));
            }
            Enum | Interface => {}
            _ => {
                if home {
                    let text = format!("{allow}pub struct {name};\n");
                    module.parts.push(Part::fixed(text));
                }
                let stubs: Vec<Part> = members
                    .filter(|m| matches!(m.kind, Method | Constructor | Accessor))
                    .filter_map(|m| location_stub(layout, &file.path, m, "    "))
                    .collect();
                if let Some(of) = layout.type_path(&symbol.id).filter(|_| !stubs.is_empty()) {
                    module.parts.push(Part::fixed(format!("impl {of} {{")));
                    module.parts.extend(stubs);
                    module.parts.push(Part::fixed("}\n"));
                }
            }
        }
    }
    let mut parts = vec![Part::fixed(layout.mod_lines(path))];
    root.write(&mut parts);
    Some(OutputFile {
        path: path.to_owned(),
        parts,
    })
}
