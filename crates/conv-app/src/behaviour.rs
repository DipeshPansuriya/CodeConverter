//! The behaviour proof of `convert --run-old-app`: the new project is built,
//! both apps are asked the same, and what came out is kept in
//! `.converter/comparison.json` and printed.

use std::fs;
use std::io::{self, BufRead as _, Write as _};
use std::path::Path;

use conv_core::front::{self as decided, Proven};
use conv_core::fsio;
use serde_json::Value;

/// In the output folder.
pub const KEPT: &str = ".converter/comparison.json";

/// Shows what the locked box does and asks. Only `y` or `yes` is a yes.
pub fn asked(limits: &[String]) -> bool {
    println!("What the locked box does and cannot do:");
    for line in limits {
        println!("  {line}");
    }
    print!("Build and run your old app on this computer now? [y/N] ");
    let _ = io::stdout().flush();
    let mut typed = String::new();
    let read = io::stdin().lock().read_line(&mut typed);
    println!();
    read.is_ok() && matches!(typed.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// The words of a kept result.
pub fn lines(kept: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let all = |v: &Value| v.as_array().cloned().unwrap_or_default();
    if let Some(why) = kept["failed"].as_str() {
        out.push(format!(
            "Behaviour: not compared: {why}. Nothing is proven."
        ));
        return out;
    }
    out.push("Behaviour, old app against new:".into());
    for route in all(&kept["routes"]) {
        let word = match route["verdict"].as_str() {
            Some("same") => "proven same",
            Some("different") => "different",
            _ => "not compared",
        };
        out.push(format!(
            "  {} {}: {word}: {}",
            text(&route["method"]),
            text(&route["path"]),
            text(&route["why"])
        ));
        for difference in all(&route["differences"]) {
            out.push(format!("    {}", text(&difference)));
        }
    }
    let count = |name: &str| kept[name].as_u64().unwrap_or(0);
    let (same, different, left) = (count("same"), count("different"), count("not_compared"));
    out.push(format!(
        "Proven same: {same} of {} routes (different: {different}, not compared: {left}). \
         Proven means on the requests tried.",
        same + different + left
    ));
    for note in all(&kept["notes"]) {
        out.push(format!("Note: {}", text(&note)));
    }
    out
}

/// The kept result of an output folder, if there is one.
pub fn kept(out: &Path) -> Option<Value> {
    serde_json::from_str(&fsio::read_text(&out.join(KEPT)).ok()?).ok()
}

/// The kept list of what is proven, if there is one.
pub fn proven(out: &Path) -> Option<Proven> {
    let kept = out.join(fsio::TOOL_DIR).join(decided::PROVEN);
    serde_json::from_str(&fsio::read_text(&kept).ok()?).ok()
}

/// One word of a shell command.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

/// Who answers each address now, and how the front is started beside the old
/// app.
pub fn how_to_start(source: &Path, out: &Path, app: Option<&str>, reviewed: bool) -> Vec<String> {
    let report: Value = fsio::read_text(&out.join(fsio::TOOL_DIR).join("report.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let Ok(front) = serde_json::from_value::<decided::Front>(report["front"].clone()) else {
        return Vec::new();
    };
    if !front.refused.is_empty() {
        return vec![format!(
            "Front: forwarding is refused for this app: {}",
            front.refused.join("; ")
        )];
    }
    let proven = proven(out);
    let labels: Vec<&str> = front
        .addresses
        .iter()
        .map(|a| decided::labelled(a, proven.as_ref()).0)
        .collect();
    let count = |label: &str| labels.iter().filter(|l| **l == label).count();
    let mut lines = vec![format!(
        "Who answers the {} addresses: {} {}, {} {}, {} {}, {} {}. Each with its reason in {}.",
        labels.len(),
        count(decided::RUST_PROVEN),
        decided::RUST_PROVEN,
        count(decided::NOT_PROVEN),
        decided::NOT_PROVEN,
        count(decided::NOT_CONVERTED),
        decided::NOT_CONVERTED,
        count(decided::DIFFERS),
        decided::DIFFERS,
        conv_core::pipeline::REPORT_MD,
    )];
    let old = app.map_or_else(|| source.to_path_buf(), |a| source.join(a));
    lines.extend([
        "To run both, the old app first, then the Rust front before it:".into(),
        format!(
            "  dotnet run --project {} --urls http://127.0.0.1:5000",
            quoted(&old)
        ),
        format!(
            "  CONV_OLD_APP=http://127.0.0.1:5000 ADDR=127.0.0.1:5080 cargo run --release \
             --manifest-path {}",
            quoted(&out.join("Cargo.toml"))
        ),
    ]);
    if !reviewed {
        lines.push(
            "The front is switched off until its security review: until then CONV_OLD_APP is \
             ignored and routes that are not converted answer 501."
                .into(),
        );
    }
    lines
}

/// A result of an earlier run is not the result of this one.
pub fn forget(out: &Path) {
    // Not through a linked tool folder.
    let linked = out
        .join(fsio::TOOL_DIR)
        .symlink_metadata()
        .is_ok_and(|m| m.is_symlink());
    if !linked {
        let _ = fs::remove_file(out.join(KEPT));
        let _ = fs::remove_file(out.join(fsio::TOOL_DIR).join(decided::PROVEN));
    }
}

#[cfg(target_os = "macos")]
pub use run::{compare_apps, show_front};

#[cfg(target_os = "macos")]
mod run {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;

    use conv_core::convert::OutputStore as _;
    use conv_core::front::{self as decided, Proof, Proven};
    use conv_core::fsio::{self, OutputFolder};
    use conv_core::graph::{EdgeKind, Graph, NodeKind};
    use conv_core::pipeline::REPORT_MD;
    use conv_core::stamp;
    use conv_core::verify::{CHECK_TIMEOUT, run_command};
    use conv_runner::boxed::Consent;
    use conv_runner::compare::{Ask, Comparison, Route, Side, compare, front};
    use conv_runner::newapp;
    use serde_json::Value;

    /// The routes of the graph of this run, at the addresses the conversion's
    /// report gives their actions.
    fn routes(out: &Path) -> Vec<Route> {
        let read = |name: &str| fsio::read_text(&out.join(fsio::TOOL_DIR).join(name)).ok();
        let graph: Option<Graph> =
            read("graph.json").and_then(|text| serde_json::from_str(&text).ok());
        let report: Value = read("report.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        graph
            .map(|graph| served(graph, &report))
            .unwrap_or_default()
    }

    /// The parts of an address, a parameter whatever its name.
    fn parts(path: &str) -> Vec<String> {
        path.split('/')
            .filter(|p| !p.is_empty())
            .map(|p| {
                if p.starts_with('{') {
                    "{}".into()
                } else {
                    p.to_ascii_lowercase()
                }
            })
            .collect()
    }

    /// A convention of the app can put a prefix before every address, which the
    /// graph does not have. The report lists each action with its whole address:
    /// the route of the file that handles it, with the same verb and an address
    /// that ends as the graph writes it, at the nearest line, gives the prefix.
    pub(super) fn served(graph: Graph, report: &Value) -> Vec<Route> {
        let listed = report["routes"].as_array().map_or(&[][..], Vec::as_slice);
        let at: HashMap<&str, (&str, u32)> = graph
            .nodes
            .iter()
            .filter_map(|n| Some((n.id.as_str(), (n.path.as_deref()?, n.line?))))
            .collect();
        let handlers: HashMap<&str, (&str, u32)> = graph
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Handles)
            .filter_map(|e| Some((e.from.as_str(), *at.get(e.to.as_str())?)))
            .collect();
        graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Route)
            .filter_map(|n| Some((n, n.route.as_ref()?)))
            .map(|(n, r)| {
                let written = parts(&r.path);
                let handler = handlers.get(n.id.as_str());
                let prefixed = handler.and_then(|(file, line)| {
                    listed
                        .iter()
                        .filter(|l| {
                            !written.is_empty()
                                && l["file"].as_str() == Some(file)
                                && l["verb"]
                                    .as_str()
                                    .is_some_and(|v| v.eq_ignore_ascii_case(&r.method))
                        })
                        .filter_map(|l| {
                            let whole = l["path"].as_str()?;
                            let all = parts(whole);
                            let before = all.len().checked_sub(written.len())?;
                            let apart = l["line"].as_u64()?.abs_diff(u64::from(*line));
                            let words: Vec<&str> =
                                whole.split('/').filter(|p| !p.is_empty()).collect();
                            (all[before..] == written).then(|| (apart, words[..before].join("/")))
                        })
                        .min()
                });
                let path = match prefixed {
                    Some((_, before)) if !before.is_empty() => {
                        format!("/{before}/{}", r.path.trim_start_matches('/'))
                    }
                    _ => r.path.clone(),
                };
                Route {
                    method: r.method.clone(),
                    path,
                    guarded: !r.guards.is_empty(),
                }
            })
            .collect()
    }

    /// Builds the new project outside the box, with nothing the output folder
    /// brought, and returns its program.
    pub(super) fn build(out: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
        let mut new = newapp::cargo(out, "build")?;
        new.command
            .args
            .extend(["--release", "--message-format=json-render-diagnostics"].map(str::to_string));
        let done =
            run_command(&new.command, CHECK_TIMEOUT, cancel).map_err(|e| format!("cargo: {e}"))?;
        done.stdout
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|m| m["target"]["name"] == new.name.as_str())
            .find_map(|m| m["executable"].as_str().map(PathBuf::from))
            .filter(|_| done.exit_code == Some(0))
            .ok_or_else(|| "the new project could not be built".into())
    }

    /// Shows the converted app in front of the old one, address by address.
    pub fn show_front(
        source: &Path,
        out: &Path,
        app: Option<&str>,
        consent: Consent,
        cancel: &AtomicBool,
        say: &mut dyn FnMut(&str),
    ) -> Result<Vec<String>, String> {
        say("Building the new app (outside the locked box, as its check does)");
        let program = build(out, cancel)?;
        let new = front::New {
            routes: &routes(out),
            program: &program,
            out,
        };
        let shown = front::show(consent, source, app, &new, cancel, say)?;
        Ok(shown.words())
    }

    /// Compares the two apps and keeps the result.
    pub fn compare_apps(
        source: &Path,
        out: &Path,
        app: Option<&str>,
        consent: Consent,
        cancel: &AtomicBool,
        show: &mut dyn FnMut(&str),
    ) -> Result<Value, String> {
        let stamps = || (stamp::generated(out), stamp::source(source));
        let before = stamps();
        show("Building the new app (outside the locked box, as its check does)");
        let found = match build(out, cancel) {
            Ok(program) => {
                let routes = routes(out);
                let ask = Ask {
                    app,
                    new: Side::Program(&program),
                    routes: &routes,
                };
                show("Asking both apps the same, each in its own locked box");
                compare(consent, source, &ask, cancel, show)
            }
            Err(why) => Comparison {
                failed: Some(why),
                ..Comparison::default()
            },
        };
        for why in &found.left_behind {
            show(&format!("A work folder could not be removed: {why}"));
        }
        let kept = found.to_json();
        let folder = OutputFolder::open(source, out).map_err(|e| e.to_string())?;
        let text = format!("{kept:#}\n");
        folder
            .write(&format!("{}/comparison.json", fsio::TOOL_DIR), &text)
            .map_err(|e| format!("the comparison could not be kept: {e}"))?;
        keep_proven(source, &folder, out, &found, before, stamps())
            .map_err(|e| format!("the list of what is proven could not be kept: {e}"))?;
        Ok(kept)
    }

    /// Writes what the comparison proves, of the code it compared: where that
    /// changed while it ran, the list is of no code and proves nothing.
    fn keep_proven(
        source: &Path,
        folder: &OutputFolder,
        out: &Path,
        found: &Comparison,
        before: (Option<String>, Option<String>),
        after: (Option<String>, Option<String>),
    ) -> Result<(), String> {
        let read = |name: &str| fsio::read_text(&out.join(name)).map_err(|e| e.to_string());
        let report = format!("{}/report.json", fsio::TOOL_DIR);
        let json = read(&report)?;
        let kept: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        // Not a web backend: no address, so nothing to list.
        let Ok(front) = serde_json::from_value::<decided::Front>(kept["front"].clone()) else {
            return Ok(());
        };
        let compared: Vec<Proof> = found
            .routes
            .iter()
            .map(|r| Proof {
                verb: r.method.clone(),
                path: r.path.clone(),
                state: r.state,
                requests: r.requests,
                answered: r.answered,
                refused: r.refused,
                why: r.proof.clone(),
            })
            .collect();
        let same = |a: Option<String>, b: Option<String>| a.filter(|a| Some(a) == b.as_ref());
        let proven = Proven {
            rust: same(before.0, after.0).unwrap_or_default(),
            source: same(before.1, after.1).unwrap_or_default(),
            source_folder: source
                .canonicalize()
                .map_err(|e| e.to_string())?
                .display()
                .to_string(),
            addresses: decided::proofs(&front, &compared),
        };
        let write = |name: &str, text: &str| folder.write(name, text).map_err(|e| e.to_string());
        let text = serde_json::to_string_pretty(&proven).map_err(|e| e.to_string())?;
        write(&format!("{}/{}", fsio::TOOL_DIR, decided::PROVEN), &text)?;
        let markdown = read(REPORT_MD)?;
        if let Some((json, markdown)) = decided::rewritten(&json, &markdown, &proven) {
            write(&report, &json)?;
            write(REPORT_MD, &markdown)?;
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    use conv_core::graph::{Certainty, Edge, EdgeKind, Graph, Node, NodeKind, Origin, Route};
    use serde_json::json;

    use super::run::{build, served};

    /// RealWorld: `ApiRoutePrefixConvention` puts `api` before every address.
    /// Only the handler of a route of the graph has a file and a line.
    #[test]
    fn a_route_of_the_graph_takes_the_address_of_the_report() {
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        for (id, file, line, path) in [
            ("a", "Users.cs", 10, "/users"),
            ("b", "Users.cs", 20, "/users/{id}"),
            ("c", "Other.cs", 5, "/users"),
        ] {
            let mut route = Node::new(id, NodeKind::Route, path, "c-sharp");
            route.route = Some(Route {
                framework: "aspnetcore".into(),
                method: "GET".into(),
                path: path.into(),
                guards: Vec::new(),
            });
            let handler = format!("f{id}");
            edges.push(Edge {
                from: id.into(),
                to: handler.clone(),
                kind: EdgeKind::Handles,
                certainty: Certainty::Exact,
                origin: Origin::Parsed,
                reason: None,
            });
            nodes.push(route);
            nodes.push(Node::new(handler, NodeKind::Function, "Get", "c-sharp").at(file, line));
        }
        let graph = Graph {
            schema: 1,
            nodes,
            edges,
            dropped: 0,
        };
        let listed = |file: &str, line: u32, path: &str| json!({"verb": "GET", "path": path, "file": file, "line": line});
        let report = json!({"routes": [
            listed("Users.cs", 9, "/api/users"),
            // The report does not keep the name of a parameter.
            listed("Users.cs", 19, "/api/users/{p2}"),
            // Another action whose address only ends alike.
            listed("Other.cs", 5, "/myusers"),
        ]});
        let paths: Vec<String> = served(graph, &report).into_iter().map(|r| r.path).collect();
        assert_eq!(paths, ["/api/users", "/api/users/{id}", "/users"]);
    }

    /// N10. The new project is built outside the box: nothing the output folder
    /// brought may run then.
    #[test]
    fn a_config_planted_in_the_output_folder_is_not_run_by_the_build() {
        let out = tempfile::tempdir().unwrap();
        let marker = out.path().join("ran");
        let script = out.path().join("mark.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\nexec \"$@\"\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        for (file, text) in [
            (
                "Cargo.toml",
                "[package]\nname = \"planted\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n"
                    .to_string(),
            ),
            ("src/main.rs", "fn main() {}\n".to_string()),
            (
                ".cargo/config.toml",
                format!("[build]\nrustc-wrapper = \"{}\"\n", script.display()),
            ),
        ] {
            let path = out.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let built = build(out.path(), &Default::default());
        assert!(!marker.exists(), "the planted script ran as the user");
        assert!(built.unwrap_err().contains(".cargo"));
    }

    /// The program of a generated project is built away from the output folder,
    /// so a `target` folder brought with it is never used.
    #[test]
    fn the_new_app_is_built_outside_the_output_folder() {
        let out = tempfile::tempdir().unwrap();
        let text = conv_runner::newapp::written("planted").unwrap();
        fs::write(out.path().join("Cargo.toml"), text).unwrap();
        fs::create_dir(out.path().join("src")).unwrap();
        fs::write(out.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        // Writes the lock file and downloads the crates: the build below runs
        // offline, and a clean computer has none of them yet.
        let fetched = Command::new("cargo")
            .arg("fetch")
            .current_dir(out.path())
            .status()
            .unwrap();
        assert!(fetched.success());
        let program = build(out.path(), &Default::default()).unwrap();
        assert!(!program.starts_with(out.path().canonicalize().unwrap()));
        assert!(!out.path().join("target").exists());
    }
}
