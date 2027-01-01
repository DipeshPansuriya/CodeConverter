//! The C# reader of the project graph (PLAN-V2 section 4, step S2).
//!
//! Read only: nothing of the source is built or run, and no setting value is
//! taken into the graph. A link is exact (declared), inferred (a convention
//! named in its reason) or unknown; what cannot be told apart is never picked.

mod code;
mod declare;
pub(super) mod manifest;
#[cfg(test)]
mod route_tests;
mod routes;
mod stores;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use conv_core::graph::{Builder, Graph, Node as GraphNode, NodeKind};
use conv_core::model::{
    FileIndex, Options, Outcome, Plan, Project, Severity, SourceFile, Symbol, SymbolId,
};
use tree_sitter::{Node, Parser, Tree};

use super::rules::types::{Lookup, Project as Names};
use super::{detect, index};

const LANGUAGE: &str = "c-sharp";

/// The graph of the C# sources of the folder that `detect` would convert.
pub fn analyze(project: &Project) -> Outcome<Graph> {
    let sources: Vec<&SourceFile> = match detect::detect(project) {
        Some(found) => {
            let wanted: std::collections::BTreeSet<String> = found.sources.into_iter().collect();
            project
                .files
                .iter()
                .filter(|f| wanted.contains(&f.path))
                .collect()
        }
        None => project
            .files
            .iter()
            .filter(|f| detect::extension(&f.path) == "cs")
            .collect(),
    };
    let mut sources = sources;
    sources.sort_by(|a, b| a.path.cmp(&b.path));
    let mut diagnostics = Vec::new();
    let mut files = Vec::new();
    let mut parsed = Vec::new();
    let mut parser = Parser::new();
    let ready = parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_ok();
    // A file with templates is drawn as it is converted: with the classes made.
    let (made, mut longer) = super::made_classes(project);
    let longer: Vec<SourceFile> = sources
        .iter()
        .filter_map(|f| Some(SourceFile::new(f.path.clone(), longer.remove(&f.path)?)))
        .collect();
    for source in sources {
        let source = longer
            .iter()
            .find(|f| f.path == source.path)
            .unwrap_or(source);
        let read = index::index(source);
        diagnostics.extend(read.diagnostics);
        let tree = ready.then(|| parser.parse(&source.text, None)).flatten();
        if let Some(tree) = tree {
            files.push(read.value);
            parsed.push((source, tree));
        }
    }
    let plan = Plan {
        options: Options {
            name: "analysis".into(),
            llm: false,
        },
        files,
        names: Default::default(),
        batches: Vec::new(),
    };
    let names = Names::new(&plan);
    let mut graph = Builder::default();
    let mut world = declare::declare(&names, &plan.files, &parsed, &mut graph);
    stores::bind(&mut world);
    let world = code::read(world, &mut graph);
    declare::injections(&world, &mut graph);
    stores::engines(&world, &mut graph);
    routes::read(&world, &mut graph);
    for screen in super::mapped::screens(project) {
        let node = GraphNode::new(
            format!("unread:{}", screen.what),
            NodeKind::Unknown,
            screen.what,
            LANGUAGE,
        )
        .at(&screen.file, screen.line)
        .fact(
            "reason",
            "found and not converted: a user interface is outside an API conversion",
        );
        graph.node(node);
    }
    manifest::read(project, &plan.files, &mut graph);
    let errors = diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let mut graph = graph.finish();
    // A made function says which template it comes from.
    for node in &mut graph.nodes {
        let template = made
            .made
            .iter()
            .chain(&made.bases)
            .find(|(_, _, class)| node.id.split(['.', ':', '(', '#']).any(|p| p == class));
        if let Some((template, arg, _)) = template {
            node.facts
                .insert("made from".to_owned(), format!("{template}<{arg}>"));
        }
    }
    Outcome {
        value: graph,
        diagnostics: errors,
    }
}

fn type_id(id: &SymbolId) -> String {
    format!("t:{}", id.0)
}

fn function_id(id: &SymbolId) -> String {
    format!("f:{}", id.0)
}

/// A written type: `List<Article>?` is `List` of `Article`.
#[derive(Clone, Debug, Default)]
struct Ty<'a> {
    /// The last part of the name, without namespace and type arguments.
    name: String,
    args: Vec<Ty<'a>>,
    /// The project type it names, if exactly one.
    decl: Option<&'a Symbol>,
}

/// Depth of nested type arguments that is still read.
const TYPE_DEPTH: usize = 8;

fn written<'a>(names: &Names<'a>, text: &str, scope: Option<&Symbol>, depth: usize) -> Ty<'a> {
    let text = text.trim().trim_end_matches('?').trim();
    if depth >= TYPE_DEPTH {
        return Ty::default();
    }
    if let Some(element) = text.strip_suffix("[]") {
        return Ty {
            name: "[]".into(),
            args: vec![written(names, element, scope, depth + 1)],
            decl: None,
        };
    }
    let (base, inner) = match text.split_once('<') {
        Some((base, rest)) => (base, rest.strip_suffix('>').unwrap_or(rest)),
        None => (text, ""),
    };
    let mut args = Vec::new();
    let (mut level, mut start) = (0i32, 0);
    for (at, c) in inner.char_indices() {
        match c {
            '<' | '(' | '[' => level += 1,
            '>' | ')' | ']' => level -= 1,
            ',' if level == 0 => {
                args.push(written(names, &inner[start..at], scope, depth + 1));
                start = at + 1;
            }
            _ => {}
        }
    }
    if !inner.is_empty() {
        args.push(written(names, &inner[start..], scope, depth + 1));
    }
    let base = base.trim();
    let decl = match names.lookup(base, scope) {
        Lookup::One(found) => Some(found),
        _ => None,
    };
    Ty {
        name: base.rsplit('.').next().unwrap_or(base).to_owned(),
        args,
        decl,
    }
}

/// Every node below `root`, in source order, without recursion.
fn walk(root: Node<'_>) -> Vec<Node<'_>> {
    // Asked for once or more for each function of the graph.
    conv_core::stop::point();
    let mut found = Vec::new();
    let mut cursor = root.walk();
    loop {
        found.push(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.node() == root {
                return found;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

fn source<'t>(node: Node<'_>, text: &'t str) -> &'t str {
    text.get(node.byte_range()).unwrap_or("")
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk()).collect()
}

/// The parsed sources by path.
type Parsed<'p> = BTreeMap<&'p str, (&'p SourceFile, &'p Tree)>;

fn by_path<'p>(parsed: &'p [(&'p SourceFile, Tree)]) -> Parsed<'p> {
    parsed
        .iter()
        .map(|(f, t)| (f.path.as_str(), (*f, t)))
        .collect()
}

/// The indexed files that have a tree.
fn indexed<'a, 'p>(files: &'a [FileIndex], parsed: &Parsed<'p>) -> Vec<&'a FileIndex> {
    files
        .iter()
        .filter(|f| parsed.contains_key(f.path.as_str()))
        .collect()
}
