//! Output names, name map and batch order. PLAN.md step 6.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{
    Code, Diagnostic, FileIndex, Location, NameEntry, NameMap, Options, Outcome, Plan, Symbol,
    SymbolKind,
};

use super::layout::{Layout, MAIN, property_name, static_constructor};

/// Name map and batches. The same files give the same plan in any order.
pub fn plan(files: &[FileIndex], opts: &Options) -> Outcome<Plan> {
    let mut files = files.to_vec();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let layout = Layout::of(&files);
    let mut entries = Vec::new();
    let mut diagnostics = Vec::new();
    for file in &files {
        let out = &layout.files[&file.path];
        let entry = out.output_path == MAIN;
        let rule = match (out.renamed, entry) {
            (true, _) => "BE-W001",
            (false, true) => "BE-R002",
            (false, false) => "BE-R001",
        };
        if out.renamed {
            let why = out.reason.as_deref().unwrap_or_default();
            let mut d = Diagnostic::coded("BE-W001", format!("{}: {why}", file.path));
            d.location = Some(at(&file.path, 1));
            diagnostics.push(d);
        }
        entries.push(NameEntry {
            source_path: file.path.clone(),
            symbol: None,
            source_name: out.stem.clone(),
            kind: SymbolKind::File,
            output_path: out.output_path.clone(),
            output_module: Vec::new(),
            output_name: out.name.clone(),
            rule: Code::new(rule),
            reason: out.reason.clone(),
        });
        for symbol in &file.symbols {
            let Some(placed) = layout.placed(&symbol.id) else {
                continue;
            };
            if placed.renamed {
                let why = placed.reason.unwrap_or_default();
                let source = match symbol.kind {
                    SymbolKind::Accessor => {
                        format!("{}.{}", property_name(symbol), symbol.name)
                    }
                    _ => symbol.name.clone(),
                };
                let message = format!("{source} is written as {}: {why}", placed.name);
                let mut d = Diagnostic::coded("BE-W001", message);
                d.location = Some(at(&file.path, symbol.span.start_line));
                d.symbol = Some(symbol.id.clone());
                diagnostics.push(d);
            }
            if static_constructor(symbol) {
                let message = format!(
                    "{}: the static constructor is written as {} and nothing runs it",
                    symbol.name, placed.name
                );
                let mut d = Diagnostic::coded("BE-W021", message);
                d.location = Some(at(&file.path, symbol.span.start_line));
                d.symbol = Some(symbol.id.clone());
                diagnostics.push(d);
            }
            let rule = if placed.renamed {
                "BE-W001"
            } else {
                rule_of(symbol)
            };
            entries.push(NameEntry {
                source_path: file.path.clone(),
                symbol: Some(symbol.id.clone()),
                source_name: symbol.name.clone(),
                kind: symbol.kind,
                output_path: placed.output_path.clone(),
                output_module: placed.module.clone(),
                output_name: placed.name.clone(),
                rule: Code::new(rule),
                reason: placed.reason.map(str::to_owned),
            });
        }
    }
    let batches = batches(&files);
    Outcome {
        value: Plan {
            options: opts.clone(),
            files,
            names: NameMap { entries },
            batches,
        },
        diagnostics,
    }
}

fn at(path: &str, line: u32) -> Location {
    Location {
        path: path.to_owned(),
        line,
        column: 1,
    }
}

fn is_type(kind: SymbolKind) -> bool {
    use SymbolKind::{Class, Enum, Interface, Record, Struct};
    matches!(kind, Class | Record | Struct | Interface | Enum)
}

/// The rule that writes a symbol. Not exhaustive: kinds can be added.
fn rule_of(symbol: &Symbol) -> &'static str {
    if is_type(symbol.kind) && symbol.parent.is_some() {
        return "BE-R004";
    }
    match symbol.kind {
        SymbolKind::File => "BE-R001",
        SymbolKind::Class | SymbolKind::Struct => "BE-R003",
        SymbolKind::Constructor => "BE-R006",
        SymbolKind::Property | SymbolKind::Field | SymbolKind::Accessor => "BE-R007",
        SymbolKind::Record => "BE-R008",
        SymbolKind::Enum | SymbolKind::EnumMember => "BE-R009",
        SymbolKind::Interface => "BE-R010",
        SymbolKind::Endpoint => "BE-X013",
        SymbolKind::Function => "BE-X014",
        _ => "BE-R005",
    }
}

// ---- batches ----

/// The names in a type as written: `Task<List<Order?>>` has three.
fn words(type_name: &str) -> impl Iterator<Item = &str> {
    type_name
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// For each file, the files whose types its declarations name. Method bodies
/// are not in the index, so they do not count.
fn dependencies(files: &[FileIndex]) -> Vec<BTreeSet<usize>> {
    // Type name to the files that declare it, with the namespace.
    let mut declared: BTreeMap<&str, Vec<(usize, &str)>> = BTreeMap::new();
    let mut parts: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, file) in files.iter().enumerate() {
        for symbol in file.symbols.iter().filter(|s| is_type(s.kind)) {
            declared
                .entry(&symbol.name)
                .or_default()
                .push((i, &symbol.namespace));
            if symbol.modifiers.iter().any(|m| m == "partial") {
                parts
                    .entry((&symbol.namespace, &symbol.name))
                    .or_default()
                    .push(i);
            }
        }
    }
    let mut needs = vec![BTreeSet::new(); files.len()];
    for (i, file) in files.iter().enumerate() {
        for symbol in &file.symbols {
            let types = symbol
                .bases
                .iter()
                .chain(&symbol.type_name)
                .chain(symbol.params.iter().map(|p| &p.type_name));
            for word in types.flat_map(|t| words(t)) {
                let Some(candidates) = declared.get(word) else {
                    continue;
                };
                // Those the file can see; all if none is visible that way.
                let visible = |namespace: &str| {
                    symbol.namespace == namespace
                        || symbol.namespace.starts_with(&format!("{namespace}."))
                        || file.imports.iter().any(|u| u == namespace)
                };
                let any = !candidates.iter().any(|(_, n)| visible(n));
                needs[i].extend(
                    candidates
                        .iter()
                        .filter(|(_, n)| any || visible(n))
                        .map(|(file, _)| *file),
                );
            }
        }
    }
    // The other parts of a partial class come after its home.
    for ((_, name), mut declaring) in parts {
        declaring.sort_by_key(|i| {
            let path = files[*i].path.rsplit('/').next().unwrap_or_default();
            path.strip_suffix(".cs") != Some(name)
        });
        for other in declaring.iter().skip(1) {
            needs[*other].insert(declaring[0]);
        }
    }
    for (i, set) in needs.iter_mut().enumerate() {
        set.remove(&i);
    }
    needs
}

/// Files in levels: each batch needs only earlier ones. Files that need each
/// other (a cycle) share a batch. Tarjan without recursion.
fn batches(files: &[FileIndex]) -> Vec<Vec<String>> {
    let needs: Vec<Vec<usize>> = dependencies(files)
        .into_iter()
        .map(|set| set.into_iter().collect())
        .collect();
    const UNSEEN: usize = usize::MAX;
    let mut order = vec![UNSEEN; files.len()];
    let mut low = vec![0; files.len()];
    let mut level = vec![UNSEEN; files.len()];
    let mut stack = Vec::new();
    let mut seen = 0;
    let mut result: Vec<Vec<usize>> = Vec::new();
    for start in 0..files.len() {
        if order[start] != UNSEEN {
            continue;
        }
        // Node and the next of its dependencies to visit.
        let mut work = vec![(start, 0)];
        while let Some((node, next)) = work.pop() {
            if next == 0 {
                order[node] = seen;
                low[node] = seen;
                seen += 1;
                stack.push(node);
            }
            if let Some(&other) = needs[node].get(next) {
                work.push((node, next + 1));
                if order[other] == UNSEEN {
                    work.push((other, 0));
                } else if level[other] == UNSEEN {
                    low[node] = low[node].min(order[other]);
                }
                continue;
            }
            if let Some(&(above, _)) = work.last() {
                low[above] = low[above].min(low[node]);
            }
            if low[node] != order[node] {
                continue;
            }
            // `node` closes a component; what it needs outside has a level.
            let from = stack.iter().rposition(|n| *n == node).unwrap_or(0);
            let component = stack.split_off(from);
            let above = component
                .iter()
                .flat_map(|n| &needs[*n])
                .filter(|n| level[**n] != UNSEEN)
                .map(|n| level[*n] + 1)
                .max()
                .unwrap_or(0);
            if result.len() <= above {
                result.resize_with(above + 1, Vec::new);
            }
            for n in component {
                level[n] = above;
                result[above].push(n);
            }
        }
    }
    result
        .into_iter()
        .map(|mut batch| {
            batch.sort_unstable();
            batch.into_iter().map(|i| files[i].path.clone()).collect()
        })
        .collect()
}
