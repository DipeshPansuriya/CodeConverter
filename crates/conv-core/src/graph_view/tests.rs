use serde_json::Value;

use super::*;
use crate::graph::{Builder, Certainty, EdgeKind, Guard, Node, NodeKind, Route};

/// A page and a report of a drawing where nothing was left out on purpose.
fn drawn(graph: &Graph) -> Drawing {
    Drawing {
        graph: graph.clone(),
        on_purpose: Vec::new(),
    }
}

fn html(graph: &Graph, skipped: &[Skipped], status: &BTreeMap<String, String>) -> String {
    super::html(&drawn(graph), skipped, status)
}

fn markdown(graph: &Graph, skipped: &[Skipped]) -> String {
    super::markdown(&drawn(graph), skipped)
}

/// The data block `id` of a page, as a reader of the script would see it.
fn block(html: &str, id: &str) -> Value {
    let start = format!("<script type=\"application/json\" id=\"{id}\">");
    let (_, rest) = html.split_once(&start).unwrap();
    let (json, _) = rest.split_once("</script>").unwrap();
    serde_json::from_str(json).unwrap()
}

fn function(b: &mut Builder, path: &str, name: &str) -> String {
    let id = b.node(
        Node::new(
            format!("f:{path}#T.{name}~1"),
            NodeKind::Function,
            name,
            "x",
        )
        .inside("T")
        .at(path, 1),
    );
    let file = b.node(Node::new(format!("file:{path}"), NodeKind::File, path, "x").at(path, 1));
    b.edge(&file, &id, EdgeKind::Contains, Certainty::Exact, None);
    id
}

fn many(paths: impl Iterator<Item = String>) -> Graph {
    let mut b = Builder::default();
    let mut before: Option<String> = None;
    for path in paths {
        let id = function(&mut b, &path, "Run");
        if let Some(before) = &before {
            b.edge(&id, before, EdgeKind::Calls, Certainty::Exact, None);
        }
        before = Some(id);
    }
    b.finish()
}

fn shown(graph: &Graph) -> (usize, u64) {
    let data = block(&html(graph, &[], &BTreeMap::new()), "data");
    let boxes = data["boxes"].as_array().unwrap();
    let functions = boxes.iter().map(|b| b["functions"].as_u64().unwrap()).sum();
    (boxes.len(), functions)
}

#[test]
fn five_hundred_files_are_thirty_boxes_or_fewer_in_any_layout() {
    let deep = many((0..500).map(|i| format!("src/App/F{}/S{}/A{i}.x", i % 12, i % 7)));
    let flat = many((0..500).map(|i| format!("m{i}/A.x")));
    let one = many((0..500).map(|i| format!("A{i}.x")));
    let under_one = many((0..500).map(|i| format!("src/Features/F{i}/A.x")));
    for graph in [deep, flat, one, under_one] {
        let (boxes, functions) = shown(&graph);
        assert!(boxes <= MAX_BOXES, "{boxes}");
        assert_eq!(functions, 500);
    }
    let (boxes, _) = shown(&many((0..500).map(|i| format!("m{i}/A.x"))));
    assert!(boxes > 20, "many folders are not one box: {boxes}");
}

#[test]
fn folders_are_opened_until_the_boxes_are_the_modules() {
    let graph = many(
        ["Domain/A", "Features/Users/B", "Features/Tags/C", "Program"]
            .iter()
            .map(|p| format!("src/App/{p}.x")),
    );
    let data = block(&html(&graph, &[], &BTreeMap::new()), "data");
    let names: Vec<&str> = data["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["(top folder)", "Domain", "Features/Tags", "Features/Users"]
    );
    assert!(!data["deps"].as_array().unwrap().is_empty());
}

#[test]
fn a_long_chain_of_modules_stays_on_one_screen() {
    let graph = many((0..30).map(|i| format!("m{i:02}/A.x")));
    let data = block(&html(&graph, &[], &BTreeMap::new()), "data");
    let boxes = data["boxes"].as_array().unwrap();
    let right = boxes.iter().map(|b| b["column"].as_u64().unwrap()).max();
    assert!(right < Some(4), "{right:?}");
    let places: BTreeSet<(u64, u64)> = boxes
        .iter()
        .map(|b| (b["column"].as_u64().unwrap(), b["row"].as_u64().unwrap()))
        .collect();
    assert_eq!(places.len(), boxes.len(), "no two boxes in one place");
}

const HOSTILE: &str = "</script><script>alert(1)</script><!-- \"' onload=x `|` [a](http://evil.test) <img src=x>\u{2028}\u{2029}&";

fn hostile() -> Graph {
    let mut b = Builder::default();
    let path = format!("{HOSTILE}/{HOSTILE}.x");
    let f = function(&mut b, &path, HOSTILE);
    let mut route = Node::new(
        format!("route:GET /{HOSTILE}"),
        NodeKind::Route,
        HOSTILE,
        "x",
    );
    route.route = Some(Route {
        framework: HOSTILE.into(),
        method: "GET".into(),
        path: format!("/{HOSTILE}"),
        guards: vec![Guard {
            name: HOSTILE.into(),
            known: false,
        }],
    });
    let route = b.node(route.fact("prefix", HOSTILE));
    b.edge(&route, &f, EdgeKind::Handles, Certainty::Exact, None);
    for (id, kind) in [
        ("table:t", NodeKind::Table),
        ("pkg:p", NodeKind::Package),
        ("p:s", NodeKind::Provider),
        ("cfg:k", NodeKind::ConfigKey),
        ("u:u", NodeKind::Unknown),
    ] {
        let id = b.node(
            Node::new(id, kind, HOSTILE, "x")
                .fact("store", HOSTILE)
                .fact("version", HOSTILE)
                .fact("reason", HOSTILE),
        );
        b.edge(&f, &id, EdgeKind::Uses, Certainty::Unknown, Some(HOSTILE));
        b.edge(&f, &id, EdgeKind::Reads, Certainty::Inferred, Some(HOSTILE));
    }
    b.finish()
}

#[test]
fn hostile_names_leave_no_markup_in_the_page_or_the_report() {
    let skipped = [Skipped {
        path: HOSTILE.into(),
        reason: HOSTILE.into(),
    }];
    let status = BTreeMap::from([(
        format!("{HOSTILE}/{HOSTILE}.x#T.{HOSTILE}~1"),
        HOSTILE.into(),
    )]);
    let page = html(&hostile(), &skipped, &status);
    // Only the tool's own three scripts: two data blocks and the program.
    assert_eq!(page.matches("</script").count(), 3);
    assert_eq!(page.matches("<script").count(), 3);
    for text in ["<!--", "<img", "\u{2028}", "\u{2029}", "alert(1)<"] {
        assert!(!page.contains(text), "{text:?}");
    }
    let data = block(&page, "data");
    assert!(
        data["routes"][0]["path"]
            .as_str()
            .unwrap()
            .contains("</script>")
    );

    let report = markdown(&hostile(), &skipped);
    for line in report.lines() {
        // Outside code spans there is nothing of the source.
        let outside: String = line.split('`').step_by(2).collect();
        for text in ["<", "alert", "evil.test"] {
            assert!(!outside.contains(text), "{line}");
        }
        assert_eq!(line.matches('`').count() % 2, 0, "{line}");
    }
    assert!(!report.contains('\u{2028}'));
}

#[test]
fn the_page_loads_nothing_and_runs_only_its_own_program() {
    let page = html(&hostile(), &[], &BTreeMap::new());
    let policy = page
        .split_once("http-equiv=\"Content-Security-Policy\" content=\"")
        .unwrap()
        .1;
    let policy = policy.split_once('"').unwrap().0;
    assert!(
        policy.starts_with("default-src 'none'; script-src 'sha256-"),
        "{policy}"
    );
    assert!(!policy.contains("unsafe"), "{policy}");
    for text in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "<link",
        " src=\"",
        "url(http",
        "fetch(",
        "XMLHttpRequest",
    ] {
        assert!(!PAGE_JS.contains(text), "{text}");
        assert!(!PAGE_CSS.contains(text), "{text}");
    }
    // The hashes are those of the very text in the page.
    let program = page.split_once("<script>").unwrap().1;
    let program = program.split_once("</script>").unwrap().0;
    let style = page.split_once("<style>").unwrap().1;
    let style = style.split_once("</style>").unwrap().0;
    assert!(policy.contains(&hash(program)));
    assert!(policy.contains(&hash(style)));
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
}

#[test]
fn the_same_graph_gives_the_same_bytes_and_a_status_changes_only_its_block() {
    let graph = many((0..40).map(|i| format!("m{}/A{i}.x", i % 3)));
    let id = "m0/A0.x#T.Run~1".to_owned();
    let plain = html(&graph, &[], &BTreeMap::new());
    assert_eq!(plain, html(&graph, &[], &BTreeMap::new()));
    assert_eq!(markdown(&graph, &[]), markdown(&graph, &[]));
    let coloured = html(
        &graph,
        &[],
        &BTreeMap::from([
            (id.clone(), "converted".into()),
            ("gone".into(), "manual".into()),
        ]),
    );
    assert_eq!(block(&plain, "data"), block(&coloured, "data"));
    assert_eq!(
        block(&coloured, "status"),
        serde_json::json!({ id: "converted" })
    );
    let cut = |page: &str| {
        let (head, rest) = page.split_once("id=\"status\">").unwrap();
        (
            head.to_owned(),
            rest.split_once("</script>").unwrap().1.to_owned(),
        )
    };
    assert_eq!(cut(&plain), cut(&coloured));
}

#[test]
fn every_unknown_is_named_in_the_page_and_the_report() {
    let mut b = Builder::default();
    let f = function(&mut b, "a/A.x", "Run");
    let u = b.node(Node::new("u:x", NodeKind::Unknown, "Mystery", "x").fact("reason", "no type"));
    b.edge(&f, &u, EdgeKind::Calls, Certainty::Unknown, Some("no type"));
    b.node(Node::new("u:alone", NodeKind::Unknown, "Lonely", "x"));
    let skipped = [Skipped {
        path: "b/Big.x".into(),
        reason: "too large".into(),
    }];
    let graph = b.finish();
    let data = block(&html(&graph, &skipped, &BTreeMap::new()), "data");
    let unread = data["unread"].to_string();
    let report = markdown(&graph, &skipped);
    for name in ["Mystery", "Lonely", "b/Big.x"] {
        assert!(unread.contains(name), "{unread}");
        assert!(report.contains(name), "{report}");
    }
}

#[test]
fn a_function_is_named_by_its_class_whether_or_not_the_name_holds_it() {
    let mut b = Builder::default();
    for (id, name, container) in [
        (
            "f:a/A.x#Create.Handler.Handle~1",
            "Create.Handler.Handle",
            "App.Articles",
        ),
        ("f:a/A.x#read~1", "read", "app.api"),
    ] {
        let node = Node::new(id, NodeKind::Function, name, "x");
        b.node(node.inside(container).at("a/A.x", 1));
    }
    let data = block(&html(&b.finish(), &[], &BTreeMap::new()), "data");
    let of = |at: usize, key: &str| data["fns"][at][key].as_str().unwrap().to_owned();
    assert_eq!(of(0, "name"), "Create.Handler.Handle");
    assert_eq!(of(0, "type"), "Create.Handler");
    assert_eq!(of(1, "name"), "api.read");
    assert_eq!(of(1, "type"), "api");
}

#[test]
fn what_was_left_out_on_purpose_is_not_among_the_unknowns() {
    let skip = |path: &str, reason: &str| Skipped {
        path: path.into(),
        reason: reason.into(),
    };
    let drawing = Drawing {
        graph: many(std::iter::once("a/A.x".to_owned())),
        on_purpose: vec![skip("tests/T.x", "a test"), skip(HOSTILE, HOSTILE)],
    };
    let skipped = [
        skip("big/Big.x", "too large"),
        skip("tests/T.x", "a test"),
        skip(HOSTILE, HOSTILE),
    ];
    let page = super::html(&drawing, &skipped, &BTreeMap::new());
    assert_eq!(page.matches("</script").count(), 3);
    let data = block(&page, "data");
    let count = |key: &str| data[key].as_array().unwrap().len();
    assert_eq!((count("unread"), count("left_out")), (1, 2));
    assert_eq!(data["unread"][0]["what"], "big/Big.x");
    assert_eq!(data["left_out"][0]["what"], "tests/T.x");
    assert_eq!(data["left_out"][0]["why"], "a test");

    let report = super::markdown(&drawing, &skipped);
    let part = |title: &str| {
        let (_, rest) = report.split_once(&format!("\n## {title}\n")).unwrap();
        rest.split("\n## ").next().unwrap().to_owned()
    };
    assert!(part("Left out on purpose").contains("tests/T.x"));
    assert!(!part("Could not be read").contains("tests/T.x"));
    assert!(part("Could not be read").contains("big/Big.x"));
    assert!(report.contains("Things that could not be read or resolved: 1\n"));
    assert!(report.contains("Files left out on purpose: 2\n"));
}

#[test]
fn start_up_statements_are_no_function_declarations_are_apart_and_no_route_is_said_first() {
    let mut b = Builder::default();
    function(&mut b, "A.x", "Run");
    let declared = function(&mut b, "A.x", "Load");
    b.get_mut(&declared)
        .unwrap()
        .facts
        .insert("declaration".into(), "no body".into());
    let top = function(&mut b, "A.x", "<top-level>");
    b.get_mut(&top)
        .unwrap()
        .facts
        .insert("symbol".into(), "top-level".into());
    let report = markdown(&b.finish(), &[]);
    assert!(
        report.contains("- Functions: 2 (1 of them a declaration without a body)"),
        "{report}"
    );
    let notice = report.find("**No route was read").expect(&report);
    assert!(notice < report.find("## Size").unwrap(), "{report}");
}

#[test]
fn routes_with_no_check_seen_and_routes_where_it_is_not_known_are_counted_apart() {
    let mut b = Builder::default();
    for (path, guard, not_known) in [
        ("/none", None, None),
        ("/later", None, Some("middleware: runs before it")),
        ("/checked", Some(true), Some("middleware: runs before it")),
        ("/filtered", Some(false), None),
    ] {
        let mut node = Node::new(format!("route:GET {path}"), NodeKind::Route, path, "x");
        node.route = Some(Route {
            framework: "x".into(),
            method: "GET".into(),
            path: path.into(),
            guards: guard
                .map(|known| Guard {
                    name: "Check".into(),
                    known,
                })
                .into_iter()
                .collect(),
        });
        if let Some(why) = not_known {
            node = node.fact("not_known", why);
        }
        b.node(node);
    }
    let graph = b.finish();
    let report = markdown(&graph, &[]);
    assert!(
        report.contains("Routes with no check seen before them: 1\n"),
        "{report}"
    );
    assert!(
        report.contains("Routes where it is not known whether anything is checked: 2\n"),
        "{report}"
    );
    assert!(
        report.contains("not known (`middleware: runs before it`)"),
        "{report}"
    );
    let data = block(&html(&graph, &[], &BTreeMap::new()), "data");
    assert!(
        data["routes"]
            .to_string()
            .contains("middleware: runs before it")
    );
}

#[test]
fn the_page_shows_parts_without_arrows_or_hatching() {
    for gone in ["→", "arrow", "marker", "stripes", "✕", "An arrow"] {
        assert!(!PAGE_JS.contains(gone), "{gone}");
        assert!(!PAGE_CSS.contains(gone), "{gone}");
    }
    for said in ["Used by", "Uses", "Left for you", "converted", "More"] {
        assert!(PAGE_JS.contains(said), "{said}");
    }
}

#[test]
fn the_parts_say_what_is_converted_and_what_they_use() {
    let mut b = Builder::default();
    let low = function(&mut b, "core/A.x", "Run");
    let high = function(&mut b, "web/B.x", "Run");
    b.edge(&high, &low, EdgeKind::Calls, Certainty::Exact, None);
    let graph = b.finish();
    let id = low.strip_prefix("f:").unwrap_or(&low).to_owned();
    let status = BTreeMap::from([(id, "converted".to_owned())]);

    let found = parts(&drawn(&graph), &[], &status);

    assert_eq!(found.len(), 2);
    let web = found.iter().position(|p| p.name == "web").unwrap();
    let core = found.iter().position(|p| p.name == "core").unwrap();
    assert_eq!((found[core].functions, found[core].converted), (1, 1));
    assert_eq!((found[web].functions, found[web].converted), (1, 0));
    assert_eq!(found[web].uses, [core]);
    assert!(found[core].uses.is_empty());
}

#[test]
fn the_head_of_the_page_uses_the_words_of_its_tiles() {
    let mut b = Builder::default();
    function(&mut b, "A.x", "Run");
    let status = BTreeMap::from([(
        super::SAID.to_owned(),
        "Converted 1, need review 2, manual work 3.".to_owned(),
    )]);
    let page = html(&b.finish(), &[], &status);
    assert!(
        page.contains("Converted 1, written, please check 2, left for you 3."),
        "{}",
        block(&page, "status")
    );
}
