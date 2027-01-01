//! The project graph (PLAN-V2 section 4), shared by every source language.
//! A reader fills a [`Builder`]; the result is sorted, so the same input gives
//! the same bytes. Names come from untrusted source: they are cleaned and cut.
//! They are not escaped for HTML; a viewer must do that.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Number of the `graph.json` layout.
pub const SCHEMA: u32 = 1;
/// Longest id, name or other text of the graph, in characters.
pub const MAX_TEXT: usize = 400;
/// Nodes and edges above these are dropped and counted.
pub const MAX_NODES: usize = 200_000;
pub const MAX_EDGES: usize = 600_000;

/// Readers ignore a kind they do not know: it reads as `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Project,
    Module,
    File,
    Type,
    Function,
    Route,
    HttpCall,
    /// A service or a dependency function.
    Provider,
    Implementation,
    Entity,
    Table,
    QuerySite,
    Transaction,
    Package,
    ConfigKey,
    Job,
    OutboundHost,
    Unknown,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Contains,
    Imports,
    Calls,
    Handles,
    CallsRoute,
    InjectedInto,
    ImplementedBy,
    MapsTo,
    Reads,
    Writes,
    Uses,
    #[serde(other)]
    Other,
}

/// Who says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Parsed,
    /// A rule by convention.
    Inferred,
    /// Seen while running.
    Observed,
    Ai,
    #[serde(other)]
    Other,
}

/// How an edge is known. Ordered: the surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    Exact,
    Inferred,
    /// Not resolved; the edge points at what was written.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeSource {
    Declared,
    Framework,
    Database,
    Observed,
    Guessed,
    #[serde(other)]
    Unknown,
}

/// A type is optional everywhere and says where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeRef {
    pub name: String,
    pub source: TypeSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guard {
    pub name: String,
    /// False if what it checks is not known.
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub framework: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub guards: Vec<Guard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub name: String,
    pub language: String,
    /// Namespace, module or folder.
    pub container: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    /// Small facts: `statements`, `lifetime`, `version`, `reason`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
}

impl Node {
    pub fn new(
        id: impl Into<String>,
        kind: NodeKind,
        name: impl Into<String>,
        language: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            name: name.into(),
            language: language.into(),
            container: String::new(),
            origin: Origin::Parsed,
            path: None,
            line: None,
            type_ref: None,
            route: None,
            facts: BTreeMap::new(),
        }
    }

    pub fn at(mut self, path: &str, line: u32) -> Self {
        self.path = Some(path.to_owned());
        self.line = Some(line);
        self
    }

    pub fn inside(mut self, container: impl Into<String>) -> Self {
        self.container = container.into();
        self
    }

    pub fn fact(mut self, key: &str, value: impl Into<String>) -> Self {
        self.facts.insert(key.to_owned(), value.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
    pub certainty: Certainty,
    pub origin: Origin,
    /// Why it is inferred or unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graph {
    pub schema: u32,
    /// Sorted by id.
    pub nodes: Vec<Node>,
    /// Sorted by from, to and kind; one edge for each of these.
    pub edges: Vec<Edge>,
    /// Nodes and edges left out because of the size limits.
    #[serde(default)]
    pub dropped: usize,
}

/// Functions that call each other; a group of one is a function alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub members: Vec<String>,
    /// The members call each other (or the one calls itself).
    pub cycle: bool,
}

/// One route, what handles it, and what that reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteTrace {
    /// Node id of the route.
    pub route: String,
    /// The functions bound to the route; empty if none is known.
    pub handlers: Vec<String>,
    /// Functions reached from them by calls that are not unknown.
    pub reaches: Vec<String>,
    pub reads: BTreeSet<String>,
    pub writes: BTreeSet<String>,
    /// Unknown edges leaving a handler or a reached function.
    pub unknowns: usize,
}

/// Without control and direction characters, and not longer than [`MAX_TEXT`].
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' => ' ',
            '\u{2066}'..='\u{2069}' | '\u{feff}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(MAX_TEXT)
        .collect()
}

/// Collects nodes and edges in any order.
#[derive(Debug, Default)]
pub struct Builder {
    nodes: BTreeMap<String, Node>,
    edges: BTreeMap<(String, String, EdgeKind), Edge>,
    dropped: usize,
}

impl Builder {
    /// Adds a node; the first one of an id stays. Returns the id as stored.
    pub fn node(&mut self, mut node: Node) -> String {
        node.id = clean(&node.id);
        let id = node.id.clone();
        if !self.nodes.contains_key(&id) {
            if self.nodes.len() >= MAX_NODES {
                self.dropped += 1;
                return id;
            }
            node.name = clean(&node.name);
            node.container = clean(&node.container);
            node.path = node.path.map(|p| clean(&p));
            node.facts.values_mut().for_each(|v| *v = clean(v));
            if let Some(t) = &mut node.type_ref {
                t.name = clean(&t.name);
            }
            if let Some(route) = &mut node.route {
                route.path = clean(&route.path);
                route.method = clean(&route.method);
                route
                    .guards
                    .iter_mut()
                    .for_each(|g| g.name = clean(&g.name));
            }
            self.nodes.insert(id.clone(), node);
        }
        id
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.get_mut(id)
    }

    pub fn has(&self, id: &str) -> bool {
        self.nodes.contains_key(id)
    }

    /// Adds an edge. Of two with the same ends and kind the surer one stays.
    pub fn edge(
        &mut self,
        from: &str,
        to: &str,
        kind: EdgeKind,
        certainty: Certainty,
        reason: Option<&str>,
    ) {
        let (from, to) = (clean(from), clean(to));
        let origin = match certainty {
            Certainty::Exact => Origin::Parsed,
            _ => Origin::Inferred,
        };
        let edge = Edge {
            from: from.clone(),
            to: to.clone(),
            kind,
            certainty,
            origin,
            reason: reason.map(clean),
        };
        let key = (from, to, kind);
        match self.edges.get(&key) {
            Some(old) if old.certainty <= certainty => {}
            None if self.edges.len() >= MAX_EDGES => self.dropped += 1,
            _ => {
                self.edges.insert(key, edge);
            }
        }
    }

    /// Edges to a node that does not exist are dropped and counted.
    pub fn finish(self) -> Graph {
        let mut dropped = self.dropped;
        let nodes = self.nodes;
        let edges = self
            .edges
            .into_values()
            .filter(|e| {
                let whole = nodes.contains_key(&e.from) && nodes.contains_key(&e.to);
                dropped += usize::from(!whole);
                whole
            })
            .collect();
        Graph {
            schema: SCHEMA,
            nodes: nodes.into_values().collect(),
            edges,
            dropped,
        }
    }
}

impl Graph {
    /// The text of `graph.json`.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self).map(|mut text| {
            text.push('\n');
            text
        })
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        let at = self.nodes.binary_search_by(|n| n.id.as_str().cmp(id));
        at.ok().and_then(|at| self.nodes.get(at))
    }

    /// Targets of the known edges of one kind, by source.
    fn known(&self, kind: EdgeKind) -> BTreeMap<&str, Vec<&str>> {
        let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for e in &self.edges {
            if e.kind == kind && e.certainty != Certainty::Unknown {
                out.entry(&e.from).or_default().push(&e.to);
            }
        }
        out
    }

    /// Every function, callees before callers: the strongly connected groups
    /// of the known calls (Tarjan, with a stack of its own).
    pub fn conversion_order(&self) -> Vec<Group> {
        let ids: Vec<&str> = self
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Function)
            .map(|n| n.id.as_str())
            .collect();
        let at: BTreeMap<&str, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let calls = self.known(EdgeKind::Calls);
        let next: Vec<Vec<usize>> = ids
            .iter()
            .map(|id| {
                let to = calls.get(id).map_or(&[][..], Vec::as_slice);
                to.iter().filter_map(|t| at.get(t).copied()).collect()
            })
            .collect();

        const NEW: usize = usize::MAX;
        let mut index = vec![NEW; ids.len()];
        let mut low = vec![0; ids.len()];
        let mut open = vec![false; ids.len()];
        let mut stack = Vec::new();
        let mut order = Vec::new();
        let mut seen = 0;
        for root in 0..ids.len() {
            if index[root] != NEW {
                continue;
            }
            // (function, how many of its callees are done)
            let mut work = vec![(root, 0)];
            while let Some((v, done)) = work.pop() {
                if done == 0 && index[v] == NEW {
                    index[v] = seen;
                    low[v] = seen;
                    seen += 1;
                    open[v] = true;
                    stack.push(v);
                }
                if let Some(&w) = next[v].get(done) {
                    work.push((v, done + 1));
                    if index[w] == NEW {
                        work.push((w, 0));
                    } else if open[w] {
                        low[v] = low[v].min(index[w]);
                    }
                    continue;
                }
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut members = Vec::new();
                    while let Some(w) = stack.pop() {
                        open[w] = false;
                        members.push(ids[w].to_owned());
                        if w == v {
                            break;
                        }
                    }
                    members.sort();
                    let cycle = members.len() > 1 || next[v].contains(&v);
                    order.push(Group { members, cycle });
                }
            }
        }
        order
    }

    /// Every route with its handlers and the tables reached from them.
    pub fn route_traces(&self) -> Vec<RouteTrace> {
        let handles = self.known(EdgeKind::Handles);
        let calls = self.known(EdgeKind::Calls);
        let reads = self.known(EdgeKind::Reads);
        let writes = self.known(EdgeKind::Writes);
        let mut unknown: BTreeMap<&str, usize> = BTreeMap::new();
        for e in &self.edges {
            if e.certainty == Certainty::Unknown {
                *unknown.entry(&e.from).or_default() += 1;
            }
        }
        self.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Route)
            .map(|route| {
                let handlers = handles.get(route.id.as_str()).cloned().unwrap_or_default();
                let mut all: BTreeSet<&str> = handlers.iter().copied().collect();
                let mut work = handlers.clone();
                while let Some(at) = work.pop() {
                    for &to in calls.get(at).into_iter().flatten() {
                        if all.insert(to) {
                            work.push(to);
                        }
                    }
                }
                let tables = |from: &BTreeMap<&str, Vec<&str>>| {
                    all.iter()
                        .flat_map(|f| from.get(f).into_iter().flatten())
                        .map(|t| (*t).to_owned())
                        .collect()
                };
                RouteTrace {
                    route: route.id.clone(),
                    reads: tables(&reads),
                    writes: tables(&writes),
                    unknowns: all.iter().filter_map(|f| unknown.get(f)).sum(),
                    reaches: all
                        .iter()
                        .filter(|f| !handlers.contains(f))
                        .map(|f| (*f).to_owned())
                        .collect(),
                    handlers: handlers.iter().map(|h| (*h).to_owned()).collect(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(b: &mut Builder, id: &str) -> String {
        b.node(Node::new(id, NodeKind::Function, id, "python"))
    }

    /// A shape no C# reader makes: a dependency function, a guessed type, a
    /// route whose guard is not known, a fact seen while running.
    fn python_shaped() -> Graph {
        let mut b = Builder::default();
        let db = b.node(
            Node::new("app.deps.get_db", NodeKind::Provider, "get_db", "python").inside("app.deps"),
        );
        let mut handler = Node::new("app.api.read", NodeKind::Function, "read", "python")
            .inside("app.api")
            .at("app/api.py", 3);
        handler.type_ref = Some(TypeRef {
            name: "dict".into(),
            source: TypeSource::Guessed,
        });
        let handler = b.node(handler);
        let mut route = Node::new("route:GET /items", NodeKind::Route, "GET /items", "python");
        route.route = Some(Route {
            framework: "fastapi".into(),
            method: "GET".into(),
            path: "/items".into(),
            guards: vec![Guard {
                name: "Depends(current_user)".into(),
                known: false,
            }],
        });
        let route = b.node(route);
        let mut seen = Node::new("host:example.test", NodeKind::OutboundHost, "h", "python");
        seen.origin = Origin::Observed;
        b.node(seen);
        b.edge(
            &db,
            &handler,
            EdgeKind::InjectedInto,
            Certainty::Exact,
            None,
        );
        b.edge(&route, &handler, EdgeKind::Handles, Certainty::Exact, None);
        b.finish()
    }

    #[test]
    fn a_python_shaped_graph_round_trips() {
        let graph = python_shaped();
        let text = graph.to_json().unwrap();
        let back = Graph::from_json(&text).unwrap();
        assert_eq!(back, graph);
        assert_eq!(back.to_json().unwrap(), text);
        assert_eq!(back.schema, SCHEMA);
        assert!(text.contains("\"source\": \"guessed\""));
        assert!(text.contains("\"origin\": \"observed\""));
        assert!(text.contains("\"language\": \"python\""));
        let traces = back.route_traces();
        assert_eq!(traces[0].handlers, ["app.api.read"]);
    }

    #[test]
    fn a_reader_takes_kinds_and_fields_it_does_not_know() {
        let text = r#"{"schema":9,"new":1,"nodes":[{"id":"a","kind":"actor","name":"a",
            "language":"go","container":"","origin":"dreamt","extra":[1]}],
            "edges":[{"from":"a","to":"a","kind":"sends","certainty":"maybe","origin":"ai"}]}"#;
        let graph = Graph::from_json(text).unwrap();
        assert_eq!(graph.nodes[0].kind, NodeKind::Other);
        assert_eq!(graph.nodes[0].origin, Origin::Other);
        assert_eq!(graph.edges[0].kind, EdgeKind::Other);
        assert_eq!(graph.edges[0].certainty, Certainty::Unknown);
    }

    #[test]
    fn the_order_is_callees_first_and_names_the_cycles() {
        let mut b = Builder::default();
        for id in ["a", "b", "c", "d", "e"] {
            function(&mut b, id);
        }
        for (from, to) in [("a", "b"), ("b", "c"), ("c", "b"), ("c", "d"), ("e", "e")] {
            b.edge(from, to, EdgeKind::Calls, Certainty::Exact, None);
        }
        // An unknown call orders nothing.
        b.edge("d", "a", EdgeKind::Calls, Certainty::Unknown, None);
        let order = b.finish().conversion_order();
        let shown: Vec<(Vec<String>, bool)> =
            order.into_iter().map(|g| (g.members, g.cycle)).collect();
        let group = |m: &[&str], c| (m.iter().map(|s| (*s).to_owned()).collect(), c);
        assert_eq!(
            shown,
            [
                group(&["d"], false),
                group(&["b", "c"], true),
                group(&["a"], false),
                group(&["e"], true),
            ]
        );
    }

    #[test]
    fn a_long_chain_does_not_overflow_the_stack() {
        let mut b = Builder::default();
        for i in 0..100_000 {
            function(&mut b, &format!("f{i:06}"));
        }
        for i in 1..100_000 {
            let (from, to) = (format!("f{:06}", i - 1), format!("f{i:06}"));
            b.edge(&from, &to, EdgeKind::Calls, Certainty::Exact, None);
        }
        let order = b.finish().conversion_order();
        assert_eq!(order.len(), 100_000);
        assert_eq!(order[0].members, ["f099999"]);
    }

    #[test]
    fn hostile_names_are_cleaned_and_the_surer_edge_stays() {
        let mut b = Builder::default();
        let long = "x\u{202e}\n\0".repeat(1000);
        let id = function(&mut b, &long);
        assert_eq!(id.chars().count(), MAX_TEXT);
        assert!(!id.contains(|c: char| c.is_control() || c == '\u{202e}'));
        b.edge(&long, &long, EdgeKind::Calls, Certainty::Exact, None);
        b.edge(
            &long,
            &long,
            EdgeKind::Calls,
            Certainty::Unknown,
            Some("no"),
        );
        b.edge(&long, "missing", EdgeKind::Calls, Certainty::Exact, None);
        let graph = b.finish();
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].certainty, Certainty::Exact);
        assert_eq!(graph.dropped, 1);
        assert!(Graph::from_json(&graph.to_json().unwrap()).is_ok());
    }
}
