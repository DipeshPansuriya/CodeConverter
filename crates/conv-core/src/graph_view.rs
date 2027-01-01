//! The project graph as a person reads it (PLAN-V2 section 4.1): one offline
//! page (`graph.html`), a plain report (`ANALYSIS.md`) and `graph.json`.
//!
//! Every name comes from untrusted source. In the page a name lives only in a
//! JSON data block with `<`, `>` and `&` escaped, and the program puts it on
//! screen as text, never as markup. A content security policy lets nothing but
//! that program and its style in, and nothing out. In the report a name stands
//! only inside a code span. Both hold names and places, never a setting value.
//!
//! The same graph gives the same bytes; only the status block of the page
//! differs with what a run has converted.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::convert::{Converter, OutputStore};
use crate::fsio::{OutputFolder, TOOL_DIR};
use crate::graph::{Certainty, EdgeKind, Graph, Node, NodeKind, clean};
use crate::model::{Diagnostic, Project, Severity, Skipped};
use crate::pipeline::{self, PipelineError};
use crate::progress;
use crate::report::Counts;
use crate::scan::scan;

/// Most boxes of the first level.
pub const MAX_BOXES: usize = 30;
/// With fewer boxes than this, a folder that has too many folders to show is
/// opened in part.
const FEW_BOXES: usize = 8;
/// Columns of the first level that fit a screen, and boxes in one of them.
const COLUMNS: usize = 4;
const ROWS: usize = 10;

pub const HTML: &str = "analysis/graph.html";
pub const MARKDOWN: &str = "analysis/ANALYSIS.md";
const JSON_NAME: &str = "graph.json";
/// The entry of a status map that holds the totals of the run: no function id.
pub const SAID: &str = "#said";

/// The totals of the run in the words the tiles of the page use.
fn in_page_words(said: &str) -> String {
    said.replacen("need review ", "written, please check ", 1)
        .replacen("manual work ", "left for you ", 1)
}

const PAGE_JS: &str = include_str!("graph_view/page.js");
const PAGE_CSS: &str = include_str!("graph_view/page.css");

/// What the reader of a language makes of a project.
#[derive(Debug, Clone)]
pub struct Drawing {
    pub graph: Graph,
    /// Source files it leaves out by choice, such as tests
    /// (`Detection::skipped`). Every other skipped file is an unknown.
    pub on_purpose: Vec<Skipped>,
}

/// Draws a project; the reader of its language.
pub type Draw<'a> = &'a (dyn Fn(&Project) -> Drawing + Sync);

/// What [`analyze`] did.
#[derive(Debug)]
pub struct Analysis {
    /// Full path of the page.
    pub page: PathBuf,
    pub functions: usize,
    pub routes: usize,
    /// Routes whose path is not all known.
    pub unread_routes: usize,
    pub unread: usize,
    pub left_out: usize,
    /// Files that could not be written.
    pub problems: Vec<Diagnostic>,
}

/// Reads the project in `source` and writes its graph into `out`. Nothing of
/// the project is built or run.
pub fn analyze(
    converter: &dyn Converter,
    draw: Draw<'_>,
    source: &Path,
    out: &Path,
) -> Result<Analysis, PipelineError> {
    let project = scan(source)?;
    let detection = pipeline::detect(converter, &project)?;
    let drawing = catch_unwind(AssertUnwindSafe(|| draw(&project)))
        .map_err(|_| PipelineError::Converter("reading the project graph"))?;
    let folder = OutputFolder::open(&project.root, out)?;
    let (skipped, _) = pipeline::left_out(&project, &detection);
    let problems = write(&folder, &drawing, &skipped, &statuses(folder.root()));
    let model = Model::new(&drawing, &skipped);
    Ok(Analysis {
        page: folder.root().join(HTML),
        functions: model.functions(),
        routes: model.routes.len(),
        unread_routes: model.unread_routes(),
        unread: model.unread.len(),
        left_out: model.left_out.len(),
        problems,
    })
}

/// Writes the three files. One that cannot be written is told, and stops
/// nothing.
pub(crate) fn write(
    folder: &OutputFolder,
    drawing: &Drawing,
    skipped: &[Skipped],
    status: &BTreeMap<String, String>,
) -> Vec<Diagnostic> {
    let files = [
        (
            format!("{TOOL_DIR}/{JSON_NAME}"),
            drawing.graph.to_json().unwrap_or_default(),
        ),
        (MARKDOWN.to_owned(), {
            let mut text = markdown(drawing, skipped);
            if let Some(said) = status.get(SAID) {
                let _ = write!(text, "\n## Conversion so far\n\n{said}\n");
            }
            text
        }),
        (HTML.to_owned(), html(drawing, skipped, status)),
    ];
    files
        .iter()
        .filter_map(|(path, text)| folder.write(path, text).err())
        .map(|e| Diagnostic::new(Severity::Warning, format!("the graph was not written: {e}")))
        .collect()
}

/// The last status said about each function by the run recorded in `out`.
pub fn statuses(out: &Path) -> BTreeMap<String, String> {
    let Ok(Some(log)) = progress::read(out) else {
        return BTreeMap::new();
    };
    let said = log
        .events
        .iter()
        .rev()
        .find_map(|e| Counts::of_event(&e.counts))
        .map(|c| (SAID.to_owned(), c.sentence()));
    log.events
        .into_iter()
        .flat_map(|e| e.items)
        .map(|item| (item.id, item.status))
        .chain(said)
        .collect()
}

/// One part of a project, for a person: a folder of the source.
#[derive(Debug, Clone)]
pub struct Part {
    pub name: String,
    /// Functions to write: no declaration without a body, nothing left out.
    pub functions: usize,
    /// Of those, converted, written and to be checked, and left for a person.
    pub converted: usize,
    pub review: usize,
    pub manual: usize,
    /// The parts it uses, by place in the list.
    pub uses: Vec<usize>,
}

/// The parts of a drawing, with what `status` says is converted.
pub fn parts(
    drawing: &Drawing,
    skipped: &[Skipped],
    status: &BTreeMap<String, String>,
) -> Vec<Part> {
    let model = Model::new(drawing, skipped);
    model
        .boxes
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let of = |state: &str| {
                model
                    .fns
                    .iter()
                    .filter(|f| f.in_box == at && !f.start)
                    .filter(|f| status.get(&f.id).is_some_and(|s| s == state))
                    .count()
            };
            let (converted, review, manual) = (of("converted"), of("needs_review"), of("manual"));
            // Before a run nothing has a state: all are still to write.
            let apart = of("declaration") + of("not_needed");
            Part {
                name: part.name.clone(),
                functions: part.functions.saturating_sub(apart),
                converted,
                review,
                manual,
                uses: model
                    .deps
                    .iter()
                    .filter(|d| d.0 == at && d.1 != at)
                    .map(|d| d.1)
                    .collect(),
            }
        })
        .collect()
}

#[derive(Serialize)]
struct Model {
    title: String,
    boxes: Vec<Box_>,
    /// From a box to a box it uses; the third is true if that is declared.
    deps: Vec<(usize, usize, bool)>,
    fns: Vec<Function>,
    tables: Vec<Table>,
    routes: Vec<Route>,
    services: Vec<Service>,
    unread: Vec<Unread>,
    left_out: Vec<LeftOut>,
    /// Names of packages and of setting keys.
    packages: Vec<(String, String)>,
    #[serde(skip)]
    settings: Vec<String>,
    #[serde(skip)]
    types: usize,
    #[serde(skip)]
    files: usize,
}

#[derive(Serialize)]
struct Box_ {
    name: String,
    functions: usize,
    /// Types with no function of their own.
    types: Vec<String>,
    column: usize,
    row: usize,
}

/// A target and whether the link is declared (else worked out by a rule).
type Link = (usize, bool);

#[derive(Serialize)]
struct Function {
    /// `SymbolId`, as progress writes it.
    id: String,
    name: String,
    #[serde(rename = "type")]
    owner: String,
    #[serde(rename = "box")]
    in_box: usize,
    at: String,
    /// The start-up statements of a file: shown apart, in no count.
    start: bool,
    calls: Vec<Link>,
    reads: Vec<Link>,
    writes: Vec<Link>,
    /// Rows of `unread` that start here.
    unknown: Vec<usize>,
}

#[derive(Serialize)]
struct Table {
    name: String,
    store: String,
    family: String,
}

#[derive(Serialize)]
struct Route {
    method: String,
    path: String,
    handlers: Vec<usize>,
    reads: Vec<usize>,
    writes: Vec<usize>,
    /// Name, and whether what it checks is known.
    guards: Vec<(String, bool)>,
    /// Why it is not known whether anything else is checked; empty if nothing
    /// is left untold.
    not_known: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    prefix: Option<String>,
    /// Links on the way that could not be followed.
    unknowns: usize,
}

#[derive(Serialize)]
struct Service {
    name: String,
    lifetime: String,
    implemented_by: Vec<String>,
    used_by: Vec<String>,
}

#[derive(Serialize)]
struct LeftOut {
    what: String,
    why: String,
}

#[derive(Serialize)]
struct Unread {
    what: String,
    place: String,
    why: String,
}

fn fact<'a>(node: &'a Node, key: &str) -> &'a str {
    node.facts.get(key).map_or("", String::as_str)
}

fn folder_of(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    parts
}

/// The class (or module) of a function: the start of a qualified name, else
/// the last part of its container.
fn owner(node: &Node) -> &str {
    match node.name.rsplit_once('.') {
        Some((owner, _)) => owner,
        None => node.container.rsplit('.').next().unwrap_or(""),
    }
}

/// `Type.name`, without the namespace.
fn label(node: &Node) -> String {
    if node.name.contains('.') || owner(node).is_empty() {
        node.name.clone()
    } else {
        format!("{}.{}", owner(node), node.name)
    }
}

fn place(node: &Node) -> String {
    match (&node.path, node.line) {
        (Some(path), Some(line)) => format!("{path}:{line}"),
        (Some(path), None) => path.clone(),
        _ => String::new(),
    }
}

/// A box of the first level while it is being made.
struct Group<'a> {
    /// Folder of the box, below the folder all of them share.
    at: Vec<&'a str>,
    /// The folders in it and how much each holds.
    holds: Vec<(Vec<&'a str>, usize)>,
    /// What stands for folders too many to show.
    rest: bool,
}

impl<'a> Group<'a> {
    fn weight(&self) -> usize {
        self.holds.iter().map(|(_, n)| n).sum()
    }

    /// The boxes it opens into; empty if there is nothing below it.
    fn parts(&self) -> Vec<Group<'a>> {
        let depth = self.at.len();
        if self.rest || self.holds.iter().all(|(f, _)| f.len() <= depth) {
            return Vec::new();
        }
        let mut parts: BTreeMap<Option<&str>, Group<'a>> = BTreeMap::new();
        for (folder, n) in &self.holds {
            let below = folder.get(depth).copied();
            parts
                .entry(below)
                .or_insert_with(|| Group {
                    at: folder[..depth + usize::from(below.is_some())].to_vec(),
                    holds: Vec::new(),
                    rest: false,
                })
                .holds
                .push((folder.clone(), *n));
        }
        parts.into_values().collect()
    }
}

/// At most [`MAX_BOXES`] folders: the biggest is opened as long as its parts
/// still fit.
fn group(folders: BTreeMap<Vec<&str>, usize>) -> Vec<Group<'_>> {
    let mut groups = vec![Group {
        at: Vec::new(),
        holds: folders.into_iter().collect(),
        rest: false,
    }];
    loop {
        let room = MAX_BOXES + 1 - groups.len();
        let biggest = |fits: &dyn Fn(usize) -> bool| {
            groups
                .iter()
                .enumerate()
                .filter_map(|(at, g)| {
                    let parts = g.parts();
                    (!parts.is_empty() && fits(parts.len())).then_some((at, g.weight(), parts))
                })
                .max_by_key(|(at, weight, _)| (*weight, usize::MAX - at))
        };
        if let Some((at, _, parts)) = biggest(&|n| n <= room) {
            groups.splice(at..=at, parts);
            continue;
        }
        if groups.len() < FEW_BOXES
            && room > 1
            && let Some((at, _, mut parts)) = biggest(&|_| true)
        {
            parts.sort_by_key(|p| (usize::MAX - p.weight(), p.at.clone()));
            let others = parts.split_off(room - 1);
            parts.push(Group {
                at: groups[at].at.clone(),
                holds: others.into_iter().flat_map(|p| p.holds).collect(),
                rest: true,
            });
            groups.splice(at..=at, parts);
            continue;
        }
        break;
    }
    groups.sort_by_key(|g| (g.at.clone(), g.rest));
    groups
}

/// The column of each box: who uses others stands left of them. A link that
/// closes a cycle does not count.
fn columns(count: usize, deps: &[(usize, usize, bool)]) -> Vec<usize> {
    let mut next = vec![Vec::new(); count];
    for &(from, to, _) in deps {
        next[from].push(to);
    }
    let mut state = vec![0u8; count];
    let mut done = Vec::with_capacity(count);
    let mut forward = vec![Vec::new(); count];
    fn visit(
        v: usize,
        next: &[Vec<usize>],
        state: &mut [u8],
        forward: &mut [Vec<usize>],
        done: &mut Vec<usize>,
    ) {
        state[v] = 1;
        for &w in &next[v] {
            if state[w] == 1 {
                continue;
            }
            forward[v].push(w);
            if state[w] == 0 {
                visit(w, next, state, forward, done);
            }
        }
        state[v] = 2;
        done.push(v);
    }
    // At most MAX_BOXES deep.
    for v in 0..count {
        if state[v] == 0 {
            visit(v, &next, &mut state, &mut forward, &mut done);
        }
    }
    let mut column = vec![0; count];
    for &v in done.iter().rev() {
        for &w in &forward[v] {
            column[w] = column[w].max(column[v] + 1);
        }
    }
    column
}

impl Model {
    fn new(drawing: &Drawing, skipped: &[Skipped]) -> Self {
        let graph = &drawing.graph;
        let (left_out, lost): (Vec<&Skipped>, Vec<&Skipped>) =
            skipped.iter().partition(|s| drawing.on_purpose.contains(s));
        let of = |kind: NodeKind| graph.nodes.iter().filter(move |n| n.kind == kind);
        let name_of = |id: &str| {
            graph.node(id).map_or_else(String::new, |n| match n.kind {
                NodeKind::Function => label(n),
                _ => n.name.clone(),
            })
        };

        // Boxes: the folders that hold functions or types.
        let code: Vec<&Node> = graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Function | NodeKind::Type))
            .collect();
        let folders: Vec<Vec<&str>> = code
            .iter()
            .map(|n| folder_of(n.path.as_deref().unwrap_or("")))
            .collect();
        let shared = folders.split_first().map_or(0, |(first, rest)| {
            rest.iter().fold(first.len(), |len, f| {
                first[..len]
                    .iter()
                    .zip(f)
                    .take_while(|(a, b)| a == b)
                    .count()
            })
        });
        let mut weights: BTreeMap<Vec<&str>, usize> = BTreeMap::new();
        for (node, folder) in code.iter().zip(&folders) {
            *weights.entry(folder[shared..].to_vec()).or_default() +=
                usize::from(node.kind == NodeKind::Function);
        }
        let groups = if weights.is_empty() {
            Vec::new()
        } else {
            group(weights)
        };
        let box_of_folder: BTreeMap<&[&str], usize> = groups
            .iter()
            .enumerate()
            .flat_map(|(at, g)| g.holds.iter().map(move |(f, _)| (f.as_slice(), at)))
            .collect();
        let box_of: BTreeMap<&str, usize> = code
            .iter()
            .zip(&folders)
            .filter_map(|(n, f)| Some((n.id.as_str(), *box_of_folder.get(&f[shared..])?)))
            .collect();
        let mut boxes: Vec<Box_> = groups
            .iter()
            .map(|g| {
                let name = g.at.join("/");
                Box_ {
                    name: match (g.rest, name.is_empty()) {
                        (false, false) => name,
                        (false, true) => "(top folder)".into(),
                        (true, false) => format!("{name} (other folders)"),
                        (true, true) => "(other folders)".into(),
                    },
                    functions: 0,
                    types: Vec::new(),
                    column: 0,
                    row: 0,
                }
            })
            .collect();

        let fns_of: Vec<&Node> = of(NodeKind::Function)
            .filter(|n| box_of.contains_key(n.id.as_str()))
            .collect();
        let fn_at: BTreeMap<&str, usize> = fns_of
            .iter()
            .enumerate()
            .map(|(at, n)| (n.id.as_str(), at))
            .collect();
        let tables_of: Vec<&Node> = of(NodeKind::Table).collect();
        let table_at: BTreeMap<&str, usize> = tables_of
            .iter()
            .enumerate()
            .map(|(at, n)| (n.id.as_str(), at))
            .collect();
        let mut fns: Vec<Function> = fns_of
            .iter()
            .map(|n| {
                let in_box = box_of[n.id.as_str()];
                let top = fact(n, "symbol") == "top-level";
                boxes[in_box].functions += usize::from(!top);
                Function {
                    id: n.id.strip_prefix("f:").unwrap_or(&n.id).to_owned(),
                    name: label(n),
                    owner: owner(n).to_owned(),
                    in_box,
                    at: place(n),
                    start: top,
                    calls: Vec::new(),
                    reads: Vec::new(),
                    writes: Vec::new(),
                    unknown: Vec::new(),
                }
            })
            .collect();
        let owners: BTreeSet<(usize, &str)> =
            fns.iter().map(|f| (f.in_box, f.owner.as_str())).collect();
        for node in of(NodeKind::Type) {
            if let Some(&at) = box_of.get(node.id.as_str())
                && !owners.contains(&(at, node.name.as_str()))
            {
                boxes[at].types.push(node.name.clone());
            }
        }

        // A namespace stands for a box only if all its types are in that one.
        let mut space: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for e in &graph.edges {
            if e.kind == EdgeKind::Contains
                && e.from.starts_with("ns:")
                && let Some(&at) = box_of.get(e.to.as_str())
            {
                space.entry(&e.from).or_default().insert(at);
            }
        }
        let file_box: BTreeMap<String, usize> = code
            .iter()
            .filter_map(|n| {
                Some((
                    format!("file:{}", n.path.as_ref()?),
                    *box_of.get(n.id.as_str())?,
                ))
            })
            .collect();

        let mut deps: BTreeMap<(usize, usize), bool> = BTreeMap::new();
        let mut unread = Vec::new();
        let mut told: BTreeSet<&str> = BTreeSet::new();
        for e in &graph.edges {
            let exact = e.certainty == Certainty::Exact;
            if e.certainty == Certainty::Unknown {
                let target = graph.node(&e.to);
                let unknown = target.filter(|n| n.kind == NodeKind::Unknown);
                if let Some(node) = unknown {
                    told.insert(&node.id);
                }
                let from = graph.node(&e.from);
                let mut why = unknown.map_or("", |n| fact(n, "reason")).to_owned();
                if why.is_empty() {
                    why = e.reason.clone().unwrap_or_else(|| "not resolved".into());
                }
                let maybe = unknown.map_or("", |n| fact(n, "candidates"));
                if !maybe.is_empty() {
                    let _ = write!(why, "; could be: {maybe}");
                }
                let mut at = name_of(&e.from);
                if let Some(found) = from.map(place).filter(|p| !p.is_empty()) {
                    let _ = write!(at, " ({found})");
                }
                if let Some(&f) = fn_at.get(e.from.as_str()) {
                    fns[f].unknown.push(unread.len());
                }
                unread.push(Unread {
                    what: name_of(&e.to),
                    place: at,
                    why,
                });
                continue;
            }
            let ends = match e.kind {
                EdgeKind::Calls => {
                    if let (Some(&from), Some(&to)) =
                        (fn_at.get(e.from.as_str()), fn_at.get(e.to.as_str()))
                    {
                        fns[from].calls.push((to, exact));
                    }
                    (box_of.get(e.from.as_str()), box_of.get(e.to.as_str()))
                }
                EdgeKind::Reads | EdgeKind::Writes => {
                    if let (Some(&from), Some(&to)) =
                        (fn_at.get(e.from.as_str()), table_at.get(e.to.as_str()))
                    {
                        let f = &mut fns[from];
                        match e.kind {
                            EdgeKind::Reads => f.reads.push((to, exact)),
                            _ => f.writes.push((to, exact)),
                        }
                    }
                    continue;
                }
                EdgeKind::InjectedInto => (box_of.get(e.to.as_str()), box_of.get(e.from.as_str())),
                EdgeKind::Imports => {
                    let one = space.get(e.to.as_str()).filter(|b| b.len() == 1);
                    (file_box.get(&e.from), one.and_then(|b| b.first()))
                }
                _ => continue,
            };
            if let (Some(&from), Some(&to)) = ends
                && from != to
            {
                *deps.entry((from, to)).or_default() |= exact;
            }
        }
        for node in of(NodeKind::Unknown) {
            if !told.contains(node.id.as_str()) {
                unread.push(Unread {
                    what: node.name.clone(),
                    place: place(node),
                    why: match fact(node, "reason") {
                        "" => "not resolved".into(),
                        why => why.into(),
                    },
                });
            }
        }
        unread.extend(lost.into_iter().map(|s| Unread {
            what: clean(&s.path),
            place: "a source file or folder that was not read".into(),
            why: clean(&s.reason),
        }));
        if graph.dropped > 0 {
            unread.push(Unread {
                what: format!("{} items of the graph", graph.dropped),
                place: String::new(),
                why: "over the size limit of the graph, or a link to something not listed".into(),
            });
        }

        let deps: Vec<(usize, usize, bool)> =
            deps.into_iter().map(|((a, b), e)| (a, b, e)).collect();
        // Deeper chains than fit side by side share columns.
        let mut column = columns(boxes.len(), &deps);
        let deepest = column.iter().copied().max().unwrap_or(0);
        if deepest >= COLUMNS {
            column
                .iter_mut()
                .for_each(|c| *c = *c * COLUMNS / (deepest + 1));
        }
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by_key(|&at| (column[at], at));
        let (mut x, mut y, mut last) = (0, 0, 0);
        for at in order {
            if y > 0 && (column[at] != last || y == ROWS) {
                x += 1;
                y = 0;
            }
            (boxes[at].column, boxes[at].row, last) = (x, y, column[at]);
            y += 1;
        }

        let routes = graph
            .route_traces()
            .into_iter()
            .filter_map(|trace| {
                let node = graph.node(&trace.route)?;
                let route = node.route.as_ref()?;
                let tables = |ids: &BTreeSet<String>| {
                    ids.iter()
                        .filter_map(|id| table_at.get(id.as_str()).copied())
                        .collect()
                };
                Some(Route {
                    not_known: fact(node, "not_known").to_owned(),
                    method: route.method.clone(),
                    path: route.path.clone(),
                    handlers: trace
                        .handlers
                        .iter()
                        .filter_map(|id| fn_at.get(id.as_str()).copied())
                        .collect(),
                    reads: tables(&trace.reads),
                    writes: tables(&trace.writes),
                    guards: route
                        .guards
                        .iter()
                        .map(|g| (g.name.clone(), g.known))
                        .collect(),
                    prefix: node.facts.get("prefix").cloned(),
                    unknowns: trace.unknowns,
                })
            })
            .collect();

        let services = of(NodeKind::Provider)
            .map(|node| {
                let linked = |kind: EdgeKind| {
                    let names: BTreeSet<String> = graph
                        .edges
                        .iter()
                        .filter(|e| e.kind == kind && e.from == node.id)
                        .map(|e| name_of(&e.to))
                        .collect();
                    names.into_iter().collect()
                };
                Service {
                    name: node.name.clone(),
                    lifetime: fact(node, "lifetime").to_owned(),
                    implemented_by: linked(EdgeKind::ImplementedBy),
                    used_by: linked(EdgeKind::InjectedInto),
                }
            })
            .collect();

        let projects: Vec<&str> = of(NodeKind::Project).map(|n| n.name.as_str()).collect();
        Self {
            title: if projects.is_empty() {
                "your project".into()
            } else {
                projects.join(", ")
            },
            boxes,
            deps,
            fns,
            tables: tables_of
                .iter()
                .map(|n| Table {
                    name: n.name.clone(),
                    store: fact(n, "store").to_owned(),
                    family: fact(n, "family").to_owned(),
                })
                .collect(),
            routes,
            services,
            unread,
            left_out: left_out
                .into_iter()
                .map(|s| LeftOut {
                    what: clean(&s.path),
                    why: clean(&s.reason),
                })
                .collect(),
            packages: of(NodeKind::Package)
                .map(|n| (n.name.clone(), fact(n, "version").to_owned()))
                .collect(),
            settings: of(NodeKind::ConfigKey).map(|n| n.name.clone()).collect(),
            types: of(NodeKind::Type).count(),
            files: of(NodeKind::File).count(),
        }
    }
}

/// JSON that may stand in a `<script>` element: nothing in it can end the
/// element or open a comment, and it has no line break of its own.
fn script_data(value: &impl Serialize) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".into())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut three = [0; 3];
        three[..chunk.len()].copy_from_slice(chunk);
        let n = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A source of the security policy: the hash of one element's text.
fn hash(text: &str) -> String {
    format!("'sha256-{}'", base64(&Sha256::digest(text.as_bytes())))
}

/// The page. `status` is by `SymbolId` and only colours.
pub fn html(drawing: &Drawing, skipped: &[Skipped], status: &BTreeMap<String, String>) -> String {
    let model = Model::new(drawing, skipped);
    let said = status.get(SAID).map(|s| in_page_words(s));
    let mut status: BTreeMap<&str, &str> = model
        .fns
        .iter()
        .filter_map(|f| Some((f.id.as_str(), status.get(&f.id)?.as_str())))
        .collect();
    if let Some(said) = &said {
        status.insert(SAID, said);
    }
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         script-src {script}; style-src {style}; base-uri 'none'; form-action 'none'\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <title>Project graph</title>\n<style>{PAGE_CSS}</style>\n</head>\n<body>\n\
         <header><h1>Project graph</h1><nav aria-label=\"Views\"></nav></header>\n\
         <main><noscript>This page needs JavaScript. ANALYSIS.md beside it says the same in \
         plain text.</noscript></main>\n\
         <script type=\"application/json\" id=\"data\">{data}</script>\n\
         <script type=\"application/json\" id=\"status\">{status}</script>\n\
         <script>{PAGE_JS}</script>\n</body>\n</html>\n",
        script = hash(PAGE_JS),
        style = hash(PAGE_CSS),
        data = script_data(&model),
        status = script_data(&status),
    )
}

/// A name of the source in a code span, which a table cell may hold too.
fn code(text: &str) -> String {
    let text = clean(text).replace('`', "'").replace('|', "\\|");
    if text.trim().is_empty() {
        "-".into()
    } else {
        format!("`{text}`")
    }
}

fn list<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<String> = names.into_iter().map(code).collect();
    if names.is_empty() {
        "-".into()
    } else {
        names.join(", ")
    }
}

fn section(out: &mut String, title: &str, head: &[&str], rows: Vec<Vec<String>>, none: &str) {
    let _ = writeln!(out, "\n## {title}\n");
    if rows.is_empty() {
        let _ = writeln!(out, "{none}");
        return;
    }
    let _ = writeln!(out, "| {} |", head.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(head.len()));
    for row in rows {
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
}

impl Model {
    /// Functions of the source; the start-up statements are not one.
    fn functions(&self) -> usize {
        self.boxes.iter().map(|b| b.functions).sum()
    }

    fn unread_routes(&self) -> usize {
        self.routes
            .iter()
            .filter(|r| r.path.contains("{?}"))
            .count()
    }
}

/// `ANALYSIS.md`. It says nothing about a run, so it never changes with one.
pub fn markdown(drawing: &Drawing, skipped: &[Skipped]) -> String {
    let graph = &drawing.graph;
    let m = Model::new(drawing, skipped);
    let mut out = String::new();
    let _ = writeln!(out, "# What is in {}\n", code(&m.title));
    if m.routes.is_empty() {
        out.push_str(
            "**No route was read from this project.** A new app made from it would answer \
             \"not found\" to every web request.\n\n",
        );
    }
    if m.unread_routes() > 0 {
        let _ = writeln!(
            out,
            "**Routes that could not be read in full: {}.** Their path shows `{{?}}` below.\n",
            m.unread_routes()
        );
    }
    let declared = graph
        .nodes
        .iter()
        .filter(|n| n.facts.contains_key("declaration"))
        .count();
    let apart = match declared {
        0 => String::new(),
        1 => " (1 of them a declaration without a body)".into(),
        n => format!(" ({n} of them declarations without a body)"),
    };
    let _ = writeln!(
        out,
        "Read from the source files only. Nothing was built or run, and no model was asked. \
         Setting values are not read into this report.\n\n## Size\n\n\
         - Source files: {}\n- Types: {}\n- Functions: {}{apart}\n- Modules: {}\n- Routes: {}\n\
         - Tables and collections: {}",
        m.files,
        m.types,
        m.functions(),
        m.boxes.len(),
        m.routes.len(),
        m.tables.len()
    );

    let tables = |at: &[usize]| list(at.iter().map(|&t| m.tables[t].name.as_str()));
    let routes = m
        .routes
        .iter()
        .map(|r| {
            let guards: Vec<String> = r
                .guards
                .iter()
                .map(|(name, known)| {
                    let note = if *known {
                        ""
                    } else {
                        " (what it checks is not known)"
                    };
                    format!("{}{note}", code(name))
                })
                .collect();
            vec![
                code(&r.method),
                code(&r.path),
                list(r.handlers.iter().map(|&f| m.fns[f].name.as_str())),
                tables(&r.reads),
                tables(&r.writes),
                match (guards.is_empty(), r.not_known.is_empty()) {
                    (true, true) => "none seen".into(),
                    (true, false) => format!("not known ({})", code(&r.not_known)),
                    (false, true) => guards.join(", "),
                    (false, false) => {
                        let why = code(&r.not_known);
                        format!("{}; also not known ({why})", guards.join(", "))
                    }
                },
            ]
        })
        .collect();
    section(
        &mut out,
        "Routes",
        &[
            "Method",
            "Path",
            "Handler",
            "Reads",
            "Writes",
            "Checks before it",
        ],
        routes,
        "No route was found.",
    );
    let prefixes: BTreeSet<&str> = m
        .routes
        .iter()
        .filter_map(|r| r.prefix.as_deref())
        .collect();
    for prefix in prefixes {
        let _ = writeln!(
            out,
            "\nThe paths may miss a part at the start: {}.",
            code(prefix)
        );
    }
    if !m.routes.is_empty() {
        let _ = writeln!(
            out,
            "\n\"Checks before it\" is what the reading saw. It is not a security check. A step \
             that runs before every route, such as middleware, is not counted as a check on \
             one: the route is said as not known."
        );
    }

    let stores = m
        .tables
        .iter()
        .map(|t| vec![code(&t.name), code(&t.store), code(&t.family)])
        .collect();
    section(
        &mut out,
        "Data stores",
        &["Table or collection", "Engine", "Kind"],
        stores,
        "No data store was found.",
    );
    let hosts: Vec<Vec<String>> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::OutboundHost)
        .map(|n| vec![code(&n.name)])
        .collect();
    section(
        &mut out,
        "Outside services",
        &["Host"],
        hosts,
        "None listed. This reading does not yet follow calls to outside services, so check the \
         packages and setting keys below.",
    );
    let services = m
        .services
        .iter()
        .map(|s| {
            vec![
                code(&s.name),
                list(s.implemented_by.iter().map(String::as_str)),
                code(&s.lifetime),
            ]
        })
        .collect();
    section(
        &mut out,
        "Services inside the project",
        &["Service", "Done by", "Lifetime"],
        services,
        "None found.",
    );
    let packages = m
        .packages
        .iter()
        .map(|(name, version)| vec![code(name), code(version)])
        .collect();
    section(
        &mut out,
        "Packages",
        &["Package", "Version"],
        packages,
        "No package was found.",
    );
    let _ = writeln!(
        out,
        "\n## Setting keys\n\nNames only: {}",
        list(m.settings.iter().map(String::as_str))
    );

    let _ = writeln!(out, "\n## Risks\n");
    let none = |r: &&Route| r.guards.is_empty() && r.not_known.is_empty();
    let open = m.routes.iter().filter(none).count();
    // No check that is read, and something that was not.
    let untold = |r: &&Route| !none(r) && r.guards.iter().all(|(_, known)| !known);
    let untold = m.routes.iter().filter(untold).count();
    let cycles = graph.conversion_order().iter().filter(|g| g.cycle).count();
    let partly = m.routes.iter().filter(|r| r.unknowns > 0).count();
    let no_handler = m.routes.iter().filter(|r| r.handlers.is_empty()).count();
    let _ = writeln!(
        out,
        "- Routes with no check seen before them: {open}\n\
         - Routes where it is not known whether anything is checked: {untold}\n\
         - Routes whose path through the code has an unresolved link: {partly}\n\
         - Routes with no known handler: {no_handler}\n\
         - Groups of functions that call each other: {cycles}\n\
         - Things that could not be read or resolved: {}\n\
         - Files left out on purpose: {}",
        m.unread.len(),
        m.left_out.len()
    );
    let unread = m
        .unread
        .iter()
        .map(|u| vec![code(&u.what), code(&u.place), code(&u.why)])
        .collect();
    section(
        &mut out,
        "Could not be read",
        &["What", "Where", "Why"],
        unread,
        "Nothing.",
    );
    let left_out = m
        .left_out
        .iter()
        .map(|l| vec![code(&l.what), code(&l.why)])
        .collect();
    section(
        &mut out,
        "Left out on purpose",
        &["File", "Why"],
        left_out,
        "Nothing.",
    );
    out
}

#[cfg(test)]
mod tests;
