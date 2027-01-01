//! What is not C# code: project files, their packages and references, and the
//! names of the configuration keys. No setting value is read into the graph.

use std::collections::BTreeMap;

use conv_core::graph::{Builder, Certainty, EdgeKind, Node as GraphNode, NodeKind};
use conv_core::model::{FileIndex, Project, SourceFile};

use super::LANGUAGE;
use crate::csharp::{appsettings, detect};

/// Keys taken from one settings file.
const MAX_KEYS: usize = 2_000;

/// The value of `Name="..."` in the inside of a tag.
pub(in crate::csharp) fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once(name) {
        let whole = before.ends_with(char::is_whitespace);
        let after = after.trim_start().strip_prefix('=').map(str::trim_start);
        if whole && let Some(value) = after.and_then(|a| a.strip_prefix('"')) {
            return value.split_once('"').map(|(v, _)| v);
        }
        rest = &rest[before.len() + name.len()..];
    }
    None
}

/// The inside of every `<Name ...>`.
pub(in crate::csharp) fn tags<'t>(xml: &'t str, name: &str) -> Vec<&'t str> {
    let open = format!("<{name}");
    xml.split(&open)
        .skip(1)
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .filter_map(|rest| rest.split_once('>').map(|(tag, _)| tag))
        .collect()
}

/// `a/b` + `../c/d.csproj` from the folder of `from`.
fn beside(from: &str, include: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in include.split(['/', '\\']) {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The nearest project file at or above the folder of `path`.
fn owner(projects: &BTreeMap<&str, String>, path: &str) -> Option<String> {
    let mut at = folder(path);
    loop {
        if let Some(id) = projects.get(at) {
            return Some(id.clone());
        }
        if at.is_empty() {
            return None;
        }
        at = folder(at);
    }
}

pub(super) fn read(project: &Project, files: &[FileIndex], graph: &mut Builder) {
    let mut manifests: Vec<&SourceFile> = project.files.iter().collect();
    manifests.sort_by(|a, b| a.path.cmp(&b.path));
    let under = |f: &SourceFile| !f.path.split('/').any(|p| p == "bin" || p == "obj");
    let mut central = BTreeMap::new();
    for file in manifests.iter().filter(|f| under(f)) {
        if file.path.ends_with("Directory.Packages.props") {
            for tag in tags(&file.text, "PackageVersion") {
                if let (Some(name), Some(version)) =
                    (attribute(tag, "Include"), attribute(tag, "Version"))
                {
                    central.insert(name.to_owned(), version.to_owned());
                }
            }
        }
    }
    let csproj: Vec<&SourceFile> = manifests
        .iter()
        .copied()
        .filter(|f| under(f) && detect::extension(&f.path) == "csproj")
        .collect();
    // Only projects that hold analysed sources: test projects are left out.
    let mut projects: BTreeMap<&str, String> = BTreeMap::new();
    for file in &csproj {
        projects.insert(folder(&file.path), format!("proj:{}", file.path));
    }
    let used: BTreeMap<String, ()> = files
        .iter()
        .filter_map(|f| owner(&projects, &f.path))
        .map(|id| (id, ()))
        .collect();
    for file in &csproj {
        let id = format!("proj:{}", file.path);
        if !used.contains_key(&id) {
            continue;
        }
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        let name = name.rsplit_once('.').map_or(name, |(n, _)| n);
        graph.node(GraphNode::new(id.clone(), NodeKind::Project, name, LANGUAGE).at(&file.path, 1));
        for tag in tags(&file.text, "PackageReference") {
            let Some(package) = attribute(tag, "Include") else {
                continue;
            };
            let mut node = GraphNode::new(
                format!("pkg:{package}"),
                NodeKind::Package,
                package,
                LANGUAGE,
            );
            let version = attribute(tag, "Version")
                .map(str::to_owned)
                .or_else(|| central.get(package).cloned());
            if let Some(version) = version {
                node = node.fact("version", version);
            }
            let to = graph.node(node);
            graph.edge(&id, &to, EdgeKind::Uses, Certainty::Exact, None);
        }
        for tag in tags(&file.text, "ProjectReference") {
            if let Some(include) = attribute(tag, "Include") {
                let to = format!("proj:{}", beside(&file.path, include));
                graph.edge(&id, &to, EdgeKind::Imports, Certainty::Exact, None);
            }
        }
    }
    for file in files {
        if let Some(project) = owner(&projects, &file.path) {
            let to = format!("file:{}", file.path);
            graph.edge(&project, &to, EdgeKind::Contains, Certainty::Exact, None);
        }
    }
    for file in manifests
        .iter()
        .filter(|f| under(f) && appsettings::is_settings_file(&f.path))
    {
        let from = owner(&projects, &file.path).filter(|p| used.contains_key(p));
        // Test projects keep their own settings; theirs are left out.
        if from.is_none() && owner(&projects, &file.path).is_some() {
            continue;
        }
        keys(file, from.as_deref(), graph);
    }
}

fn keys(file: &SourceFile, project: Option<&str>, graph: &mut Builder) {
    let Some(settings) = appsettings::parse(&file.text) else {
        let id = graph.node(
            GraphNode::new(
                format!("u:settings:{}", file.path),
                NodeKind::Unknown,
                "settings",
                LANGUAGE,
            )
            .at(&file.path, 1)
            .fact("reason", "not JSON as .NET reads it: its keys are not read"),
        );
        if let Some(project) = project {
            graph.edge(project, &id, EdgeKind::Uses, Certainty::Unknown, None);
        }
        return;
    };
    for (key, _) in settings.0.iter().take(MAX_KEYS) {
        let node = GraphNode::new(
            format!("cfg:{key}"),
            NodeKind::ConfigKey,
            key.as_str(),
            LANGUAGE,
        );
        let id = graph.node(node);
        if let Some(project) = project {
            graph.edge(project, &id, EdgeKind::Uses, Certainty::Exact, None);
        }
    }
}
