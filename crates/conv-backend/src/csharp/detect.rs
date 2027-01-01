//! Recognises a C# project. PLAN.md step 5.

use super::appsettings;
use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Detection, Project, Skipped, SourceFile};

/// One `.csproj`, read by plain text search: only a few facts are needed.
pub(super) struct CsProj<'a> {
    pub(super) path: &'a str,
    /// Why this is an ASP.NET Core project, if it is one.
    pub(super) web: Option<&'static str>,
    pub(super) test: bool,
    /// An Aspire host: it starts the app on a developer's computer.
    pub(super) aspire: bool,
    pub(super) executable: bool,
    /// A Blazor application that runs in the browser (WebAssembly).
    pub(super) browser: bool,
    pub(super) references: Vec<String>,
}

/// Why a file that no project includes is left out. The route gate still
/// closes every route over such a file.
pub(super) const NO_PROJECT: &str = "in no project of the source: no project file includes it, \
                                     so it is not part of the application";

pub(super) fn detect(project: &Project) -> Option<Detection> {
    // Also asked once for each action the walk for public reads is sent to.
    conv_core::stop::point();
    // Keyed by folder, so that a source file finds its nearest project.
    let mut projects: Projects<'_> = BTreeMap::new();
    for file in &project.files {
        if extension(&file.path) == "csproj" && !is_build_output(&file.path) {
            let read = read_project(file);
            projects.entry(folder(&file.path)).or_default().push(read);
        }
    }
    // Two projects can share a folder: its sources go to the web one, and to a
    // test project only if there is nothing else.
    for shared in projects.values_mut() {
        shared.sort_by_key(|p| (p.test, p.web.is_none()));
    }
    let all = || projects.values().flatten();
    let referenced: BTreeSet<&str> = all()
        .filter(|p| !p.test)
        .flat_map(|p| p.references.iter().map(String::as_str))
        .collect();
    let has_web = all().any(|p| !p.test && !p.browser && p.web.is_some());
    // Folders below the root that `dotnet new` copies from: not the application.
    let templates: Vec<&str> = project
        .files
        .iter()
        .filter_map(|f| f.path.strip_suffix("/.template.config/template.json"))
        .collect();

    let mut evidence: Vec<String> = all()
        .filter_map(|p| match (p.test, p.web) {
            (true, _) => Some(format!("{}: test project, left out", p.path)),
            (false, Some(why)) => Some(format!("{}: {why}", p.path)),
            (false, None) => None,
        })
        .collect();
    let apart = super::gate::tests_apart(project);
    let included = includes(project);
    let mut recognised = has_web;
    let mut sources = Vec::new();
    let mut skipped = Vec::new();
    // Files of a browser application: left out unless the server uses them.
    let mut browser: Vec<(&SourceFile, &str)> = Vec::new();
    for file in project.files.iter().filter(|f| extension(&f.path) == "cs") {
        let owner = owner(&projects, &file.path);
        let template = templates.iter().find(|t| {
            file.path
                .strip_prefix(**t)
                .is_some_and(|r| r.starts_with('/'))
        });
        let reason = if is_build_output(&file.path) {
            Some("build output (bin or obj)".to_owned())
        } else if let Some(template) = template {
            Some(format!(
                "content of a `dotnet new` template ({template}), not part of the application"
            ))
        } else {
            match owner {
                Some(p) if p.test && apart.contains_key(&file.path) => {
                    Some(format!("not read for safety: test project {}", p.path))
                }
                Some(p) if p.test => Some(format!("test project {}", p.path)),
                Some(p)
                    if has_web
                        && p.executable
                        && p.web.is_none()
                        && !referenced.contains(p.path) =>
                {
                    Some(format!(
                        "console or tool project {}, not used by the web application",
                        p.path
                    ))
                }
                None if has_web && !included.iter().any(|i| covers(i, &file.path)) => {
                    Some(NO_PROJECT.to_owned())
                }
                _ => None,
            }
        };
        match reason {
            None if has_web && owner.is_some_and(|p| p.browser) => {
                browser.push((file, owner.map_or("", |p| p.path)));
            }
            Some(reason) => skipped.push(Skipped {
                path: file.path.clone(),
                reason,
            }),
            None => {
                if let Some(why) = aspnet_use(&file.text) {
                    recognised = true;
                    // One source line of proof is enough when no project file says it.
                    if !has_web && evidence.iter().all(|e| !e.ends_with(why)) {
                        evidence.push(format!("{}: {why}", file.path));
                    }
                }
                sources.push(file.path.clone());
            }
        }
    }
    let used = used_by_server(project, &sources, &browser);
    for (file, csproj) in browser {
        if used.contains(file.path.as_str()) {
            sources.push(file.path.clone());
        } else {
            skipped.push(Skipped {
                path: file.path.clone(),
                reason: format!(
                    "part of the browser application {csproj} (Blazor WebAssembly): it runs in \
                     the browser, not on the server"
                ),
            });
        }
    }
    if !recognised || sources.is_empty() {
        return None;
    }
    sources.sort();
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Some(Detection {
        converter: "backend-csharp".into(),
        summary: format!(
            "ASP.NET Core project (C#): {} files to convert, {} left out",
            sources.len(),
            skipped.len()
        ),
        evidence,
        sources,
        skipped,
    })
}

/// What `<Compile Include>` of any build file takes in, from the source
/// folder. `*` alone where that cannot be told: a macro, or a project file that
/// was not read.
fn includes(project: &Project) -> Vec<String> {
    let unread = project.skipped.iter().any(|s| s.path.ends_with("proj"));
    let mut found: Vec<String> = unread.then(|| "*".to_owned()).into_iter().collect();
    for file in &project.files {
        if !matches!(
            extension(&file.path).as_str(),
            "csproj" | "props" | "targets"
        ) {
            continue;
        }
        for item in without_comments(&file.text).split("<Compile ").skip(1) {
            let item = item.split('>').next().unwrap_or(item);
            let Some(value) = item
                .split_once("Include=\"")
                .and_then(|(_, rest)| rest.split_once('"'))
            else {
                continue;
            };
            found.extend(value.0.split(';').map(|one| {
                if one.contains("$(") || one.contains("@(") {
                    "*".to_owned()
                } else {
                    resolve(folder(&file.path), one.trim())
                }
            }));
        }
    }
    found
}

/// Whether an include takes in `path`; a pattern takes all below the folder
/// before its first `*`.
fn covers(include: &str, path: &str) -> bool {
    match include.split_once('*') {
        Some((before, _)) => path.starts_with(before),
        None => include.eq_ignore_ascii_case(path),
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// The names a file gives to other code: its types and extension methods, by
/// their words alone.
fn declared(text: &str) -> BTreeSet<&str> {
    let all: Vec<&str> = words(text).collect();
    let types = all
        .windows(2)
        .filter(|w| matches!(w[0], "class" | "record" | "struct" | "interface" | "enum"))
        .map(|w| w[1]);
    let extensions = text.match_indices("(this ").filter_map(|(at, _)| {
        let before = &text[..at];
        // `Name<T>(this`: the type arguments are not the name.
        let before = match before.strip_suffix('>') {
            Some(generic) => generic.rsplit_once('<').map_or(before, |(name, _)| name),
            None => before,
        };
        words(before).last()
    });
    types
        .chain(extensions)
        .filter(|name| !matches!(*name, "class" | "struct" | "Program"))
        .collect()
}

/// What follows `keyword` at the start of a line, up to `;`, `{` or the end.
fn lines_of<'a>(text: &'a str, keyword: &'static str) -> impl Iterator<Item = &'a str> {
    text.lines().filter_map(move |line| {
        let rest = line
            .trim_start_matches('\u{feff}')
            .trim()
            .strip_prefix(keyword)?;
        rest.split([';', '{']).next().map(str::trim)
    })
}

/// The browser files whose names the server code uses, also through each
/// other. A name counts where its namespace is seen: by a `using`, a global
/// one, the namespace of the file or the name in full. A name the server
/// declares itself is its own.
fn used_by_server<'a>(
    project: &'a Project,
    server: &[String],
    browser: &[(&'a SourceFile, &str)],
) -> BTreeSet<&'a str> {
    let mut used = BTreeSet::new();
    if browser.is_empty() {
        return used;
    }
    let server: BTreeSet<&str> = server.iter().map(String::as_str).collect();
    let server: Vec<&SourceFile> = project
        .files
        .iter()
        .filter(|f| server.contains(f.path.as_str()))
        .collect();
    let own: BTreeSet<&str> = server.iter().flat_map(|f| declared(&f.text)).collect();
    // Seen in every file.
    let everywhere: BTreeSet<&str> = project
        .files
        .iter()
        .flat_map(|f| {
            let written = lines_of(&f.text, "global using ");
            let listed = f.text.split("<Using Include=\"").skip(1);
            written.chain(listed.filter_map(|rest| rest.split('"').next()))
        })
        .collect();
    let mut readers = server;
    let mut at = 0;
    while at < readers.len() {
        let reader = readers[at];
        at += 1;
        let named: BTreeSet<&str> = words(&reader.text).collect();
        let usings: BTreeSet<&str> = lines_of(&reader.text, "using ").collect();
        let spaces: Vec<&str> = lines_of(&reader.text, "namespace ").collect();
        for (file, _) in browser {
            if used.contains(file.path.as_str()) {
                continue;
            }
            let space = lines_of(&file.text, "namespace ").next().unwrap_or("");
            let seen = space.is_empty()
                || usings.contains(space)
                || everywhere.contains(space)
                || spaces
                    .iter()
                    .any(|s| *s == space || s.starts_with(&format!("{space}.")));
            let uses = declared(&file.text).iter().any(|name| {
                !own.contains(name)
                    && named.contains(name)
                    && (seen || reader.text.contains(&format!("{space}.{name}")))
            });
            if uses {
                used.insert(file.path.as_str());
                readers.push(file);
            }
        }
    }
    used
}

/// The settings that change what the code means.
const SETTINGS: &[&str] = &["Nullable", "CheckForOverflowUnderflow", "TargetFramework"];
const PROPS: &str = "Directory.Build.props";

/// For every source file, the settings of its project: the nearest
/// `Directory.Build.props` above the project file, then the project file.
/// Nothing is evaluated: a setting behind a condition, a macro or an import is
/// `unknown`.
pub(super) fn settings(project: &Project) -> BTreeMap<String, BTreeMap<String, String>> {
    let manifests: BTreeMap<&str, &SourceFile> = project
        .files
        .iter()
        .filter(|f| !is_build_output(&f.path))
        .map(|f| (f.path.as_str(), f))
        .collect();
    let mut projects: Projects<'_> = BTreeMap::new();
    for file in manifests
        .values()
        .filter(|f| extension(&f.path) == "csproj")
    {
        let read = read_project(file);
        projects.entry(folder(&file.path)).or_default().push(read);
    }
    for shared in projects.values_mut() {
        shared.sort_by_key(|p| (p.test, p.web.is_none()));
    }
    project
        .files
        .iter()
        .filter(|f| extension(&f.path) == "cs")
        .map(|source| {
            let csproj = owner(&projects, &source.path).map(|p| p.path);
            let mut dir = folder(csproj.unwrap_or(&source.path));
            let props = loop {
                let path = if dir.is_empty() {
                    PROPS.to_owned()
                } else {
                    format!("{dir}/{PROPS}")
                };
                if let Some(found) = manifests.get(path.as_str()) {
                    break Some(*found);
                }
                if dir.is_empty() {
                    break None;
                }
                dir = folder(dir);
            };
            let csproj = csproj.and_then(|path| manifests.get(path).copied());
            (source.path.clone(), facts(props, csproj))
        })
        .collect()
}

fn facts(props: Option<&SourceFile>, csproj: Option<&SourceFile>) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut unread = Vec::new();
    let mut imported = false;
    for file in props.into_iter().chain(csproj) {
        let xml = without_comments(&file.text);
        if xml.contains("<Import ") {
            imported = true;
            unread.push(format!("what {} imports is not read", file.path));
        }
        for name in SETTINGS {
            if let Some(value) = property(&xml, name) {
                found.insert((*name).to_owned(), value);
            }
        }
    }
    for name in SETTINGS {
        let value = found.get(*name);
        if value.is_none() && imported {
            found.insert((*name).to_owned(), "unknown".into());
        }
    }
    if props.is_none() && SETTINGS.iter().any(|n| !found.contains_key(*n)) {
        unread.push(format!(
            "no {PROPS} in the source folder; the settings of one above it are not used"
        ));
    }
    if found.values().any(|v| v == "unknown") {
        unread.push("a project setting has a condition, a macro or an import".into());
    }
    if !unread.is_empty() {
        unread.sort();
        unread.dedup();
        found.insert("unread".into(), unread.join("; "));
    }
    found
}

/// The last value of `<Name>` in a project file, `unknown` if a build decides
/// it. `None` if the file does not set it.
fn property(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let mut value = None;
    for (at, _) in xml.match_indices(&open) {
        let rest = &xml[at + open.len()..];
        if !rest.starts_with(['>', ' ', '/', '\t', '\r', '\n']) {
            continue;
        }
        let (tag, body) = rest.split_once('>')?;
        let group = xml[..at]
            .rfind("<PropertyGroup")
            .and_then(|g| xml[g..at].split_once('>'))
            .map_or("", |(tag, _)| tag);
        let text = body.split('<').next().unwrap_or("").trim();
        let unsure = tag.contains("Condition")
            || group.contains("Condition")
            || xml[..at].matches("<Choose").count() > xml[..at].matches("</Choose>").count()
            || text.contains("$(");
        if unsure {
            return Some("unknown".into());
        }
        value = Some(text.to_ascii_lowercase());
    }
    value
}

/// The extension in lower case: the build takes any letter case.
pub(super) fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map_or_else(String::new, |(_, e)| e.to_ascii_lowercase())
}

/// The port the original serves plain HTTP on, where the project says one: a
/// URL given to `Run`, then `launchSettings.json`, then `appsettings.json`.
pub(super) fn port(project: &Project) -> Option<u16> {
    fn named<'a>(project: &'a Project, wanted: &str) -> impl Iterator<Item = &'a SourceFile> {
        project.files.iter().filter(move |f| {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path);
            name.eq_ignore_ascii_case(wanted)
        })
    }
    let json = |text: &str| {
        serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).ok()
    };
    let run = || {
        named(project, "Program.cs").find_map(|f| {
            f.text
                .lines()
                .map(str::trim_start)
                .filter(|l| !l.starts_with("//"))
                .find_map(|l| {
                    let (_, rest) = l.split_once(".Run").filter(|_| l.contains("(\"http://"))?;
                    url_port(rest.split_once('"')?.1.split('"').next()?)
                })
        })
    };
    let launch = || {
        named(project, "launchSettings.json").find_map(|f| {
            let value = json(&f.text)?;
            let profiles = value.get("profiles")?.as_object()?;
            // The profile `dotnet run` takes is usually the `http` one.
            profiles
                .get("http")
                .into_iter()
                .chain(profiles.values())
                .find_map(|p| urls_port(p.get("applicationUrl")?.as_str()?))
        })
    };
    let settings = || {
        named(project, "appsettings.json").find_map(|f| {
            match appsettings::parse(&f.text)?.get("Urls")? {
                appsettings::Value::Text(urls) => urls_port(urls),
                _ => None,
            }
        })
    };
    run().or_else(launch).or_else(settings)
}

/// The port of the first plain HTTP URL of a `;` list.
fn urls_port(urls: &str) -> Option<u16> {
    urls.split(';').find_map(url_port)
}

fn url_port(url: &str) -> Option<u16> {
    let rest = url.trim().strip_prefix("http://")?;
    let host = rest.split('/').next()?;
    host.rsplit_once(':')?.1.parse().ok().filter(|p| *p != 0)
}

pub(super) fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

pub(super) fn is_build_output(path: &str) -> bool {
    folder(path)
        .split('/')
        .any(|part| part.eq_ignore_ascii_case("bin") || part.eq_ignore_ascii_case("obj"))
}

/// Projects by folder.
pub(super) type Projects<'a> = BTreeMap<&'a str, Vec<CsProj<'a>>>;

/// The project of the nearest folder above the file.
pub(super) fn owner<'p, 'a>(projects: &'p Projects<'a>, path: &str) -> Option<&'p CsProj<'a>> {
    let mut dir = folder(path);
    loop {
        if let Some(project) = projects.get(dir) {
            return project.first();
        }
        if dir.is_empty() {
            return None;
        }
        dir = folder(dir);
    }
}

/// What a project file says of a test project.
pub(super) const TEST_MARKS: &[&str] = &[
    "Include=\"Microsoft.NET.Test.Sdk\"",
    "Include=\"xunit",
    "Include=\"NUnit",
    "Include=\"MSTest",
    "Include=\"TUnit",
    "Sdk=\"MSTest.Sdk",
    "<IsTestProject>true<",
];

pub(super) fn read_project(file: &SourceFile) -> CsProj<'_> {
    let xml = without_comments(&file.text);
    let web = if xml.contains("Microsoft.NET.Sdk.Web") {
        Some("Sdk=Microsoft.NET.Sdk.Web")
    } else if xml.contains("Include=\"Microsoft.AspNetCore.App\"") {
        Some("framework reference Microsoft.AspNetCore.App")
    } else if xml.contains("Include=\"Microsoft.AspNetCore.") {
        Some("package reference Microsoft.AspNetCore.*")
    } else {
        None
    };
    let stem = file.path.rsplit('/').next().unwrap_or_default();
    let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
    CsProj {
        path: &file.path,
        web,
        // A web application may be named `LabTests`: the name alone says
        // nothing about a web project.
        test: (!xml.contains("Microsoft.NET.Sdk.Web")
            && (stem.ends_with("Tests") || stem.ends_with(".Test")))
            || TEST_MARKS.iter().any(|mark| xml.contains(mark)),
        aspire: xml.contains("Aspire.AppHost.Sdk") || xml.contains("<IsAspireHost>true<"),
        executable: xml.contains("<OutputType>Exe<"),
        browser: !xml.contains("Microsoft.NET.Sdk.Web\"")
            && (xml.contains("Microsoft.NET.Sdk.BlazorWebAssembly")
                || xml.contains("Include=\"Microsoft.AspNetCore.Components.WebAssembly\"")),
        references: xml
            .split("<ProjectReference")
            .skip(1)
            .filter_map(|rest| rest.split_once("Include=\"")?.1.split_once('"'))
            .map(|(target, _)| resolve(folder(&file.path), target))
            .collect(),
    }
}

pub(super) fn without_comments(xml: &str) -> String {
    let mut parts = xml.split("<!--");
    let mut kept = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        kept.push_str(part.split_once("-->").map_or("", |(_, after)| after));
    }
    kept
}

/// A reference such as `..\Lib\Lib.csproj`, seen from `base`.
fn resolve(base: &str, target: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

/// ASP.NET Core in the source itself; comment lines do not count.
fn aspnet_use(text: &str) -> Option<&'static str> {
    text.lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim_start())
        .filter(|line| !line.starts_with("//"))
        .find_map(|line| {
            if line.starts_with("using Microsoft.AspNetCore")
                || line.starts_with("global using Microsoft.AspNetCore")
            {
                Some("uses Microsoft.AspNetCore")
            } else if line.contains("WebApplication.CreateBuilder") {
                Some("calls WebApplication.CreateBuilder")
            } else if line.starts_with("[ApiController") {
                Some("has an [ApiController]")
            } else {
                None
            }
        })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use conv_core::model::{Project, SourceFile};

    use super::detect;

    const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\r\n</Project>";

    fn project(files: &[(&str, &str)]) -> Project {
        Project {
            root: PathBuf::from("/x"),
            files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
            skipped: Vec::new(),
        }
    }

    #[test]
    fn the_content_of_a_dotnet_template_is_not_the_application() {
        let found = detect(&project(&[
            ("App.csproj", WEB),
            ("Program.cs", ""),
            (".template.config/template.json", "{}"),
            ("templates/use-case/.template.config/template.json", "{}"),
            ("templates/use-case/Feature/Command.cs", ""),
        ]))
        .unwrap();
        assert_eq!(found.sources, ["Program.cs"]);
        let [left] = &found.skipped[..] else {
            panic!("{:?}", found.skipped)
        };
        assert_eq!(left.path, "templates/use-case/Feature/Command.cs");
        assert!(
            left.reason.contains("`dotnet new` template"),
            "{}",
            left.reason
        );
    }

    #[test]
    fn a_browser_application_is_left_out_but_not_what_the_server_uses_of_it() {
        for browser in [
            "<Project Sdk=\"Microsoft.NET.Sdk.BlazorWebAssembly\"></Project>",
            "<Project Sdk=\"Microsoft.NET.Sdk.Razor\"><ItemGroup><PackageReference Include=\"Microsoft.AspNetCore.Components.WebAssembly\" /></ItemGroup></Project>",
        ] {
            let found = detect(&project(&[
                ("Web/Web.csproj", WEB),
                ("Web/Program.cs", "var a = new Shared();"),
                ("Admin/Admin.csproj", browser),
                ("Admin/Program.cs", "var b = Host.CreateDefault();"),
                ("Admin/Page.cs", "public class Page { }"),
                ("Admin/Shared.cs", "public class Shared { Deeper d; }"),
                ("Admin/Deeper.cs", "public record Deeper(int A);"),
            ]))
            .unwrap();
            assert_eq!(
                found.sources,
                ["Admin/Deeper.cs", "Admin/Shared.cs", "Web/Program.cs"],
                "{browser}"
            );
            let left: Vec<&str> = found.skipped.iter().map(|s| s.path.as_str()).collect();
            assert_eq!(left, ["Admin/Page.cs", "Admin/Program.cs"]);
            assert!(
                found.skipped[0].reason.contains("runs in the browser"),
                "{}",
                found.skipped[0].reason
            );
        }
    }

    #[test]
    fn a_name_of_the_browser_application_counts_only_where_its_namespace_is_seen() {
        let found = detect(&project(&[
            ("Web/Web.csproj", WEB),
            (
                "Web/Program.cs",
                "using Admin.Services;\nvar a = new List<int>(); services.AddAdmin();",
            ),
            (
                "Admin/Admin.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.BlazorWebAssembly\"></Project>",
            ),
            (
                "Admin/List.cs",
                "namespace Admin.Pages;\npublic partial class List { }",
            ),
            (
                "Admin/Setup.cs",
                "namespace Admin.Services;\npublic static class Setup { public static void AddAdmin(this IServiceCollection s) { } }",
            ),
        ]))
        .unwrap();
        assert_eq!(found.sources, ["Admin/Setup.cs", "Web/Program.cs"]);
    }

    #[test]
    fn a_file_that_no_project_includes_is_left_out() {
        let found = detect(&project(&[
            (
                "src/App/App.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><ItemGroup><Compile Include=\"..\\..\\shared\\*.cs\" /><Compile Include=\"../../One.cs\" /></ItemGroup></Project>",
            ),
            ("src/App/Program.cs", ""),
            ("shared/Linked.cs", ""),
            ("One.cs", ""),
            ("BuildScript.cs", ""),
        ]))
        .unwrap();
        assert_eq!(
            found.sources,
            ["One.cs", "shared/Linked.cs", "src/App/Program.cs"]
        );
        let [left] = &found.skipped[..] else {
            panic!("{:?}", found.skipped)
        };
        assert_eq!(left.path, "BuildScript.cs");
        assert!(left.reason.contains("no project"), "{}", left.reason);
    }

    #[test]
    fn web_sdk_project_with_test_and_tool_projects() {
        let found = detect(&project(&[
            ("src/App/App.csproj", WEB),
            ("src/App/Program.cs", ""),
            ("src/App/obj/Gen.g.cs", ""),
            (
                "src/Lib/Lib.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\" />",
            ),
            ("src/Lib/Thing.cs", ""),
            (
                "tests/App.Checks/App.Checks.csproj",
                "<Project><ItemGroup><PackageReference Include=\"xunit\" /></ItemGroup></Project>",
            ),
            ("tests/App.Checks/CheckTests.cs", ""),
            (
                "build/build.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>",
            ),
            ("build/Program.cs", ""),
            ("Shared.cs", ""),
        ]))
        .unwrap();
        assert_eq!(found.converter, "backend-csharp");
        assert_eq!(found.sources, ["src/App/Program.cs", "src/Lib/Thing.cs"]);
        let skipped: Vec<_> = found
            .skipped
            .iter()
            .map(|s| (s.path.as_str(), s.reason.split(' ').next().unwrap()))
            .collect();
        assert_eq!(
            skipped,
            [
                ("Shared.cs", "in"),
                ("build/Program.cs", "console"),
                ("src/App/obj/Gen.g.cs", "build"),
                ("tests/App.Checks/CheckTests.cs", "test"),
            ]
        );
        assert!(
            found
                .evidence
                .iter()
                .any(|e| e.contains("src/App/App.csproj") && e.contains("Microsoft.NET.Sdk.Web")),
            "{:?}",
            found.evidence
        );
        assert!(found.summary.contains("ASP.NET Core"));
    }

    #[test]
    fn a_referenced_console_project_is_kept() {
        let found = detect(&project(&[
            (
                "App/App.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><ItemGroup><ProjectReference Include=\"..\\Tool\\Tool.csproj\" /></ItemGroup></Project>",
            ),
            (
                "Tool/Tool.csproj",
                "<Project><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>",
            ),
            ("Tool/Run.cs", ""),
        ]))
        .unwrap();
        assert_eq!(found.sources, ["Tool/Run.cs"]);
    }

    #[test]
    fn aspnet_usage_in_source_is_enough_without_a_csproj() {
        let found = detect(&project(&[(
            "Api.cs",
            "using Microsoft.AspNetCore.Mvc;\nclass A { }",
        )]))
        .unwrap();
        assert_eq!(found.sources, ["Api.cs"]);
        assert!(found.evidence.iter().any(|e| e.starts_with("Api.cs")));
    }

    #[test]
    fn a_web_project_named_like_tests_is_not_a_test_project() {
        let found = detect(&project(&[
            ("LabTests/LabTests.csproj", WEB),
            ("LabTests/Program.cs", ""),
        ]))
        .unwrap();
        assert_eq!(found.sources, ["LabTests/Program.cs"]);
    }

    #[test]
    fn two_projects_in_one_folder_are_both_read() {
        let found = detect(&project(&[
            ("A/App.csproj", WEB),
            (
                "A/App.UnitTests.csproj",
                r#"<Project><ItemGroup><PackageReference Include="xunit" /></ItemGroup></Project>"#,
            ),
            ("A/Program.cs", ""),
        ]))
        .unwrap();
        assert_eq!(found.sources, ["A/Program.cs"]);
        assert_eq!(found.evidence.len(), 2, "{:?}", found.evidence);
    }

    #[test]
    fn other_folders_are_not_recognised() {
        assert!(detect(&project(&[])).is_none());
        assert!(detect(&project(&[("main.py", "import flask")])).is_none());
        assert!(
            detect(&project(&[
                ("T/T.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\" />"),
                (
                    "T/Program.cs",
                    "// using Microsoft.AspNetCore.Mvc;\nSystem.Console.WriteLine();"
                ),
            ]))
            .is_none()
        );
    }
}
