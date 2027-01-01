//! What the whole project says about who may call its routes (rule book 2.13):
//! every source and project file, and what the scan did not read. Anything not
//! read or not understood closes all routes, and the reason names it.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Project, Skipped, SourceFile};
use tree_sitter::Node;

use super::detect::{self, Projects, extension};
use super::{index, lexical, msbuild, syntax};
use crate::rustgen::entry_point;

/// Assembly attributes that only describe the build.
const ASSEMBLY: &[&str] = &[
    "AssemblyCompany",
    "AssemblyConfiguration",
    "AssemblyDescription",
    "AssemblyFileVersion",
    "AssemblyInformationalVersion",
    "AssemblyMetadata",
    "AssemblyProduct",
    "AssemblyTitle",
    "AssemblyVersion",
    "CLSCompliant",
    "ComVisible",
    "InternalsVisibleTo",
];
/// Project properties that cannot add a guard or change what is compiled.
/// Compared without case, as MSBuild does.
const PROPERTIES: &[&str] = &[
    "analysislevel",
    "analysismode",
    "assemblyname",
    "assemblyversion",
    "authors",
    "checkforoverflowunderflow",
    "codeanalysistreatwarningsaserrors",
    "company",
    "copyright",
    "description",
    "disableimplicitnugetfallbackfolder",
    "enablerequestdelegategenerator",
    "enforcecodestyleinbuild",
    "erroronduplicatepublishoutputfiles",
    "fileversion",
    "generatedocumentationfile",
    "implicitusings",
    "informationalversion",
    "invariantglobalization",
    "ispackable",
    "istestproject",
    "langversion",
    "libsassoutputstyle",
    "managepackageversionscentrally",
    "nowarn",
    "nullable",
    "outputtype",
    "product",
    "publishaot",
    "restorepackageswithlockfile",
    "rootnamespace",
    "satelliteresourcelanguages",
    "servergarbagecollection",
    "targetframework",
    "targetframeworks",
    "tieredpgo",
    "treatwarningsaserrors",
    "usersecretsid",
    "version",
    "warningsaserrors",
    "warningsnotaserrors",
];
/// Packages that act only when `Program.cs` calls them, which the guard reads:
/// an exact id, or a prefix that ends with `.`.
const PACKAGES: &[&str] = &[
    "automapper",
    "automapper.",
    "dapper",
    "fluentvalidation",
    "fluentvalidation.",
    "mediator.",
    "mediatr",
    "microsoft.",
    "newtonsoft.json",
    "npgsql",
    "npgsql.",
    "nswag.",
    "polly",
    "polly.",
    "riok.mapperly",
    "serilog",
    "serilog.",
    "sqlitepclraw.",
    "swashbuckle.aspnetcore",
    "swashbuckle.aspnetcore.",
    "system.",
];
/// What a restore sets in `obj/*.nuget.g.props`, besides `Pkg...` paths.
const RESTORED: &[&str] = &[
    "nugetpackagefolders",
    "nugetpackageroot",
    "nugetprojectstyle",
    "nugettoolversion",
    "projectassetsfile",
    "restoresuccess",
    "restoretool",
];
const NUGET_ORG: &str = "https://api.nuget.org/v3/index.json";
/// Items that neither compile nor guard.
const ITEMS: &[&str] = &[
    "content",
    "embeddedresource",
    "folder",
    "internalsvisibleto",
    "none",
    "supportedplatform",
    "watch",
];
const METADATA: &[&str] = &[
    "copytooutputdirectory",
    "excludeassets",
    "includeassets",
    "privateassets",
    "version",
];

/// Why no route may open, if anything says so, and the files read above the
/// source folder.
pub(super) struct Judged {
    pub(super) closed: Option<String>,
    pub(super) outside: Vec<String>,
}

pub(super) fn judge(project: &Project) -> Judged {
    let mut outside = Vec::new();
    let left = tests_apart(project);
    let closed = not_read(&project.skipped)
        .or_else(|| layout(project, &mut outside))
        .or_else(|| {
            let read = |f: &&SourceFile| !left.contains_key(&f.path);
            project.files.iter().filter(read).find_map(source)
        })
        // A host that is refused there and answered here would open.
        .or_else(|| super::appsettings::allowed_hosts(project).err());
    Judged { closed, outside }
}

// ---- test projects ----

/// What names a test SDK. A name such as `LabTests` or a test library alone
/// does not.
const TEST_SDK: &str = "microsoft.net.test.sdk";

/// The source files the gate does not read, each with its test project. A test
/// project is left out only when nothing of it can reach the app: it says
/// itself that it is one, no other kind of project refers to it, no project
/// lies with it or around it, no build file links source or names it, and its
/// own project file holds nothing unknown. Anything unsure keeps it in.
pub(super) fn tests_apart(project: &Project) -> BTreeMap<String, String> {
    let build: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| {
            matches!(
                extension(&f.path).as_str(),
                "csproj" | "props" | "targets" | "rsp" | "user" | "shproj" | "projitems"
            )
        })
        .collect();
    // Source that travels between folders, in any build file, or a build file
    // that was not read.
    let shared = build.iter().any(|f| {
        let text = f.text.to_ascii_lowercase();
        matches!(extension(&f.path).as_str(), "shproj" | "projitems")
            || ["<compile", "<import", "link=", "<link>"]
                .iter()
                .any(|mark| text.contains(mark))
    });
    let unread = not_read(&project.skipped).is_some();
    if shared || unread {
        return BTreeMap::new();
    }
    let mut projects: Projects<'_> = Default::default();
    for file in build.iter().filter(|f| extension(&f.path) == "csproj") {
        projects
            .entry(detect::folder(&file.path))
            .or_default()
            .push(detect::read_project(file));
    }
    let all: Vec<_> = projects.values().flatten().collect();
    let apart = |one: &detect::CsProj<'_>| {
        let folder = detect::folder(one.path);
        let text = build.iter().find(|f| f.path == one.path);
        let own = text.is_some_and(|f| says_test(&f.text) && plain_test(&f.text));
        let alone = projects.get(folder).is_some_and(|p| p.len() == 1);
        let clear = all.iter().all(|other| {
            let at = detect::folder(other.path);
            other.test || !(at == folder || at.is_empty() || under(folder, at) || under(at, folder))
        });
        let referred = all.iter().any(|p| {
            !p.test
                && p.references
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(one.path))
        });
        let name = one.path.rsplit('/').next().unwrap_or(one.path);
        let leaf = folder.rsplit('/').next().unwrap_or(folder);
        let marks = [
            name.to_ascii_lowercase(),
            format!("{}/", leaf.to_ascii_lowercase()),
            format!("{}\\", leaf.to_ascii_lowercase()),
        ];
        let named = build.iter().any(|f| {
            !under(detect::folder(&f.path), folder)
                && detect::folder(&f.path) != folder
                && marks
                    .iter()
                    .any(|m| f.text.to_ascii_lowercase().contains(m))
        });
        !folder.is_empty() && own && alone && clear && !referred && !named
    };
    let left: Vec<&str> = all
        .iter()
        .filter(|p| p.test && apart(p))
        .map(|p| p.path)
        .collect();
    project
        .files
        .iter()
        .filter(|f| extension(&f.path) == "cs")
        .filter_map(|f| {
            let owner = detect::owner(&projects, &f.path)?;
            left.contains(&owner.path)
                .then(|| (f.path.clone(), owner.path.to_owned()))
        })
        .collect()
}

/// A test SDK among its own references, or `IsTestProject`, with no condition.
fn says_test(text: &str) -> bool {
    let Some(root) = xml(text) else { return false };
    let sdk = root.attribute("Sdk");
    sdk.is_some_and(|s| s.eq_ignore_ascii_case("MSTest.Sdk"))
        || root.children.iter().any(|group| {
            group.attribute("Condition").is_none()
                && group.children.iter().any(|e| {
                    e.attribute("Condition").is_none()
                        && match group.name.as_str() {
                            "ItemGroup" => {
                                e.name == "PackageReference"
                                    && e.attribute("Include")
                                        .is_some_and(|i| i.eq_ignore_ascii_case(TEST_SDK))
                            }
                            "PropertyGroup" => {
                                e.name.eq_ignore_ascii_case("IsTestProject")
                                    && e.text.eq_ignore_ascii_case("true")
                            }
                            _ => false,
                        }
                })
        })
}

/// Nothing but known properties, packages, plain references and inert items:
/// no target, no import, no source from elsewhere.
fn plain_test(text: &str) -> bool {
    let Some(root) = xml(text) else { return false };
    root.name == "Project"
        && matches!(
            root.attribute("Sdk"),
            Some("Microsoft.NET.Sdk" | "MSTest.Sdk")
        )
        && root.children.iter().all(|group| {
            matches!(group.name.as_str(), "PropertyGroup" | "ItemGroup")
                && group.children.iter().all(|entry| {
                    let name = entry.name.to_ascii_lowercase();
                    match group.name.as_str() {
                        "PropertyGroup" => {
                            PROPERTIES.contains(&name.as_str()) && entry.children.is_empty()
                        }
                        "ItemGroup" => match name.as_str() {
                            "packagereference" | "using" | "frameworkreference" => true,
                            "projectreference" => {
                                entry.only(&["Include"]) && entry.children.is_empty()
                            }
                            _ => ITEMS.contains(&name.as_str()),
                        },
                        _ => false,
                    }
                })
        })
}

/// Files the build would read and this tool did not.
fn not_read(skipped: &[Skipped]) -> Option<String> {
    skipped.iter().find_map(|s| {
        let lost = if let Some(folder) = s.path.strip_suffix('/') {
            // Build output is judged with the projects, in `strays`.
            let output = s.reason.starts_with(Skipped::BUILD_OUTPUT)
                || s.reason.starts_with(Skipped::VERSION_CONTROL)
                || s.reason.starts_with(Skipped::TOOL_FOLDER);
            let unknown = s.reason.starts_with("cannot read");
            let dotted = folder.rsplit('/').next().unwrap_or("").starts_with('.');
            !output && !dotted && (unknown || s.reason.contains(".cs file"))
        } else {
            let extension = extension(&s.path);
            let name = s.path.rsplit('/').next().unwrap_or(&s.path);
            matches!(
                extension.as_str(),
                "cs" | "csproj" | "props" | "targets" | "rsp" | "user"
            ) || name.eq_ignore_ascii_case("nuget.config")
                || super::appsettings::is_settings_file(&s.path)
                || s.path.ends_with('?')
                // It may be a folder of source, whatever its name says.
                || s.reason.starts_with("symbolic link")
        };
        lost.then(|| format!("{} is not read ({})", s.path, s.reason))
    })
}

/// Sources in a `bin` or `obj` folder that a project compiles: a project leaves
/// out only its own two.
fn strays(skipped: &[Skipped], compiled: &[&str]) -> Option<String> {
    skipped.iter().find_map(|s| {
        let folder = s.path.strip_suffix('/')?;
        let parent = detect::folder(folder);
        let lost = s.reason.starts_with(Skipped::BUILD_OUTPUT)
            && s.reason.contains(".cs file")
            && compiled.iter().any(|dir| under(parent, dir));
        lost.then(|| format!("{} is not read ({})", s.path, s.reason))
    })
}

/// Whether the folder lies strictly below `dir`.
fn under(folder: &str, dir: &str) -> bool {
    if dir.is_empty() {
        !folder.is_empty()
    } else {
        folder
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

// ---- project files ----

struct Element {
    name: String,
    /// The text before the first child or the end.
    text: String,
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
}

impl Element {
    /// By name without case.
    fn attribute(&self, wanted: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.as_str())
    }

    fn only(&self, allowed: &[&str]) -> bool {
        self.attributes
            .iter()
            .all(|(name, _)| allowed.iter().any(|a| name.eq_ignore_ascii_case(a)))
    }
}

/// The root element of a plain XML file; `None` for anything this reader does
/// not know, such as a DOCTYPE or CDATA.
fn xml(text: &str) -> Option<Element> {
    let mut rest = text.trim_start_matches('\u{feff}');
    let mut open: Vec<Element> = Vec::new();
    let mut root = None;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            rest = after.split_once("-->")?.1;
        } else if let Some(after) = rest.strip_prefix("?xml ") {
            rest = after.split_once("?>")?.1;
        } else if let Some(after) = rest.strip_prefix('/') {
            let (name, after) = after.split_once('>')?;
            let done = open.pop().filter(|e| e.name == name.trim_end())?;
            rest = after;
            match open.last_mut() {
                Some(parent) => parent.children.push(done),
                None => root = Some(done),
            }
        } else {
            // A second root is not XML.
            if root.is_some() || open.len() > 16 {
                return None;
            }
            let (element, closed, after) = tag(rest)?;
            rest = after;
            if !closed {
                let mut element = element;
                element.text = after.split('<').next().unwrap_or("").trim().to_owned();
                open.push(element);
            } else {
                match open.last_mut() {
                    Some(parent) => parent.children.push(element),
                    None => root = Some(element),
                }
            }
        }
    }
    root.filter(|_| open.is_empty())
}

/// `name a="1">` or `name/>`: the element, whether it is closed, and the rest.
fn tag(text: &str) -> Option<(Element, bool, &str)> {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ':');
    let end = text.find(|c| !word(c))?;
    let mut element = Element {
        name: text[..end].to_owned(),
        text: String::new(),
        attributes: Vec::new(),
        children: Vec::new(),
    };
    if element.name.is_empty() {
        return None;
    }
    let mut rest = &text[end..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return Some((element, true, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Some((element, false, after));
        }
        let end = rest.find(|c| !word(c))?;
        let name = rest[..end].to_owned();
        let after = rest[end..].trim_start().strip_prefix('=')?.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, after) = after[1..].split_once(quote)?;
        let twice = element.attribute(&name).is_some();
        if name.is_empty() || value.contains('<') || twice {
            return None;
        }
        element.attributes.push((name, value.to_owned()));
        rest = after;
    }
}

/// A reference to FastEndpoints with no version of its own takes the one of a
/// `PackageVersion`: without one, which version is built is not known.
pub(super) fn unpinned<'a>(texts: impl Iterator<Item = &'a str>) -> Option<String> {
    let (mut without, mut pinned) = (false, false);
    for root in texts
        .filter(|t| t.contains("FastEndpoints"))
        .filter_map(xml)
    {
        for entry in root.children.iter().flat_map(|g| &g.children) {
            let named = entry
                .attribute("Include")
                .or_else(|| entry.attribute("Update"));
            if !named.is_some_and(|n| n.eq_ignore_ascii_case("FastEndpoints")) {
                continue;
            }
            match entry.name.as_str() {
                "PackageReference" => without |= entry.attribute("Version").is_none(),
                "PackageVersion" => pinned |= entry.attribute("Version") == Some("9.0.0"),
                _ => {}
            }
        }
    }
    (without && !pinned).then(|| "the version of FastEndpoints is not written".to_owned())
}

/// What a project, props or targets file holds beyond the harmless.
fn not_understood(text: &str, project_file: bool) -> Option<String> {
    let Some(root) = xml(text) else {
        return Some("it is not plain XML".into());
    };
    let sdk = root.attribute("Sdk");
    if root.name != "Project"
        || !root.only(&["Sdk", "xmlns", "ToolsVersion", "DefaultTargets"])
        || !matches!(
            sdk,
            None | Some("Microsoft.NET.Sdk" | "Microsoft.NET.Sdk.Web")
        )
    {
        return Some("its root element or SDK is not known".into());
    }
    for group in &root.children {
        let plain = group.only(&["Condition", "Label"]);
        for entry in &group.children {
            let name = entry.name.to_ascii_lowercase();
            let fine = plain
                && match group.name.as_str() {
                    "PropertyGroup" => {
                        PROPERTIES.contains(&name.as_str())
                            && entry.only(&["Condition", "Label"])
                            && entry.children.is_empty()
                    }
                    "ItemGroup" => item(entry, &name, project_file),
                    _ => false,
                };
            if !fine {
                let named = entry.attribute("Include").unwrap_or("");
                return Some(format!("<{} {named}> is not understood", entry.name));
            }
        }
        if !matches!(group.name.as_str(), "PropertyGroup" | "ItemGroup") {
            return Some(format!("<{}> is not understood", group.name));
        }
    }
    None
}

/// Whether MSBuild may read the value as something else than it says: a list,
/// an escape, a property, an item or a pattern.
fn expands(value: &str) -> bool {
    value.contains([';', '%', '&', '*', '?']) || value.contains("$(") || value.contains("@(")
}

fn item(entry: &Element, name: &str, project_file: bool) -> bool {
    // FastEndpoints is judged at one version (rule 2.15b); another one closes.
    if super::rules::endpoints_open()
        && entry
            .attribute("Include")
            .or_else(|| entry.attribute("Update"))
            .is_some_and(|i| i.eq_ignore_ascii_case("FastEndpoints"))
    {
        return matches!(entry.attribute("Version"), None | Some("9.0.0"))
            && entry.only(&["Include", "Update", "Version"])
            && entry.children.is_empty();
    }
    let include = entry.attribute("Include");
    let inert = ITEMS.contains(&name);
    let written = ["Include", "Update", "Remove"]
        .iter()
        .filter_map(|a| entry.attribute(a));
    // A `..\` path of a reference is plain; `*` and the like are not.
    if !inert && written.into_iter().any(expands) {
        return false;
    }
    let plain_children = entry.children.iter().all(|c| {
        METADATA.contains(&c.name.to_ascii_lowercase().as_str())
            && c.attributes.is_empty()
            && c.children.is_empty()
    });
    match name {
        // A version adds no package. Every way to add one to the app (a
        // reference in a project or shared file, a global reference, a restore
        // import) is read by itself and closes on a package it does not know;
        // the property that lets a version reach a package of a package is not
        // a known one.
        "packageversion"
            if plain_children
                && entry.children.is_empty()
                && entry.only(&["Include", "Version", "Condition", "Label"])
                && include.is_some() =>
        {
            true
        }
        "packagereference" | "packageversion" | "globalpackagereference" => {
            let id = include.or_else(|| entry.attribute("Update"));
            let id = id.unwrap_or("").to_ascii_lowercase();
            plain_children && known_package(&id)
        }
        // Followed only from a project file.
        "projectreference" => {
            project_file
                && entry.only(&["Include", "Condition", "Label"])
                && entry.children.is_empty()
        }
        "frameworkreference" => include == Some("Microsoft.AspNetCore.App"),
        // A plain namespace only: an alias or `static` gives names a new
        // meaning.
        "using" => entry.only(&["Include", "Remove"]) && entry.children.is_empty(),
        "assemblyattribute" => include.is_some_and(|written| {
            let last = written.rsplit('.').next().unwrap_or("");
            ASSEMBLY.contains(&last.strip_suffix("Attribute").unwrap_or(last))
        }),
        _ => ITEMS.contains(&name),
    }
}

/// `id` in lower case.
fn known_package(id: &str) -> bool {
    PACKAGES.iter().any(|p| {
        if p.ends_with('.') {
            id.starts_with(p)
        } else {
            id == *p
        }
    })
}

/// What a restore wrote into `obj/<project>.nuget.g.props` or `.targets`,
/// beyond what it always writes.
fn not_restored(text: &str) -> Option<String> {
    let unknown = || Some("it is not what a restore writes".to_owned());
    let Some(root) = xml(text) else {
        return Some("it is not plain XML".into());
    };
    if root.name != "Project" || !root.only(&["ToolsVersion", "xmlns"]) {
        return unknown();
    }
    let imported = |entry: &Element| {
        let path = entry
            .attribute("Project")
            .and_then(|p| p.strip_prefix("$(NuGetPackageRoot)"));
        entry.name == "Import"
            && entry.only(&["Project", "Condition"])
            && entry.children.is_empty()
            && path.is_some_and(|path| {
                let id = path.split('/').next().unwrap_or("").to_ascii_lowercase();
                !expands(path) && !path.contains("..") && known_package(&id)
            })
    };
    let fine = root.children.iter().all(|group| {
        group.only(&["Condition"])
            && group
                .children
                .iter()
                .all(|entry| match group.name.as_str() {
                    "PropertyGroup" => {
                        let name = entry.name.to_ascii_lowercase();
                        // A package root elsewhere makes every import another file.
                        let root =
                            name != "nugetpackageroot" || entry.text.starts_with("$(UserProfile)");
                        root && entry.children.is_empty()
                            && (RESTORED.contains(&name.as_str()) || name.starts_with("pkg"))
                    }
                    "ItemGroup" => entry.name == "SourceRoot" && entry.children.is_empty(),
                    "ImportGroup" => imported(entry),
                    _ => false,
                })
    });
    if fine { None } else { unknown() }
}

/// What a `nuget.config` holds beyond the public package source: another source
/// can give any code under a known id.
fn other_source(text: &str) -> Option<String> {
    let why = || Some("it names a package source that is not nuget.org".to_owned());
    let Some(root) = xml(text) else {
        return Some("it is not plain XML".into());
    };
    let fine = root.name == "configuration"
        && root
            .children
            .iter()
            .all(|section| match section.name.as_str() {
                "packageSources" => section.children.iter().all(|e| match e.name.as_str() {
                    "clear" => true,
                    "add" => e.attribute("value") == Some(NUGET_ORG),
                    _ => false,
                }),
                "packageSourceMapping" => section.children.iter().all(maps_nuget_org),
                _ => false,
            });
    if fine { None } else { why() }
}

/// A mapping of package names to the key `nuget.org`, or `clear`. It adds no
/// source; where that key leads is what `packageSources` says, judged above.
fn maps_nuget_org(entry: &Element) -> bool {
    match entry.name.as_str() {
        "clear" => entry.attributes.is_empty() && entry.children.is_empty(),
        "packageSource" => {
            entry.only(&["key"])
                && entry.attribute("key") == Some("nuget.org")
                && entry
                    .children
                    .iter()
                    .all(|p| p.name == "package" && p.only(&["pattern"]) && p.children.is_empty())
        }
        _ => false,
    }
}

// ---- projects and entry points ----

/// One web project with one entry point, every file of it understood.
fn layout(project: &Project, outside: &mut Vec<String>) -> Option<String> {
    // Every file that was read: the scan already left out the `bin` and `obj`
    // folders beside a project file.
    let files: Vec<&SourceFile> = project.files.iter().collect();
    let mut projects: Projects<'_> = Default::default();
    for file in files.iter().filter(|f| extension(&f.path) == "csproj") {
        let read = detect::read_project(file);
        projects
            .entry(detect::folder(&file.path))
            .or_default()
            .push(read);
    }
    for shared in projects.values_mut() {
        shared.sort_by_key(|p| (p.test, p.web.is_none()));
    }
    let all: Vec<_> = projects.values().flatten().collect();
    let text = |path: &str| files.iter().find(|f| f.path == path).map(|f| &*f.text);
    let apps: Vec<&str> = all
        .iter()
        .filter(|p| !p.test && p.web.is_some())
        .filter(|p| {
            p.executable || text(p.path).is_some_and(|t| t.contains("Microsoft.NET.Sdk.Web"))
        })
        .map(|p| p.path)
        .collect();
    let app = match apps.as_slice() {
        [one] => *one,
        [] => return Some("no web project file was read".into()),
        many => return Some(format!("several web projects: {}", many.join(", "))),
    };
    // The web project and what it refers to.
    let mut compiled = BTreeSet::from([app]);
    let mut work = vec![app];
    while let Some(from) = work.pop() {
        let references = all.iter().filter(|p| p.path == from);
        for target in references.flat_map(|p| &p.references) {
            let Some(found) = all.iter().find(|p| p.path == target && !p.test) else {
                return Some(format!("{from} refers to {target}, which was not read"));
            };
            if compiled.insert(found.path) {
                work.push(found.path);
            }
        }
    }
    let tool = |p: &detect::CsProj<'_>| p.executable && p.web.is_none();
    if let Some(other) = all
        .iter()
        .find(|p| !p.test && !tool(p) && !compiled.contains(p.path))
    {
        return Some(format!("{} is not referenced by {app}", other.path));
    }
    for file in &files {
        let kind = extension(&file.path);
        let lower = file.path.to_ascii_lowercase();
        let name = lower.rsplit('/').next().unwrap_or(&lower);
        let why = match kind.as_str() {
            "rsp" => Some("a response file is not read".to_owned()),
            "cshtml" | "razor" => Some("the build compiles it and it is not read".to_owned()),
            "csproj" if compiled.contains(file.path.as_str()) => not_understood(&file.text, true),
            "props" | "targets" => not_understood(&file.text, false),
            "user" if lower.ends_with("proj.user") || lower.contains("directory.") => {
                not_understood(&file.text, false)
            }
            "config" if name == "nuget.config" => other_source(&file.text),
            _ => None,
        };
        if let Some(why) = why {
            return Some(format!("{}: {why}", file.path));
        }
    }
    let dirs: Vec<&str> = compiled.iter().map(|p| detect::folder(p)).collect();
    let built: Vec<_> = all
        .iter()
        .copied()
        .filter(|p| compiled.contains(p.path))
        .collect();
    let unpinned = super::rules::endpoints_open()
        .then(|| unpinned(files.iter().map(|f| f.text.as_str())))
        .flatten();
    unpinned
        .or_else(|| strays(&project.skipped, &dirs))
        .or_else(|| beyond(project, &dirs, &built, outside))
        .or_else(|| entries(project, &projects, &compiled))
}

/// What the build reads that is no source file: above the source folder, and
/// under `obj`.
fn beyond(
    project: &Project,
    dirs: &[&str],
    built: &[&detect::CsProj<'_>],
    outside: &mut Vec<String>,
) -> Option<String> {
    let found = msbuild::above(project, dirs)
        .into_iter()
        .chain(msbuild::under_obj(project, built));
    let mut closed = None;
    // Every file is named, also after the first that closes.
    for file in found {
        if file.above {
            outside.push(file.path.clone());
        }
        let lower = file.path.to_ascii_lowercase();
        let why = match &file.text {
            Err(why) => Some(why.clone()),
            Ok(_) if lower.ends_with(".rsp") => Some("a response file is not read".to_owned()),
            Ok(text) if lower.ends_with("nuget.config") => other_source(text),
            Ok(text) if !file.above && lower.contains(".nuget.g.") => not_restored(text),
            Ok(text) => not_understood(text, false),
        };
        closed = closed.or_else(|| why.map(|why| format!("{}: {why}", file.path)));
    }
    closed
}

fn entries(
    project: &Project,
    projects: &Projects<'_>,
    compiled: &BTreeSet<&str>,
) -> Option<String> {
    let found = detect::detect(project);
    let mut sources = found.as_ref().map_or_else(Vec::new, |d| d.sources.clone());
    // Left out as in no project: what it is cannot be told, so it closes too.
    let loose = found.iter().flat_map(|d| &d.skipped);
    sources.extend(
        loose
            .filter(|s| s.reason == detect::NO_PROJECT)
            .map(|s| s.path.clone()),
    );
    sources.sort();
    let converted: BTreeSet<&str> = sources.iter().map(String::as_str).collect();
    let compiles = |path: &str| {
        compiled.iter().any(|p| {
            let dir = detect::folder(p);
            dir.is_empty() || under(detect::folder(path), dir) || detect::folder(path) == dir
        })
    };
    let lost = project.files.iter().find(|f| {
        extension(&f.path) == "cs" && !converted.contains(f.path.as_str()) && compiles(&f.path)
    });
    if let Some(file) = lost {
        return Some(format!("{} is compiled but not converted", file.path));
    }
    let mut entries = Vec::new();
    for path in &sources {
        let owner = detect::owner(projects, path).map(|p| p.path);
        if !owner.is_some_and(|o| compiled.contains(o)) {
            return Some(format!("{path} belongs to no project of the web project"));
        }
        let text = project.files.iter().find(|f| &f.path == path);
        if text.is_some_and(|f| starts_the_program(&f.text)) {
            entries.push(path.as_str());
        }
    }
    let judged = entry_point(sources.iter().map(String::as_str));
    match entries.as_slice() {
        [one] if Some(*one) == judged => None,
        [] => Some("no entry point was found".into()),
        many => Some(format!(
            "the entry point is not one `Program.cs`: {}",
            many.join(", ")
        )),
    }
}

/// Top-level statements or a `static` method `Main`.
fn starts_the_program(text: &str) -> bool {
    let Some(tree) = syntax::parse(text) else {
        return false;
    };
    walk(tree.root_node()).into_iter().any(|node| {
        node.kind() == "global_statement"
            || (node.kind() == "method_declaration"
                && node
                    .child_by_field_name("name")
                    .is_some_and(|n| syntax::source(n, text) == "Main")
                && (0..node.child_count())
                    .filter_map(|i| node.child(i))
                    .any(|c| syntax::source(c, text) == "static"))
    })
}

fn walk(node: Node<'_>) -> Vec<Node<'_>> {
    let mut all = vec![node];
    let mut at = 0;
    while let Some(&next) = all.get(at) {
        all.extend(next.children(&mut next.walk()));
        at += 1;
    }
    all
}

// ---- source files ----

/// Characters an identifier may hold that C# leaves out of the name.
fn unseen(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}'
    )
}

/// What a source file says that changes what names mean elsewhere.
fn source(file: &SourceFile) -> Option<String> {
    if extension(&file.path) != "cs" {
        return None;
    }
    let closes = |why: &str| Some(format!("{}: {why}", file.path));
    let text = file.text.trim_start_matches('\u{feff}');
    // C# ends a line at these, so a comment ends there too.
    let lone = text
        .split('\n')
        .any(|line| line.strip_suffix('\r').unwrap_or(line).contains('\r'));
    if lone || text.contains(['\u{85}', '\u{2028}', '\u{2029}']) {
        return closes("it has a line end that is not the usual one");
    }
    let simple = match lexical::read(text) {
        Ok(simple) => simple,
        Err(why) => return closes(&why),
    };
    let Some(tree) = syntax::parse(text) else {
        return closes("it cannot be parsed");
    };
    if tree.root_node().has_error() {
        return closes("it is not fully understood by the parser");
    }
    if !agree(tree.root_node(), text, &simple) {
        return closes("the two readings of it disagree about where code is");
    }
    // What is that deep is not indexed, and a guard may stand in it.
    if nested_too_deep(tree.root_node()) {
        return closes("its declarations are nested too deep to be read");
    }
    if too_big(tree.root_node()) {
        return closes("it has a type with too many members to be read");
    }
    reading(tree.root_node(), text).and_then(|why| closes(&why))
}

/// A type the index leaves out for its size: a guard may stand in it.
fn too_big(root: Node<'_>) -> bool {
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        if node.kind() == "declaration_list" && index::members(node) > index::MOST_MEMBERS {
            // A namespace has such a list too: only a type is left out.
            let of_type = node
                .parent()
                .is_some_and(|p| p.kind() != "namespace_declaration");
            if of_type {
                return true;
            }
        }
        work.extend(node.children(&mut node.walk()));
    }
    false
}

fn nested_too_deep(root: Node<'_>) -> bool {
    let mut work = vec![(root, 0)];
    while let Some((node, depth)) = work.pop() {
        let declares = matches!(
            node.kind(),
            "namespace_declaration"
                | "class_declaration"
                | "record_declaration"
                | "struct_declaration"
                | "interface_declaration"
        );
        let depth = depth + usize::from(declares);
        if depth > index::DEEPEST_NESTING {
            return true;
        }
        work.extend(node.children(&mut node.walk()).map(|c| (c, depth)));
    }
    false
}

/// Whether the parser takes the same bytes for comments and literals as the
/// simple reading does. Space and directive lines do not count.
fn agree(root: Node<'_>, text: &str, simple: &lexical::Reading) -> bool {
    let mut opaque = vec![false; text.len()];
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        if matches!(
            node.kind(),
            "comment"
                | "documentation_comment"
                | "string_literal"
                | "verbatim_string_literal"
                | "raw_string_literal"
                | "interpolated_string_expression"
                | "character_literal"
        ) {
            if let Some(bytes) = opaque.get_mut(node.byte_range()) {
                bytes.fill(true);
            }
        } else {
            work.extend(node.children(&mut node.walk()));
        }
    }
    text.bytes().enumerate().all(|(at, byte)| {
        byte.is_ascii_whitespace() || simple.directive[at] || opaque[at] == simple.opaque[at]
    })
}

/// `using X = A.B.C;` of this file alone, where `X` is written nowhere else
/// than in `AddValidatorsFromAssemblyContaining<X..>`: it names an assembly
/// there, and changes what no other line means.
fn marks_an_assembly_only(root: Node<'_>, using: Node<'_>, text: &str) -> bool {
    let written = syntax::source(using, text);
    let Some(rest) = written.trim().strip_prefix("using ") else {
        return false;
    };
    let Some((alias, target)) = rest.trim_end_matches(';').split_once('=') else {
        return false;
    };
    let (alias, target) = (alias.trim(), target.trim());
    let dotted = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    };
    if !dotted(alias) || alias.contains('.') || !dotted(target) {
        return false;
    }
    let short = alias.strip_suffix("Attribute").unwrap_or(alias);
    let mut marked = false;
    let only = walk(root)
        .into_iter()
        .filter(|n| n.kind() == "identifier")
        .filter(|n| [alias, short].contains(&syntax::source(*n, text)))
        .all(|n| {
            let mut at = n;
            while let Some(parent) = at.parent() {
                if parent == using {
                    return true;
                }
                if at.kind() == "type_argument_list" && parent.kind() == "generic_name" {
                    let call = syntax::source(parent, text)
                        .starts_with("AddValidatorsFromAssemblyContaining<");
                    marked |= call;
                    return call;
                }
                at = parent;
            }
            false
        });
    // An alias that marks nothing is not understood.
    only && marked
}

fn reading(root: Node<'_>, text: &str) -> Option<String> {
    walk(root).into_iter().find_map(|node| match node.kind() {
        "extern_alias_directive" => Some("`extern alias`".into()),
        "using_directive" => ((0..node.child_count())
            .filter_map(|i| node.child(i))
            .any(|c| c.kind() == "=")
            && !marks_an_assembly_only(root, node, text))
        .then(|| "a `using` alias".into()),
        "identifier" => {
            let name = syntax::source(node, text);
            (name.contains('\\') || name.contains(unseen))
                .then(|| "a name with an escape or an unseen character".into())
        }
        "attribute" => {
            let name = syntax::attribute_name(node, text);
            let global = node
                .parent()
                .is_some_and(|p| p.kind() == "global_attribute");
            if name == "ModuleInitializer" {
                Some("a module initialiser".into())
            } else {
                (global && !ASSEMBLY.contains(&name))
                    .then(|| format!("the assembly attribute {name}"))
            }
        }
        _ => None,
    })
}
