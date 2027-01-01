//! One set of totals: the live line, `status`, `REPORT.md`, `ANALYSIS.md` and
//! the graph page, the window's map and the graph tiles, on the mini fixture and on every project in
//! `fixtures/cache` (read only, never built or run; absent ones are skipped).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn app(args: &[&std::ffi::OsStr]) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
        .args(args)
        .env("CONV_LLM_URL", "http://127.0.0.1:9")
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("output"),
        )
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn block(page: &str, id: &str) -> serde_json::Value {
    let open = format!("<script type=\"application/json\" id=\"{id}\">");
    let rest = page.split_once(&open).unwrap().1;
    serde_json::from_str(rest.split_once("</script>").unwrap().0).unwrap()
}

/// The number before `word` in `text`, as in "7 modules".
fn number(text: &str, word: &str) -> usize {
    let at = text
        .find(word)
        .unwrap_or_else(|| panic!("{word} in {text}"));
    let digits = text[..at].trim_end();
    let start = digits.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    digits[start..]
        .parse()
        .unwrap_or_else(|_| panic!("{word} in {text}"))
}

/// The number after `label` in `ANALYSIS.md`.
fn listed(analysis: &str, label: &str) -> usize {
    let rest = analysis
        .split_once(label)
        .unwrap_or_else(|| panic!("{label}"))
        .1;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap()
}

/// Every number a reader sees on the graph page, read from what its program
/// puts on screen. Skipped where `node` is not installed.
fn rendered(
    name: &str,
    out: &Path,
    analysis: &str,
    total: usize,
    states: &[(&str, usize)],
    routes: usize,
) {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/page/render.js");
    let page = out.join("analysis/graph.html");
    let Ok(run) = Command::new("node").arg(program).arg(page).output() else {
        eprintln!("{name}: `node` is not installed, the page was not rendered");
        return;
    };
    assert!(
        run.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let seen: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    let strings = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    };
    let overview = strings(&seen["overview"]).join("\n");

    // Converted, written to be checked, and left for a person.
    let to_write: usize = states[..3].iter().map(|s| s.1).sum();
    assert_eq!(
        number(&overview, " function"),
        to_write,
        "{name}: {overview}"
    );
    assert_eq!(
        number(&overview, " part"),
        listed(analysis, "- Modules: "),
        "{name}"
    );
    if routes > 0 {
        assert_eq!(number(&overview, " web address"), routes, "{name}");
    } else {
        assert!(overview.contains("No web address was found"), "{name}");
    }
    assert_eq!(
        number(&overview, " table"),
        listed(analysis, "- Tables and collections: "),
        "{name}"
    );
    assert_eq!(listed(analysis, "- Functions: "), total, "{name}");
    assert!(overview.contains("Start-up code"), "{name}: {overview}");

    // The boxes add up to the totals, in all and state by state.
    let mut sum = 0;
    let mut tiles = [0; 3];
    let mut by_state = vec![0; states.len()];
    let boxes = seen["boxes"].as_array().unwrap();
    let modules = seen["modules"].as_array().unwrap();
    assert_eq!(boxes.len(), modules.len(), "{name}");
    for (drawn, module) in boxes.iter().zip(modules) {
        // A part says "Name, N functions: a converted, b left for you".
        let label = drawn["label"].as_str().unwrap();
        let (head, each) = label.split_once(": ").unwrap_or((label, ""));
        let (_, count) = head.rsplit_once(", ").unwrap();
        let functions: usize = count.split_once(' ').unwrap().0.parse().unwrap();
        sum += functions;
        let marks: Vec<(usize, &str)> = each
            .split("; ")
            .filter_map(|m| m.split_once(' '))
            .map(|(n, word)| (n.parse().unwrap(), word))
            .collect();
        assert_eq!(
            marks.iter().map(|m| m.0).sum::<usize>(),
            functions,
            "{name}: {label}"
        );

        // What the tile shows, in the three words of every place.
        let tile = drawn["seen"].as_str().unwrap();
        let apart: usize = marks
            .iter()
            .filter(|m| !states[..3].iter().any(|s| s.0 == m.1))
            .map(|m| m.0)
            .sum();
        if functions == apart {
            assert!(tile.contains("Nothing to write here"), "{name}: {tile}");
        } else {
            let each: Vec<String> = states[..3]
                .iter()
                .enumerate()
                .map(|(at, (word, _))| {
                    let n = marks.iter().find(|m| m.1 == *word).map_or(0, |m| m.0);
                    tiles[at] += n;
                    format!("{n} {word}")
                })
                .collect();
            assert!(tile.ends_with(&each.join("; ")), "{name}: {tile}");
        }

        let titles = strings(&module["titles"]);
        let heading = titles.iter().find(|t| t.ends_with("to write"));
        assert_eq!(
            number(heading.unwrap(), " function"),
            functions - apart,
            "{name}: {titles:?}"
        );
        let listed: u64 = module["cards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["title"] != "Start-up code")
            .map(|c| c["items"].as_u64().unwrap())
            .sum();
        assert_eq!(listed, functions as u64, "{name}: {titles:?}");
        for (at, (word, _)) in states.iter().enumerate() {
            by_state[at] += marks
                .iter()
                .filter(|m| m.1 == *word)
                .map(|m| m.0)
                .sum::<usize>();
        }
    }
    assert_eq!(sum, total, "{name}: the boxes");
    assert_eq!(
        tiles.to_vec(),
        [states[0].1, states[1].1, states[2].1],
        "{name}"
    );
    for ((word, expected), found) in states.iter().zip(by_state) {
        assert_eq!(found, *expected, "{name}: {word} in the boxes");
    }

    let nav = strings(&seen["nav"]).join("\n");
    let tab = |title: &str| -> usize {
        let rest = nav.split_once(&format!("{title} (")).unwrap().1;
        rest.split_once(')').unwrap().0.parse().unwrap()
    };
    assert_eq!(tab("Web addresses"), routes, "{name}");
    assert_eq!(
        tab("Could not be read"),
        listed(analysis, "- Things that could not be read or resolved: "),
        "{name}"
    );
    assert_eq!(
        tab("Left out on purpose"),
        listed(analysis, "- Files left out on purpose: "),
        "{name}"
    );
    for (view, title) in [
        ("routes", "Web addresses"),
        ("services", "Services"),
        ("unread", "Could not be read"),
        ("left", "Left out on purpose"),
    ] {
        let said = strings(&seen["tabs"][view]).join("\n");
        if tab(title) > 0 {
            assert!(
                said.contains(&format!(" of {} shown", tab(title))),
                "{name} {view}: {said}"
            );
        }
    }
}

#[test]
fn the_five_places_give_the_same_totals() {
    // `made-repository` has classes made for each `T` of a generic repository.
    let mut projects = vec![
        fixtures().join("csharp/mini"),
        fixtures().join("csharp/made-repository"),
    ];
    if let Ok(found) = fs::read_dir(fixtures().join("cache")) {
        projects.extend(
            found
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| p.is_dir())
                // Python and Angular samples are read only: nothing to count.
                .filter(|p| {
                    let found = conv_core::scan::scan(p).unwrap();
                    conv_backend::python::framework(&found).is_none()
                        && (conv_angular::detect(&found).is_none()
                            || conv_core::convert::Converter::detect(
                                &conv_backend::csharp::CSharp,
                                &found,
                            )
                            .is_some())
                }),
        );
    }
    for source in projects {
        let name = source.file_name().unwrap().to_string_lossy().into_owned();
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("app-rs");
        let (_, live) = app(&[
            "convert".as_ref(),
            source.as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--no-llm".as_ref(),
        ]);
        let report: conv_core::model::Report =
            serde_json::from_str(&fs::read_to_string(out.join(".converter/report.json")).unwrap())
                .unwrap();
        let c = conv_core::report::counts(&report);
        let said = c.sentence();
        println!("{name}: {said}");

        // The live line: what has code is what is converted, to review or manual.
        let needed = c.converted + c.needs_review + c.manual;
        assert!(
            live.contains(&format!("/{needed} with code]")),
            "{name} live: {live}"
        );
        let (status, _) = app(&["status".as_ref(), out.as_os_str()]);
        assert!(
            status.contains(&said),
            "{name} status: {said} not in {status}"
        );
        let md = fs::read_to_string(out.join("REPORT.md")).unwrap();
        assert!(md.contains(&said), "{name} REPORT.md: {said}");
        let analysis = fs::read_to_string(out.join("analysis/ANALYSIS.md")).unwrap();
        assert!(analysis.contains(&said), "{name} ANALYSIS.md: {said}");
        let page = fs::read_to_string(out.join("analysis/graph.html")).unwrap();
        let states = block(&page, "status");
        // The page says them in the words of its own tiles.
        let in_page = said
            .replace("need review ", "written, please check ")
            .replace("manual work ", "left for you ");
        assert_eq!(
            states["#said"].as_str(),
            Some(in_page.as_str()),
            "{name} page"
        );
        let coloured = |state: &str| {
            let all = states.as_object().unwrap().values();
            all.filter(|v| v.as_str() == Some(state)).count()
        };
        assert_eq!(
            [
                coloured("converted"),
                coloured("needs_review"),
                coloured("manual"),
                coloured("not_needed"),
                coloured("declaration"),
            ],
            [
                c.converted,
                c.needs_review,
                c.manual,
                c.not_needed,
                c.declarations
            ],
            "{name} box colours"
        );

        let c_all = c.converted + c.needs_review + c.manual + c.declarations + c.not_needed;
        // The map of the window: the same three numbers.
        let project = conv_core::scan::scan(&source).unwrap();
        let drawing = conv_core::graph_view::Drawing {
            graph: conv_backend::csharp::analyze(&project).value,
            on_purpose: Default::default(),
        };
        let map = conv_core::graph_view::parts(
            &drawing,
            &project.skipped,
            &conv_core::graph_view::statuses(&out),
        );
        assert_eq!(
            [
                map.iter().map(|p| p.converted).sum::<usize>(),
                map.iter().map(|p| p.review).sum(),
                map.iter().map(|p| p.manual).sum(),
                map.iter().map(|p| p.functions).sum(),
            ],
            [
                c.converted,
                c.needs_review,
                c.manual,
                c.converted + c.needs_review + c.manual
            ],
            "{name} map of the window"
        );

        rendered(
            &name,
            &out,
            &analysis,
            c_all,
            &[
                ("converted", c.converted),
                ("written, please check", c.needs_review),
                ("left for you", c.manual),
                ("not needed", c.not_needed),
                ("declaration without a body", c.declarations),
            ],
            conv_core::report::routes_found(&report),
        );

        // `analyze` over the same folder keeps the totals of the run.
        app(&[
            "analyze".as_ref(),
            source.as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
        ]);
        let analysis = fs::read_to_string(out.join("analysis/ANALYSIS.md")).unwrap();
        assert!(analysis.contains(&said), "{name} ANALYSIS.md after analyze");
    }
}
