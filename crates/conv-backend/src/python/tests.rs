use std::collections::BTreeSet;
use std::path::PathBuf;

use conv_core::graph::{Certainty, EdgeKind, Graph, NodeKind};
use conv_core::model::{Project, SourceFile};
use conv_core::scan::scan;

use super::{Framework, analyze, detect};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn shapes() -> Graph {
    let project = scan(&fixtures().join("python/shapes")).unwrap();
    analyze(&project).value
}

fn memory(files: &[(&str, &str)]) -> Project {
    Project {
        root: PathBuf::from("/memory"),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    }
}

/// `METHOD PATH -> handler` of every route.
fn routes(graph: &Graph) -> BTreeSet<String> {
    graph
        .nodes
        .iter()
        .filter_map(|n| n.route.as_ref().map(|r| (n, r)))
        .map(|(n, r)| {
            let handler = graph
                .edges
                .iter()
                .find(|e| e.from == n.id && e.kind == EdgeKind::Handles)
                .map_or("?", |e| e.to.trim_start_matches("f:"));
            format!("{} {} -> {handler}", r.method, r.path)
        })
        .collect()
}

fn link(graph: &Graph, from: &str, to: &str, kind: EdgeKind) -> Option<Certainty> {
    graph
        .edges
        .iter()
        .find(|e| e.from == from && e.to == to && e.kind == kind)
        .map(|e| e.certainty)
}

fn call(graph: &Graph, from: &str, to: &str) -> Option<Certainty> {
    link(
        graph,
        &format!("f:{from}"),
        &format!("f:{to}"),
        EdgeKind::Calls,
    )
}

fn unknowns(graph: &Graph) -> String {
    graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Unknown)
        .map(|n| format!("{}: {}\n", n.name, n.facts.get("reason").map_or("", |r| r)))
        .collect()
}

#[test]
fn every_planted_route_has_its_full_path_and_handler() {
    let found = routes(&shapes());
    let wanted = [
        "GET /health -> shop.main.health",
        "GET /api/items -> shop.api.items.list_items",
        "POST /api/items -> shop.api.items.add_item",
        "DELETE /api/items/{item_id} -> shop.api.items.remove_item",
        "GET /api/items/search -> shop.api.items.search",
        "POST /api/items/search -> shop.api.items.search",
        "GET /api/items{?} -> shop.api.items.extra",
        "GET /v1/orders/recent -> shop.api.orders.build_router.recent",
        "GET {?}/lost -> shop.api.orders.lost",
    ];
    let wanted: BTreeSet<String> = wanted.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(found, wanted);
}

#[test]
fn a_path_from_a_setting_is_marked_and_a_loop_of_routers_is_unknown() {
    let graph = shapes();
    let list = graph.node("route:GET /api/items").unwrap();
    assert!(list.facts.contains_key("prefix"), "{:?}", list.facts);
    let unknown = unknowns(&graph);
    assert!(unknown.contains("router chosen at run time"), "{unknown}");
    assert!(
        unknown.contains("shop/broken.py") || unknown.contains("syntax"),
        "{unknown}"
    );
}

#[test]
fn dependency_chains_reach_functions_classes_and_instances() {
    let g = shapes();
    let exact = Some(Certainty::Exact);
    // Annotated alias, a class with `Depends()`, app and router level.
    assert_eq!(
        call(&g, "shop.api.items.list_items", "shop.api.items.repo"),
        exact
    );
    assert_eq!(
        call(&g, "shop.api.items.list_items", "shop.deps.Paging.__init__"),
        exact
    );
    assert_eq!(
        call(&g, "shop.api.items.list_items", "shop.deps.require_key"),
        exact
    );
    assert_eq!(
        call(&g, "shop.api.items.list_items", "shop.deps.audit_request"),
        exact
    );
    assert_eq!(
        call(&g, "shop.main.health", "shop.deps.audit_request"),
        exact
    );
    // Sub-dependencies.
    assert_eq!(call(&g, "shop.api.items.repo", "shop.deps.get_db"), exact);
    assert_eq!(
        call(&g, "shop.deps.current_user", "shop.deps.get_db"),
        exact
    );
    // An instance with `__call__`, listed on the route.
    assert_eq!(
        call(
            &g,
            "shop.api.items.add_item",
            "shop.deps.RoleChecker.__call__"
        ),
        exact
    );
    assert_eq!(
        call(
            &g,
            "shop.deps.RoleChecker.__call__",
            "shop.deps.current_user"
        ),
        exact
    );
    assert_eq!(
        call(
            &g,
            "shop.api.orders.build_router.recent",
            "shop.deps.current_user"
        ),
        exact
    );
    // A factory that can return different things is not picked.
    assert_eq!(
        call(&g, "shop.api.items.search", "shop.deps.require_key"),
        exact
    );
    assert_eq!(
        call(&g, "shop.api.items.search", "shop.deps.pick_checker"),
        None
    );
    let search = g.node("route:GET /api/items/search").unwrap();
    let guards = &search.route.as_ref().unwrap().guards;
    assert!(guards.iter().any(|x| !x.known), "{guards:?}");
}

#[test]
fn calls_tables_and_queries_are_followed() {
    let g = shapes();
    assert!(call(&g, "shop.api.items.list_items", "shop.repo.ItemRepo.all").is_some());
    assert!(call(&g, "shop.api.items.list_items", "shop.deps.Paging.offset").is_some());
    assert!(call(&g, "shop.repo.ItemRepo.add", "shop.repo.ItemRepo.audit").is_some());
    assert!(
        call(
            &g,
            "shop.api.orders.build_router.recent",
            "shop.repo.ItemRepo.recent_orders"
        )
        .is_some()
    );
    assert!(call(&g, "shop.main.lifespan", "shop.main.warm_cache").is_some());
    assert!(call(&g, "shop.api.items.add_item", "shop.repo.send_receipt").is_some());
    let table = |f: &str, t: &str, kind| {
        link(
            &g,
            &format!("f:shop.repo.ItemRepo.{f}"),
            &format!("table:{t}"),
            kind,
        )
    };
    assert!(table("all", "items", EdgeKind::Reads).is_some());
    assert!(table("add", "items", EdgeKind::Writes).is_some());
    assert!(table("remove", "items", EdgeKind::Writes).is_some());
    assert!(table("remove", "items", EdgeKind::Reads).is_none());
    assert!(table("audit", "audit_log", EdgeKind::Writes).is_some());
    assert!(table("recent_orders", "orders", EdgeKind::Reads).is_some());
    // SQL built at run time is unknown, not guessed.
    assert!(table("search", "items", EdgeKind::Reads).is_none());
    assert!(
        unknowns(&g).contains("SQL built at run time"),
        "{}",
        unknowns(&g)
    );
}

#[test]
fn settings_packages_jobs_and_start_up_are_listed_without_values() {
    let g = shapes();
    let names = |kind| {
        g.nodes
            .iter()
            .filter(|n| n.kind == kind)
            .map(|n| n.name.clone())
            .collect::<BTreeSet<_>>()
    };
    let keys = names(NodeKind::ConfigKey);
    for key in [
        "SHOP_DATABASE_URL",
        "SHOP_API_PREFIX",
        "SHOP_API_KEY",
        "SHOP_REGION",
        "SHOP_MODE",
    ] {
        assert!(keys.contains(key), "{key} not in {keys:?}");
    }
    let packages = names(NodeKind::Package);
    for package in ["fastapi", "sqlalchemy", "pydantic-settings", "psycopg"] {
        assert!(packages.contains(package), "{package} not in {packages:?}");
    }
    let jobs = names(NodeKind::Job);
    for job in [
        "start-up: lifespan",
        "shutdown: close_all",
        "background task: send_receipt",
    ] {
        assert!(jobs.contains(job), "{job} not in {jobs:?}");
    }
    let providers = names(NodeKind::Provider);
    for provider in [
        "middleware: CORSMiddleware",
        "middleware: time_requests",
        "error handler: ValueError",
    ] {
        assert!(
            providers.contains(provider),
            "{provider} not in {providers:?}"
        );
    }
    let json = g.to_json().unwrap();
    assert!(!json.contains("planted-value-never-shown"));
    assert_eq!(json, shapes().to_json().unwrap());
    assert!(
        !g.nodes
            .iter()
            .any(|n| n.path.as_deref().is_some_and(|p| p.contains("tests/")))
    );
    assert_eq!(g.dropped, 0);
}

#[test]
fn the_framework_is_named() {
    let fastapi = memory(&[(
        "a/main.py",
        "from fastapi import FastAPI\napp = FastAPI()\n",
    )]);
    assert_eq!(detect::framework(&fastapi), Some(Framework::FastApi));
    let flask = memory(&[("app.py", "from flask import Flask\napp = Flask(__name__)\n")]);
    assert_eq!(detect::framework(&flask), Some(Framework::Flask));
    let django = memory(&[(
        "manage.py",
        "from django.core.management import execute_from_command_line\n",
    )]);
    assert_eq!(detect::framework(&django), Some(Framework::Django));
    // A comment or a library copy is not a project.
    let none = memory(&[
        ("tool.py", "# from fastapi import FastAPI\nprint(1)\n"),
        (
            ".venv/lib/site-packages/fastapi/x.py",
            "from fastapi import FastAPI\n",
        ),
    ]);
    assert_eq!(detect::framework(&none), None);
}

/// The hand labels against the graph: (wrong certain, expected, found).
fn measure(graph: &Graph, labels: &str) -> (Vec<String>, usize, Vec<String>) {
    let mut wanted = BTreeSet::new();
    for line in labels.lines().filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["table", ..] | [] => {}
            ["route", method, path, handler] => {
                wanted.insert(format!("handles route:{method} {path} f:{handler}"));
            }
            ["call", from, to @ ..] => {
                wanted.extend(to.iter().map(|t| format!("calls f:{from} f:{t}")));
            }
            [verb @ ("read" | "write"), from, to @ ..] => {
                wanted.extend(to.iter().map(|t| format!("{verb}s f:{from} table:{t}")));
            }
            other => panic!("bad label {other:?}"),
        }
    }
    let mut wrong = Vec::new();
    let mut found = BTreeSet::new();
    for edge in &graph.edges {
        let verb = match edge.kind {
            EdgeKind::Handles => "handles",
            EdgeKind::Calls => "calls",
            EdgeKind::Reads => "reads",
            EdgeKind::Writes => "writes",
            _ => continue,
        };
        if edge.certainty == Certainty::Unknown {
            continue;
        }
        let said = format!("{verb} {} {}", edge.from, edge.to);
        if wanted.contains(&said) {
            found.insert(said);
        } else if edge.certainty == Certainty::Exact {
            wrong.push(said);
        } else {
            wrong.push(format!("(inferred) {said}"));
        }
    }
    let missed = wanted.difference(&found).cloned().collect();
    (wrong, wanted.len(), missed)
}

#[test]
fn the_hand_labelled_sample() {
    let sample = fixtures().join("cache/fastapi-realworld-example-app");
    if !sample.is_dir() {
        eprintln!("not run: {} is not there", sample.display());
        return;
    }
    let graph = analyze(&scan(&sample).unwrap()).value;
    let (wrong, wanted, missed) = measure(&graph, include_str!("expected_realworld.txt"));
    let found = wanted - missed.len();
    eprintln!(
        "labelled links {wanted}, found {found}, missed {missed:#?}, not labelled {wrong:#?}"
    );
    let certain: Vec<&String> = wrong
        .iter()
        .filter(|w| !w.starts_with("(inferred)"))
        .collect();
    assert!(certain.is_empty(), "wrong certain links: {certain:#?}");
    assert!(found * 10 >= wanted * 9, "found {found} of {wanted}");
    assert_eq!(routes(&graph).len(), 19);
}

#[test]
fn loading_the_queries_is_no_query() {
    let project = memory(&[
        (
            "db.py",
            "import aiosql\nqueries = aiosql.from_path(\"sql\", \"asyncpg\")\n\n\
             def all_tags(c):\n    return queries.get_tags(c)\n",
        ),
        ("sql/tags.sql", "-- name: get-tags\nSELECT tag FROM tags;\n"),
    ]);
    let graph = analyze(&project).value;
    assert_eq!(unknowns(&graph), "");
    let read = link(&graph, "f:db.all_tags", "table:tags", EdgeKind::Reads);
    assert!(read.is_some());
}
