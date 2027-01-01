//! The sample against hand labels, and the planted project of hard shapes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use conv_core::graph::{Certainty, EdgeKind, Graph, Node, NodeKind};
use conv_core::scan::scan;

use crate::{Analysis, analyze, detect};

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn read(path: &str, node: &str) -> Analysis {
    analyze(&scan(&repo(path)).unwrap(), Path::new(node)).unwrap()
}

fn fact<'a>(n: &'a Node, key: &str) -> &'a str {
    n.facts.get(key).map_or("", String::as_str)
}

fn name<'a>(g: &'a Graph, id: &str) -> &'a str {
    g.node(id).map_or("?", |n| n.name.as_str())
}

/// The class of a method node `Class.method`, else the name.
fn owner<'a>(g: &'a Graph, id: &str) -> &'a str {
    name(g, id).split('.').next().unwrap_or_default()
}

/// The graph as lines of the label file; only links that are not unknown.
fn links(g: &Graph) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in &g.nodes {
        match n.kind {
            NodeKind::Route => {
                for guard in &n.route.as_ref().unwrap().guards {
                    out.insert(format!("guard {} {}", n.name, guard.name));
                }
            }
            NodeKind::HttpCall => {
                if let Some(base) = fact(n, "url").strip_suffix(fact(n, "path")) {
                    out.insert(format!("base {base}"));
                }
            }
            _ => {}
        }
        if fact(n, "angular") == "component" {
            out.insert(format!("component {} {}", n.name, fact(n, "selector")));
        }
        if !fact(n, "interceptor").is_empty() {
            out.insert(format!("interceptor {}", n.name));
        }
    }
    for e in g.edges.iter().filter(|e| e.certainty != Certainty::Unknown) {
        let line = match e.kind {
            EdgeKind::Handles => format!("route {} {}", name(g, &e.from), name(g, &e.to)),
            EdgeKind::InjectedInto => format!("inject {} {}", name(g, &e.to), name(g, &e.from)),
            // Uses of a route are its guards and resolvers, told above.
            EdgeKind::Uses if !e.from.starts_with("route:") => {
                format!("uses {} {}", name(g, &e.from), name(g, &e.to))
            }
            EdgeKind::CallsRoute => {
                let call = g.node(&e.to).unwrap();
                format!("http {} {}", owner(g, &e.from), call.name)
            }
            _ => continue,
        };
        out.insert(line);
    }
    out
}

#[test]
fn the_sample_matches_the_hand_labels() {
    let folder = "fixtures/cache/angular-realworld-example-app";
    if !repo(folder).is_dir() {
        eprintln!("SKIPPED: {folder} is not there");
        return;
    }
    let a = read(folder, "node");
    assert_eq!(a.no_templates, None);
    assert_eq!(a.app.version, "21.2.12");
    let labels: BTreeSet<String> = include_str!("../tests/expected_realworld.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let found = links(&a.graph);
    let wrong: Vec<_> = found.difference(&labels).collect();
    let missed: Vec<_> = labels.difference(&found).collect();
    let nodes: usize = a.templates.iter().map(|t| t.total).sum();
    let listed: usize = a.templates.iter().map(|t| t.listed.len()).sum();
    let errors: usize = a.templates.iter().map(|t| t.errors.len()).sum();
    println!(
        "labels {}, found {}, missed {missed:#?}, not labelled {wrong:#?}",
        labels.len(),
        found.intersection(&labels).count()
    );
    println!(
        "templates {}, nodes {nodes}, listed {listed}, errors {errors}",
        a.templates.len()
    );
    assert!(wrong.is_empty());
    assert!(found.intersection(&labels).count() * 10 >= labels.len() * 9);
    assert_eq!(a.templates.len(), 18);
    assert_eq!(errors, 0);
}

fn planted() -> Analysis {
    read("fixtures/angular/shapes", "node")
}

#[test]
fn the_planted_app_is_detected_next_to_its_backend() {
    let project = scan(&repo("fixtures/angular/shapes")).unwrap();
    let app = detect(&project).unwrap();
    assert_eq!((app.folder.as_str(), app.major()), ("web/", 22));
    assert!(app.locked);
}

#[test]
fn planted_shapes_are_read() {
    let a = planted();
    assert_eq!(a.no_templates, None);
    let found = links(&a.graph);
    let expected: BTreeSet<String> = include_str!("../tests/expected_shapes.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let wrong: Vec<_> = found.difference(&expected).collect();
    let missed: Vec<_> = expected.difference(&found).collect();
    assert!(
        wrong.is_empty() && missed.is_empty(),
        "extra {wrong:#?} missed {missed:#?}"
    );

    // What cannot be known is told with a reason, never guessed.
    let g = &a.graph;
    let reasons: Vec<&str> = g
        .edges
        .iter()
        .filter(|e| e.certainty == Certainty::Unknown)
        .filter_map(|e| e.reason.as_deref())
        .collect();
    assert!(
        reasons.iter().any(|r| r.starts_with("template error")),
        "{reasons:?}"
    );
    assert!(reasons.contains(&"the start of the address is made at run time"));

    let kinds: BTreeSet<String> = a
        .templates
        .iter()
        .flat_map(|t| &t.tree)
        .flat_map(kinds_of)
        .collect();
    for kind in [
        "IfBlock",
        "ForLoopBlock",
        "SwitchBlock",
        "DeferredBlock",
        "Content",
        "Template",
    ] {
        assert!(kinds.contains(kind), "{kind} not in {kinds:?}");
    }
}

fn kinds_of(node: &serde_json::Value) -> Vec<String> {
    let mut out = vec![node["kind"].as_str().unwrap_or_default().to_owned()];
    for child in node["children"].as_array().into_iter().flatten() {
        assert!(child["line"].as_u64() > Some(0), "{child}");
        out.extend(kinds_of(child));
    }
    out
}

#[test]
fn without_node_the_graph_is_reduced_and_says_so() {
    let a = read("fixtures/angular/shapes", "/nonexistent/node");
    let why = a.no_templates.unwrap();
    assert!(why.contains("Node.js was not found"), "{why}");
    assert!(a.templates.is_empty());
    let found = links(&a.graph);
    assert!(found.iter().any(|l| l.starts_with("route ")));
    assert!(found.iter().any(|l| l.starts_with("http ")));
    assert!(!found.iter().any(|l| l.starts_with("uses ")));
    assert!(a.graph.node("u:templates").is_some());
}
