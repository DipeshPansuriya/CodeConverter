//! Writes a React + TypeScript + Vite project for an Angular app (PLAN-V2
//! Track A, A2). Nothing of the source is run; what is not converted is a
//! visible placeholder or stub and is listed.

mod classes;
mod output;
mod routes;
mod styles;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component as Part, Path, PathBuf};

use conv_core::model::Project;
use oxc_allocator::Allocator;
use serde::Serialize;
use serde_json::Value;

use crate::detect::{self, App};
use crate::helper;
use crate::source::{Sources, prop, text_of};

pub const CONVERTER: &str = "frontend-angular";
pub const REPORT_MD: &str = "REPORT.md";
const TOOL: &str = ".converter";
/// Exact versions of the generated project (PLAN-V2 section 13).
const DEPENDENCIES: [(&str, &str); 3] = [
    ("react", "19.3.1"),
    ("react-dom", "19.3.1"),
    ("rxjs", "7.8.2"),
];
const DEV: [(&str, &str); 5] = [
    ("@types/react", "19.3.4"),
    ("@types/react-dom", "19.3.0"),
    ("@vitejs/plugin-react", "6.4.0"),
    ("typescript", "7.1.2"),
    ("vite", "8.4.5"),
];
const LOCK: &str = include_str!("../../template/package-lock.json");
const RUNTIME: [(&str, &str); 12] = [
    ("html.ts", include_str!("../../runtime/html.ts")),
    ("rx-let.ts", include_str!("../../runtime/rx-let.ts")),
    ("core.ts", include_str!("../../runtime/core.ts")),
    ("view.tsx", include_str!("../../runtime/view.tsx")),
    ("router.tsx", include_str!("../../runtime/router.tsx")),
    ("http.ts", include_str!("../../runtime/http.ts")),
    ("forms.ts", include_str!("../../runtime/forms.ts")),
    ("stub.ts", include_str!("../../runtime/stub.ts")),
    ("sanitize.ts", include_str!("../../runtime/sanitize.ts")),
    ("common.ts", include_str!("../../runtime/common.ts")),
    ("platform.tsx", include_str!("../../runtime/platform.tsx")),
    (
        "rxjs-interop.ts",
        include_str!("../../runtime/rxjs-interop.ts"),
    ),
];
const PIPES: &str = include_str!("../../runtime/pipes.ts");
const ASSETS: [&str; 14] = [
    "svg", "png", "jpg", "jpeg", "gif", "webp", "ico", "woff", "woff2", "ttf", "eot", "css",
    "json", "txt",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Converted,
    PleaseCheck,
    LeftForYou,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub kind: &'static str,
    pub name: String,
    pub file: String,
    pub line: u32,
    pub status: State,
    pub why: String,
}

#[derive(Debug, Default, Serialize, Clone, Copy)]
pub struct Tally {
    pub converted: usize,
    pub please_check: usize,
    pub left_for_you: usize,
}

impl Tally {
    pub fn total(&self) -> usize {
        self.converted + self.please_check + self.left_for_you
    }
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub converter: &'static str,
    pub components: Tally,
    pub template_nodes: Tally,
    pub services: Tally,
    pub routes: Tally,
    /// Files of TypeScript: carried over, carried over with a note, stubbed.
    pub files: Tally,
    pub items: Vec<Item>,
    /// Said as it is: the tool builds nothing and looks at nothing.
    pub not_checked: [&'static str; 3],
}

impl Summary {
    pub fn tallies(&self) -> [(&'static str, Tally); 5] {
        [
            ("Components", self.components),
            ("Template nodes", self.template_nodes),
            ("Services", self.services),
            ("Routes", self.routes),
            ("TypeScript files", self.files),
        ]
    }
    /// 0 all converted, 2 something to check or left.
    pub fn exit_code(&self) -> u8 {
        let open =
            self.tallies().iter().any(|(_, t)| t.total() != t.converted) || !self.items.is_empty();
        if open { 2 } else { 0 }
    }
}

fn add(t: &mut Tally, state: State) {
    match state {
        State::Converted => t.converted += 1,
        State::PleaseCheck => t.please_check += 1,
        State::LeftForYou => t.left_for_you += 1,
    }
}

/// `path` under the source, never through a link.
fn plain_file(root: &Path, path: &str) -> Option<PathBuf> {
    let mut at = root.to_path_buf();
    for part in Path::new(path).components() {
        match part {
            Part::Normal(p) => at.push(p),
            Part::CurDir => continue,
            _ => return None,
        }
        if at.symlink_metadata().ok()?.file_type().is_symlink() {
            return None;
        }
    }
    at.is_file().then_some(at)
}

/// A version that can only come from the registry, and nothing else.
fn exact_version(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or_default();
    core.split('.').count() == 3
        && core
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
}

/// Not a URL, `file:`, git, alias or workspace form.
fn registry_spec(v: &str) -> bool {
    !v.is_empty() && !v.contains([':', '/', '\\'])
}

fn package_name(n: &str) -> bool {
    let plain = |p: &str| {
        !p.is_empty()
            && !p.starts_with(['.', '_'])
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._~".contains(&b))
    };
    match n.strip_prefix('@') {
        Some(rest) => rest
            .split_once('/')
            .is_some_and(|(a, b)| plain(a) && plain(b)),
        None => plain(n),
    }
}

/// The exact version the lock file of the project has for a package.
fn locked(project: &Project, app: &App, name: &str) -> Option<String> {
    let text = |file: &str| {
        plain_file(&project.root, &format!("{}{file}", app.folder))
            .and_then(|p| fs::read_to_string(p).ok())
    };
    if let Some(json) =
        text("package-lock.json").and_then(|t| serde_json::from_str::<Value>(&t).ok())
        && let Some(v) = json["packages"][format!("node_modules/{name}")]["version"].as_str()
    {
        return Some(v.to_owned());
    }
    let bun = text("bun.lock")?;
    let start = format!("\"{name}\": [\"{name}@");
    let line = bun
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(&start))?;
    line.split('"').next().map(str::to_owned)
}

struct Settings {
    entry: String,
    index: String,
    styles: Vec<String>,
    assets: Vec<Value>,
    swaps: bool,
}

fn settings(project: &Project, app: &App) -> Settings {
    let json: Value = plain_file(&project.root, &format!("{}angular.json", app.folder))
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let target = json["projects"]
        .as_object()
        .and_then(|p| p.values().find(|v| v["projectType"] != "library"))
        .map(|p| p["architect"]["build"].clone())
        .unwrap_or_default();
    let options = &target["options"];
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    Settings {
        entry: options["browser"]
            .as_str()
            .or_else(|| options["main"].as_str())
            .unwrap_or("src/main.ts")
            .to_owned(),
        index: options["index"]
            .as_str()
            .unwrap_or("src/index.html")
            .to_owned(),
        styles: list(&options["styles"])
            .iter()
            .filter_map(|s| s.as_str().or_else(|| s["input"].as_str()))
            .map(str::to_owned)
            .collect(),
        assets: list(&options["assets"]),
        swaps: target["configurations"]
            .to_string()
            .contains("fileReplacements"),
    }
}

/// The files below a folder of the source, links left alone.
fn walk(root: &Path, folder: &str, depth: usize, out: &mut Vec<String>) {
    if depth > 8 || out.len() > 5000 {
        return;
    }
    let Ok(entries) = fs::read_dir(root.join(folder)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') || name == "node_modules" || kind.is_symlink() {
            continue;
        }
        let path = format!("{}/{name}", folder.trim_end_matches('/'));
        if kind.is_dir() {
            walk(root, &path, depth + 1, out);
        } else {
            out.push(path);
        }
    }
}

/// Empties the values under secret-like names.
fn redact_json(data: &mut Value) -> bool {
    let mut found = false;
    match data {
        Value::Object(map) => {
            for (name, value) in map {
                match value.as_str() {
                    Some(text) if classes::secret_value(name, text) => {
                        *value = Value::String(String::new());
                        found = true;
                    }
                    _ => found |= redact_json(value),
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| found |= redact_json(v)),
        _ => {}
    }
    found
}

fn copy_assets(
    project: &Project,
    app: &App,
    assets: &[Value],
    out: &output::Out,
    items: &mut Vec<Item>,
) -> Result<(), String> {
    let mut left = |name: &str, why: &str| {
        items.push(Item {
            kind: "asset",
            name: name.to_owned(),
            file: "angular.json".into(),
            line: 0,
            status: State::LeftForYou,
            why: why.to_owned(),
        });
    };
    for asset in assets {
        let (input, to, glob) = match asset.as_str() {
            Some(path) => {
                let path = path.trim_end_matches('/');
                let to = path.strip_prefix("src/").unwrap_or(path);
                (path.to_owned(), to.to_owned(), None)
            }
            None => (
                asset["input"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_end_matches('/')
                    .to_owned(),
                asset["output"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_matches('/')
                    .to_owned(),
                asset["glob"].as_str(),
            ),
        };
        let full = format!("{}{input}", app.folder);
        let mut files = Vec::new();
        if plain_file(&project.root, &full).is_some() {
            files.push((full.clone(), to.clone()));
        } else {
            let mut found = Vec::new();
            if !input.split('/').any(|p| p == "..") {
                walk(&project.root, &full, 0, &mut found);
            }
            for path in found {
                let rest = path[full.len()..].trim_start_matches('/').to_owned();
                let name = rest.rsplit('/').next().unwrap_or_default();
                let fits = match glob {
                    None | Some("**/*") | Some("**") => true,
                    Some(g) if g.starts_with("*.") => rest == name && name.ends_with(&g[1..]),
                    Some(g) => rest == g,
                };
                if fits {
                    let to = format!("{to}/{rest}").trim_start_matches('/').to_owned();
                    files.push((path, to));
                }
            }
        }
        if files.is_empty() {
            left(
                &input,
                "no such file in the project (a submodule that was not fetched?)",
            );
        }
        for (from, to) in files {
            let extension = from
                .rsplit_once('.')
                .map_or("", |e| e.1)
                .to_ascii_lowercase();
            if !ASSETS.contains(&extension.as_str()) && !to.ends_with("_redirects") {
                left(&from, "not an image, font, style or data file: not copied");
                continue;
            }
            let Some(path) = plain_file(&project.root, &from) else {
                continue;
            };
            let mut bytes = fs::read(path).map_err(|e| format!("{from}: {e}"))?;
            if let Ok(text) = std::str::from_utf8(&bytes) {
                let (mut clean, mut secrets) = classes::redact_text(text);
                if extension == "json"
                    && let Ok(mut data) = serde_json::from_str::<Value>(&clean)
                    && redact_json(&mut data)
                {
                    clean = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
                    secrets.push(0);
                }
                if !secrets.is_empty() {
                    left(&from, "a secret-looking value was not copied");
                    bytes = clean.into_bytes();
                }
            }
            out.write(&format!("public/{to}"), &bytes)?;
        }
    }
    Ok(())
}

/// The report's side of the route table the code was written from.
fn route_tally(
    src: &Sources<'_>,
    table: &routes::Table,
    stubbed: &BTreeMap<usize, String>,
    weak: &BTreeSet<usize>,
    items: &mut Vec<Item>,
) -> Tally {
    let mut tally = Tally::default();
    for found in &table.found {
        let f = &src.files[found.file];
        let (state, why) = if stubbed.contains_key(&found.file) {
            (
                State::LeftForYou,
                "the file of the route is not converted: the page is closed".to_owned(),
            )
        } else if let Some(why) = &found.closed {
            (State::LeftForYou, format!("the page is closed: {why}"))
        } else if weak.contains(&found.file) {
            (
                State::PleaseCheck,
                "its file uses a part that is not converted: a guard or page that needs it stays closed".to_owned(),
            )
        } else if found.guarded {
            (
                State::PleaseCheck,
                "a guarded page: try it signed in and signed out".to_owned(),
            )
        } else {
            (State::Converted, String::new())
        };
        add(&mut tally, state);
        if state != State::Converted {
            items.push(Item {
                kind: "route",
                name: format!("/{}", found.path),
                file: f.path.to_owned(),
                line: f.line(found.at),
                status: state,
                why,
            });
        }
    }
    tally
}

/// Converts the Angular app of `project` into `out`. `node` runs the template
/// helper. Nothing of the source is run.
pub fn convert(project: &Project, out: &Path, node: &Path) -> Result<Summary, String> {
    let found = crate::analyze(project, node).ok_or("no Angular app was found")?;
    if let Some(why) = found.no_templates {
        return Err(format!(
            "templates cannot be read, nothing was written: {why}"
        ));
    }
    let app = found.app;
    let out = output::open(&project.root, out)?;
    let (own, _) = crate::sources(project, &app);
    let texts: Vec<(&str, &str)> = own
        .iter()
        .filter_map(|p| detect::file(project, p))
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    let allocator = Allocator::default();
    let src = Sources::parse(&allocator, &texts);
    let all = classes::decorated(&src);
    let package: Value = detect::file(project, &format!("{}package.json", app.folder))
        .and_then(|f| serde_json::from_str(&f.text).ok())
        .unwrap_or_default();
    // Only an exact version from the registry may be asked for by the new app:
    // an install runs what it fetches.
    let mut versions = BTreeMap::new();
    let mut refused = Vec::new();
    for (name, asked) in package["dependencies"].as_object().into_iter().flatten() {
        let asked = asked.as_str().unwrap_or_default();
        let version = locked(project, &app, name).unwrap_or_else(|| asked.to_owned());
        // Ours are pinned by us, and Angular's own are never carried over.
        let ours = DEPENDENCIES.iter().any(|d| d.0 == name) || classes::angular_bound(name);
        if ours || (package_name(name) && registry_spec(asked) && exact_version(&version)) {
            versions.insert(name.clone(), version);
        } else {
            refused.push(name.clone());
        }
    }
    let packages: BTreeSet<String> = versions.keys().cloned().collect();
    let stubbed = classes::stubs(&src, &all, &packages);
    // A file that needs a stub is carried over, but may not work.
    let weak: BTreeSet<usize> = (0..src.files.len())
        .filter(|f| {
            classes::imported(&src, *f)
                .iter()
                .any(|i| stubbed.contains_key(i))
        })
        .collect();
    let settings = settings(project, &app);
    // Output paths are those of the app's own folder.
    let target = |path: &str| path.strip_prefix(&app.folder).unwrap_or(path).to_owned();
    let entry = settings.entry.trim_start_matches("./").to_owned();
    let root_folder = entry.rsplit_once('/').map_or("", |e| e.0).to_owned();
    let runtime = if root_folder.is_empty() {
        "ng".to_owned()
    } else {
        format!("{root_folder}/ng")
    };

    let mut items: Vec<Item> = refused
        .iter()
        .map(|name| Item {
            kind: "package",
            name: name.clone(),
            file: "package.json".into(),
            line: 0,
            status: State::LeftForYou,
            why: "it is not asked for by an exact registry version (a URL, file, git or range without a lock): left out".into(),
        })
        .collect();
    let mut request = found.request;
    let by_id: BTreeMap<String, &classes::Decorated<'_>> = all
        .iter()
        .map(|d| (format!("t:{}#{}", src.files[d.file].path, d.name), d))
        .collect();
    for d in &mut request.declarations {
        if let Some(own) = by_id.get(&d.id) {
            d.stubbed = stubbed.contains_key(&own.file);
            d.alias = format!("{}_", own.name);
        }
    }
    let mut css: BTreeMap<String, styles::Sheet> = BTreeMap::new();
    for (n, c) in request.components.iter_mut().enumerate() {
        let Some(d) = by_id.get(&c.id) else { continue };
        let sheet = styles::component(project, &src, d, &format!("c{n}"));
        c.scoped = !sheet.css.is_empty();
        css.insert(c.id.clone(), sheet);
    }
    request.emit = true;
    let reply = helper::read_templates(node, &request)?;
    let templates: BTreeMap<&str, &helper::Template> = reply
        .components
        .iter()
        .map(|t| (t.id.as_str(), t))
        .collect();

    let mut components = Tally::default();
    let mut nodes = Tally::default();
    let mut services = Tally::default();
    let mut views = BTreeMap::new();
    let mut tags = BTreeSet::from(["router-outlet".to_owned()]);
    let mut all_css = String::new();
    let mut built_in = false;
    for (id, d) in &by_id {
        let file = src.files[d.file].path;
        let line = src.files[d.file].line(d.class.span.start);
        let left = stubbed.get(&d.file).cloned();
        if d.kind == "Injectable" || d.kind == "Pipe" || d.kind == "Directive" {
            let kind = match d.kind {
                "Injectable" => "service",
                "Pipe" => "pipe",
                _ => "directive",
            };
            let (state, why) = match &left {
                Some(why) => (State::LeftForYou, why.clone()),
                None if weak.contains(&d.file) => (
                    State::PleaseCheck,
                    "it uses a part that is not converted".into(),
                ),
                None => (State::Converted, String::new()),
            };
            if kind == "service" {
                add(&mut services, state);
            }
            if state != State::Converted {
                items.push(Item {
                    kind,
                    name: d.name.to_owned(),
                    file: file.to_owned(),
                    line,
                    status: state,
                    why,
                });
            }
            continue;
        }
        if d.kind != "Component" {
            continue;
        }
        let template = templates.get(id.as_str());
        let template_path = d
            .meta
            .and_then(|m| prop(m, "templateUrl"))
            .and_then(text_of)
            .map(|url| styles::beside(file, &url));
        let written_in = template_path.as_deref().unwrap_or(file).to_owned();
        let mut state = State::Converted;
        let mut why = String::new();
        let mut view = classes::View {
            selector: d
                .meta
                .and_then(|m| prop(m, "selector"))
                .and_then(text_of)
                .unwrap_or_else(|| "ng-component".into()),
            ..Default::default()
        };
        let total = template.map_or(0, |t| t.total);
        // A template written in the class file counts its lines from itself.
        let above = d.meta.and_then(|m| prop(m, "template")).map_or(0, |t| {
            src.files[d.file].line(oxc_span::GetSpan::span(t).start) - 1
        });
        match (left, template.and_then(|t| t.react.as_ref())) {
            (Some(reason), _) => {
                state = State::LeftForYou;
                why = reason;
                nodes.left_for_you += total;
            }
            (None, None) => {
                state = State::LeftForYou;
                why = template.and_then(|t| t.errors.first()).map_or_else(
                    || "the template could not be read".into(),
                    |e| format!("template error, line {}: {}", e.line, e.message),
                );
                nodes.left_for_you += total;
            }
            (None, Some(react)) => {
                nodes.converted += react.counts.converted;
                nodes.please_check += react.counts.check;
                nodes.left_for_you += react.counts.left;
                built_in |= react.built_in;
                tags.extend(react.tags.iter().cloned());
                for note in &react.notes {
                    let status = if note.level == "left" {
                        State::LeftForYou
                    } else {
                        State::PleaseCheck
                    };
                    state = state.max(State::PleaseCheck);
                    items.push(Item {
                        kind: "template",
                        name: d.name.to_owned(),
                        file: written_in.clone(),
                        line: note.line + above,
                        status,
                        why: note.what.clone(),
                    });
                }
                if !react.notes.is_empty() {
                    why = "see the notes of its template".into();
                }
                let out_path = target(file);
                let base = out_path.trim_end_matches(".ts");
                let many = all
                    .iter()
                    .filter(|o| o.file == d.file && o.kind == "Component")
                    .count()
                    > 1;
                let module = if many {
                    format!("{base}.{}.view", d.name)
                } else {
                    format!("{base}.view")
                };
                let path = format!("{module}.tsx");
                let mut head = format!(
                    "// The template of {} ({written_in}).\n/* eslint-disable */\nimport {{ Fragment, type ReactNode }} from 'react';\n",
                    d.name
                );
                let from = |name: &str| classes::relative(&path, &format!("{runtime}/{name}"));
                head.push_str(&format!(
                    "import {{ Dir, Ng, NotConverted, type View }} from '{}';\nimport {{ RouterOutlet }} from '{}';\nimport {{ control }} from '{}';\nimport {{ builtIn }} from '{}';\n",
                    from("view"),
                    from("router"),
                    from("forms"),
                    from("pipes")
                ));
                for used in &react.used {
                    let Some(other) = by_id.get(used) else {
                        continue;
                    };
                    let there = target(src.files[other.file].path);
                    let there = classes::relative(&path, there.trim_end_matches(".ts"));
                    let default = src.files[other.file].default_name == Some(other.name);
                    head.push_str(&if default {
                        format!("import {}_ from '{there}';\n", other.name)
                    } else {
                        format!("import {{ {0} as {0}_ }} from '{there}';\n", other.name)
                    });
                }
                let (body, secrets) = classes::redact_text(&react.body);
                if !secrets.is_empty() {
                    items.push(secret(&written_in, 0));
                }
                let (locals, _) = classes::redact_text(&react.locals);
                let text = format!(
                    "{head}\nexport function view(c: any, ng: View, content: ReactNode[]): ReactNode {{\n{locals}\n  return (\n{body}\n  );\n}}\n"
                );
                out.write(&path, text.as_bytes())?;
                view.file = Some(format!(
                    "./{}",
                    module.rsplit('/').next().unwrap_or(&module)
                ));
            }
        }
        if let Some(sheet) = css.get(id.as_str()) {
            if !sheet.css.is_empty() {
                view.scope = Some(sheet.scope.clone());
                all_css.push_str(&format!("/* {} */\n{}\n", d.name, sheet.css));
            }
            for problem in &sheet.problems {
                state = state.max(State::PleaseCheck);
                items.push(Item {
                    kind: "style",
                    name: d.name.to_owned(),
                    file: file.to_owned(),
                    line,
                    status: State::LeftForYou,
                    why: problem.clone(),
                });
            }
        }
        if state == State::Converted && weak.contains(&d.file) {
            state = State::PleaseCheck;
            why = "it uses a part that is not converted".into();
        }
        add(&mut components, state);
        if state != State::Converted {
            items.push(Item {
                kind: "component",
                name: d.name.to_owned(),
                file: file.to_owned(),
                line,
                status: state,
                why,
            });
        }
        views.insert((d.file, d.name.to_owned()), view);
    }

    let table = routes::read(&src);
    let mut files = Tally::default();
    let mut extra = BTreeSet::new();
    for file in 0..src.files.len() {
        let path = src.files[file].path;
        let out_path = target(path);
        let text = if let Some(why) = stubbed.get(&file) {
            add(&mut files, State::LeftForYou);
            items.push(Item {
                kind: "file",
                name: out_path.clone(),
                file: path.to_owned(),
                line: 1,
                status: State::LeftForYou,
                why: why.clone(),
            });
            let back = classes::relative(&out_path, &runtime);
            if out_path == entry {
                format!(
                    "// NOT CONVERTED: the start of the app.\nimport '{back}/stub';\ndocument.body.textContent = 'Not converted yet: the start of the app (see REPORT.md)';\n"
                )
            } else {
                classes::stub(&src, file, why, &back)
            }
        } else {
            let closed = table.edits.get(&file).map_or(&[][..], Vec::as_slice);
            let carried = classes::carry(&src, file, &all, &views, closed, &out_path, &runtime);
            let state = if carried.secrets.is_empty() && !weak.contains(&file) {
                State::Converted
            } else {
                State::PleaseCheck
            };
            add(&mut files, state);
            items.extend(carried.secrets.iter().map(|line| secret(path, *line)));
            extra.extend(carried.bad_packages);
            carried.text
        };
        out.write(&out_path, text.as_bytes())?;
    }

    for (name, text) in RUNTIME {
        out.write(&format!("{runtime}/{name}"), text.as_bytes())?;
    }
    if built_in {
        items.push(Item {
            kind: "pipe",
            name: "built-in pipes".into(),
            file: format!("{runtime}/pipes.ts"),
            line: 0,
            status: State::PleaseCheck,
            why: "written for the en-US locale".into(),
        });
    }
    out.write(&format!("{runtime}/pipes.ts"), PIPES.as_bytes())?;
    let declared: String = tags
        .iter()
        .filter(|t| t.contains('-'))
        .map(|t| format!("      '{}': any;\n", t.replace(['\'', '\\'], "")))
        .collect();
    out.write(
        &format!("{runtime}/tags.d.ts"),
        format!("import 'react';\n\ndeclare module 'react' {{\n  namespace JSX {{\n    interface IntrinsicElements {{\n{declared}    }}\n  }}\n}}\n").as_bytes(),
    )?;

    // Styles of the app, then the page that loads them and the entry.
    let mut links = String::new();
    for style in &settings.styles {
        let found = plain_file(&project.root, &format!("{}{style}", app.folder))
            .filter(|_| style.ends_with(".css"))
            .and_then(|p| fs::read_to_string(p).ok());
        match found {
            Some(text) => {
                let (text, _) = classes::redact_text(&text);
                out.write(style, text.as_bytes())?;
                links.push_str(&format!(
                    "    <link rel=\"stylesheet\" href=\"/{style}\" />\n"
                ));
            }
            None => items.push(Item {
                kind: "style",
                name: style.clone(),
                file: "angular.json".into(),
                line: 0,
                status: State::LeftForYou,
                why: "the global style is missing or is not plain CSS".into(),
            }),
        }
    }
    if !all_css.is_empty() {
        let path = format!("{runtime}/components.css");
        out.write(&path, all_css.as_bytes())?;
        links.push_str(&format!(
            "    <link rel=\"stylesheet\" href=\"/{path}\" />\n"
        ));
    }
    let index = plain_file(&project.root, &format!("{}{}", app.folder, settings.index))
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_else(|| "<!doctype html>\n<html>\n  <head>\n    <meta charset=\"utf-8\" />\n  </head>\n  <body>\n  </body>\n</html>\n".into());
    let (mut index, _) = classes::redact_text(&index);
    let script = format!("    <script type=\"module\" src=\"/{entry}\"></script>\n");
    for (before, add) in [("</head>", &links), ("</body>", &script)] {
        match index.find(before) {
            Some(at) => index.insert_str(at, add),
            None => index.push_str(add),
        }
    }
    out.write("index.html", index.as_bytes())?;
    copy_assets(project, &app, &settings.assets, &out, &mut items)?;
    if settings.swaps {
        items.push(Item {
            kind: "environment",
            name: "fileReplacements".into(),
            file: "angular.json".into(),
            line: 0,
            status: State::LeftForYou,
            why: "files are not swapped per environment: the default file is used".into(),
        });
    }

    let mut dependencies: BTreeMap<String, String> = DEPENDENCIES
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    let mut own_lock = true;
    for name in extra
        .iter()
        .filter(|n| packages.contains(*n) && !classes::angular_bound(n))
    {
        let version = versions[name.as_str()].clone();
        if dependencies.get(name) != Some(&version) && !dependencies.contains_key(name) {
            own_lock = false;
            dependencies.insert(name.clone(), version);
        }
    }
    let dev: BTreeMap<&str, &str> = DEV.into_iter().collect();
    let manifest = serde_json::json!({
        "name": "converted-app",
        "private": true,
        "version": "0.0.0",
        "type": "module",
        "scripts": { "dev": "vite", "typecheck": "tsc --noEmit", "build": "tsc --noEmit && vite build" },
        "dependencies": dependencies,
        "devDependencies": dev,
    });
    let manifest = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    out.write("package.json", format!("{manifest}\n").as_bytes())?;
    if own_lock {
        out.write("package-lock.json", LOCK.as_bytes())?;
    } else {
        // One from an earlier run would no longer match.
        out.remove("package-lock.json");
    }
    out.write(
        "tsconfig.json",
        include_bytes!("../../template/tsconfig.json"),
    )?;
    out.write(
        "vite.config.ts",
        include_bytes!("../../template/vite.config.ts"),
    )?;
    out.write(".gitignore", b"node_modules/\ndist/\n")?;
    // No package runs a script of its own while it is installed.
    out.write(".npmrc", b"ignore-scripts=true\n")?;

    let routes = route_tally(&src, &table, &stubbed, &weak, &mut items);
    items.sort_by(|a, b| (b.status, &a.file, a.line).cmp(&(a.status, &b.file, b.line)));
    let summary = Summary {
        converter: CONVERTER,
        components,
        template_nodes: nodes,
        services,
        routes,
        files,
        items,
        not_checked: [
            "The tool did not run the type check or the build: run `npm ci --ignore-scripts` or `npm install --ignore-scripts`, then `npm run build`.",
            "Nothing was looked at on a screen, and behaviour was not compared with the Angular app.",
            "Templates are not type checked: in a view the component is `any`.",
        ],
    };
    let json = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    out.write(&format!("{TOOL}/report.json"), json.as_bytes())?;
    out.write(REPORT_MD, markdown(&summary).as_bytes())?;
    progress(&out, &summary)?;
    out.finish()?;
    Ok(summary)
}

fn secret(file: &str, line: u32) -> Item {
    Item {
        kind: "secret",
        name: "a value in the source".into(),
        file: file.to_owned(),
        line,
        status: State::LeftForYou,
        why: "it looks like a key, token or password and was not copied".into(),
    }
}

/// Text from the source as one plain cell.
fn cell(text: &str) -> String {
    conv_core::progress::printable(text, 300).replace(['|', '<', '>', '`'], " ")
}

fn markdown(s: &Summary) -> String {
    let mut out = String::from(
        "# Angular to React: what was converted\n\n| | Converted | Please check | Left for you | All |\n|---|---|---|---|---|\n",
    );
    for (name, t) in s.tallies() {
        out.push_str(&format!(
            "| {name} | {} | {} | {} | {} |\n",
            t.converted,
            t.please_check,
            t.left_for_you,
            t.total()
        ));
    }
    out.push_str(
        "\n## Before you serve it\n\n\
         - The pages carry no content security policy: have your host send one, for example `default-src 'self'; connect-src 'self' <your API>; object-src 'none'; frame-ancestors 'none'`.\n\
         - Templates were read by a Node helper that has no network code. Its permission model blocks the network from Node 25 only, not on Node 22 or 24.\n\
         - Files of an earlier run that are no longer made stay in the folder.\n",
    );
    out.push_str("\n## Not checked\n\n");
    for line in s.not_checked {
        out.push_str(&format!("- {line}\n"));
    }
    for (state, title) in [
        (State::LeftForYou, "Left for you"),
        (State::PleaseCheck, "Please check"),
    ] {
        out.push_str(&format!(
            "\n## {title}\n\n| Kind | Name | File | Line | Why |\n|---|---|---|---|---|\n"
        ));
        for i in s.items.iter().filter(|i| i.status == state) {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                i.kind,
                cell(&i.name),
                cell(&i.file),
                i.line,
                cell(&i.why)
            ));
        }
    }
    out
}

/// One finished run, for `status`.
fn progress(out: &output::Out, s: &Summary) -> Result<(), String> {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let event = conv_core::progress::Event {
        schema: 1,
        run: format!("{at}"),
        at,
        state: conv_core::progress::FINISHED.into(),
        stage: "report".into(),
        language: "angular".into(),
        counts: BTreeMap::from([
            ("converted".to_owned(), s.components.converted as u64),
            ("needs_review".to_owned(), s.components.please_check as u64),
            ("manual".to_owned(), s.components.left_for_you as u64),
        ]),
        ..Default::default()
    };
    let line = serde_json::to_string(&event).map_err(|e| e.to_string())?;
    out.write(
        &format!("{TOOL}/progress.jsonl"),
        format!("{line}\n").as_bytes(),
    )
}
