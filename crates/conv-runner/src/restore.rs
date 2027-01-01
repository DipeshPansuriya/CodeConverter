//! A restore runs with a network, so it does not run the project: the tool
//! writes its own project file that names the packages, versions and framework
//! and nothing else. No target, import or config of the project is read by the
//! build tools.

use std::fmt::Write as _;

use crate::preflight::{folder, frameworks, tags, without_xml_comments};

/// SDKs that come with the .NET install; any other name would be fetched.
const SDKS: [&str; 5] = [
    "Microsoft.NET.Sdk",
    "Microsoft.NET.Sdk.Web",
    "Microsoft.NET.Sdk.Worker",
    "Microsoft.NET.Sdk.Razor",
    "Microsoft.NET.Sdk.BlazorWebAssembly",
];

pub struct Written {
    /// Text of the project files; the one at `n` belongs in `p{n}/p{n}.csproj`.
    pub projects: Vec<String>,
    /// The shared package versions file of those projects. It names versions
    /// only if the source pins what comes in through other packages.
    pub versions: String,
    /// Which of them to restore.
    pub run: Vec<usize>,
    /// Packages that could not be named.
    pub left_out: Vec<String>,
}

/// Letters that a name or a version has; none of them can leave an XML value.
fn name_ok(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_+*[](), ".contains(c))
}

/// `$(Name)` replaced by the property's text, from the shared files.
fn value(text: &str, properties: &[(String, String)]) -> Option<String> {
    let text = match text.strip_prefix("$(").and_then(|t| t.strip_suffix(')')) {
        Some(name) => properties.iter().find(|(n, _)| n == name)?.1.clone(),
        None => text.to_string(),
    };
    name_ok(&text).then_some(text)
}

/// The path `include` names from the folder of `from`, without `..`.
fn referenced(from: &str, include: &str) -> String {
    let mut parts: Vec<&str> = folder(from).split('/').filter(|p| !p.is_empty()).collect();
    let include = include.replace('\\', "/");
    for part in include.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The `.props` files the build reads for versions: the shared files of the
/// usual names and what they import. A file that nothing imports does not count.
fn shared<'a>(xml: &'a [(&str, String)]) -> Vec<&'a (&'a str, String)> {
    let mut found = Vec::new();
    let mut wanted: Vec<String> = xml
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or_default();
            name == "Directory.Packages.props" || name == "Directory.Build.props"
        })
        .map(str::to_string)
        .collect();
    let mut at = 0;
    while at < wanted.len() {
        if let Some(file) = xml.iter().find(|(p, _)| *p == wanted[at]) {
            found.push(file);
            for tag in tags(&file.1).filter(|t| t.name == "Import") {
                let Some(include) = tag.attribute("Project") else {
                    continue;
                };
                let include = include.replace("$(MSBuildThisFileDirectory)", "");
                let path = referenced(file.0, &include);
                if !wanted.contains(&path) {
                    wanted.push(path);
                }
            }
        }
        at += 1;
    }
    found
}

/// The project at `app` and all it refers to, each with its references.
fn closure(xml: &[(&str, String)], app: &str) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut wanted = vec![app.to_string()];
    while let Some(path) = wanted.pop() {
        if found.iter().any(|(p, _)| *p == path) {
            continue;
        }
        let Some((_, text)) = xml.iter().find(|(p, _)| *p == path) else {
            continue;
        };
        let references: Vec<String> = tags(text)
            .filter(|t| t.name == "ProjectReference")
            .filter_map(|t| t.attribute("Include").map(str::to_string))
            .map(|include| referenced(&path, &include))
            .collect();
        wanted.extend(references.iter().cloned());
        found.push((path, references));
    }
    found
}

/// `files` are relative paths and texts, as preflight reads them. With `app`,
/// only that project and those it refers to are written, linked as in the
/// source, so that the store resolves the versions the build will ask for.
pub fn projects(files: &[(String, String)], app: Option<&str>) -> Written {
    let xml: Vec<(&str, String)> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".csproj") || p.ends_with(".props"))
        .map(|(p, t)| (p.as_str(), without_xml_comments(t)))
        .collect();
    let mut properties = Vec::new();
    let mut central = Vec::new();
    for (_, text) in shared(&xml) {
        for tag in tags(text) {
            if tag.name == "PackageVersion" {
                if let (Some(id), Some(version)) =
                    (tag.attribute("Include"), tag.attribute("Version"))
                {
                    central.push((id.to_ascii_lowercase(), version.to_string()));
                }
            } else if !tag.name.starts_with('/') && !tag.text.is_empty() {
                properties.push((tag.name.to_string(), tag.text.to_string()));
            }
        }
    }
    let pinned = properties.iter().any(|(name, v)| {
        name == "CentralPackageTransitivePinningEnabled" && v.eq_ignore_ascii_case("true")
    });
    // Lower case id and version; the first one named counts.
    let mut pins: Vec<(String, String)> = Vec::new();
    let mut pin = |id: &str, version: &str| {
        let id = id.to_ascii_lowercase();
        if name_ok(&id) && !pins.iter().any(|(known, _)| *known == id) {
            pins.push((id, version.to_string()));
        }
    };
    for (id, version) in &central {
        if let Some(version) = value(version, &properties) {
            pin(id, &version);
        }
    }
    let mut written = Written {
        versions: "<Project />\n".into(),
        projects: Vec::new(),
        run: Vec::new(),
        left_out: Vec::new(),
    };
    let linked = app.map(|app| closure(&xml, app)).unwrap_or_default();
    // Each written project: its source path and its text up to the references.
    let mut made: Vec<(&str, String)> = Vec::new();
    for (path, text) in xml.iter().filter(|(p, _)| {
        p.ends_with(".csproj") && (app.is_none() || linked.iter().any(|(l, _)| l == p))
    }) {
        let mut wanted: Vec<(String, Option<String>)> = Vec::new();
        let mut open = false;
        for tag in tags(text) {
            if tag.name == "PackageReference" {
                if let Some(id) = tag.attribute("Include") {
                    open = true;
                    wanted.push((id.to_string(), tag.attribute("Version").map(str::to_string)));
                }
            } else if tag.name == "/PackageReference" {
                open = false;
            } else if tag.name == "Version"
                && open
                && let Some(last) = wanted.last_mut()
            {
                last.1 = Some(tag.text.to_string());
            }
        }
        let mut packages = String::new();
        for (id, version) in wanted {
            let version = version.or_else(|| {
                let id = id.to_ascii_lowercase();
                central
                    .iter()
                    .find(|(c, _)| *c == id)
                    .map(|(_, v)| v.clone())
            });
            match version.and_then(|v| value(&v, &properties)) {
                Some(version) if name_ok(&id) && pinned => {
                    pin(&id, &version);
                    let id = id.to_ascii_lowercase();
                    let _ = writeln!(packages, "    <PackageReference Include=\"{id}\" />");
                }
                Some(version) if name_ok(&id) => {
                    let _ = writeln!(
                        packages,
                        "    <PackageReference Include=\"{id}\" Version=\"{version}\" />"
                    );
                }
                _ => written
                    .left_out
                    .push(format!("{path}: {id}: no version that can be read")),
            }
        }
        let mut found = frameworks(text);
        if found.is_empty() {
            // The nearest shared file above that names one.
            found = xml
                .iter()
                .filter(|(p, _)| p.ends_with(".props"))
                .filter(|(p, _)| {
                    folder(p).is_empty() || path.starts_with(&format!("{}/", folder(p)))
                })
                .map(|(p, t)| (folder(p).len(), frameworks(t)))
                .filter(|(_, f)| !f.is_empty())
                .max_by_key(|(depth, _)| *depth)
                .map(|(_, f)| f)
                .unwrap_or_default();
        }
        found.retain(|f| name_ok(f));
        if found.is_empty() {
            written
                .left_out
                .push(format!("{path}: no framework that can be read"));
            continue;
        }
        let sdk = tags(text)
            .find(|t| t.name == "Project")
            .and_then(|t| t.attribute("Sdk").map(str::to_string))
            .filter(|s| SDKS.contains(&s.as_str()))
            .unwrap_or_else(|| SDKS[0].to_string());
        made.push((
            path,
            format!(
                "<Project Sdk=\"{sdk}\">\n  <PropertyGroup>\n    <TargetFrameworks>{}</TargetFrameworks>\n  \
                 </PropertyGroup>\n  <ItemGroup>\n{packages}",
                found.join(";")
            ),
        ));
    }
    if pinned {
        let mut all = String::new();
        for (id, version) in &pins {
            let _ = writeln!(
                all,
                "    <PackageVersion Include=\"{id}\" Version=\"{version}\" />"
            );
        }
        written.versions = format!(
            "<Project>\n  <PropertyGroup>\n    \
             <ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally>\n    \
             <CentralPackageTransitivePinningEnabled>true</CentralPackageTransitivePinningEnabled>\n  \
             </PropertyGroup>\n  <ItemGroup>\n{all}  </ItemGroup>\n</Project>\n"
        );
    }
    let number = |path: &str| made.iter().position(|(p, _)| *p == path);
    for (at, (path, text)) in made.iter().enumerate() {
        let mut text = text.clone();
        if let Some((_, references)) = linked.iter().find(|(p, _)| p == path) {
            for n in references.iter().filter_map(|r| number(r)) {
                let _ = writeln!(
                    text,
                    "    <ProjectReference Include=\"../p{n}/p{n}.csproj\" />"
                );
            }
        }
        text.push_str("  </ItemGroup>\n</Project>\n");
        written.projects.push(text);
        if app.is_none_or(|app| app == *path) {
            written.run.push(at);
        }
    }
    written
}

/// The package config of the restore: the tool's own feed and nothing from the
/// project or from this computer.
pub fn config(feed: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<configuration>\n  <packageSources>\n    \
         <clear />\n    <add key=\"store\" value=\"{feed}\" protocolVersion=\"3\" \
         allowInsecureConnections=\"true\" />\n  </packageSources>\n</configuration>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_project_holds_packages_and_nothing_of_the_project() {
        let file = |p: &str, t: &str| (p.to_string(), t.to_string());
        let files = [
            file(
                "Directory.Packages.props",
                r#"<Project><PropertyGroup><TargetFramework>net10.0</TargetFramework>
<Ver>2.0.0</Ver></PropertyGroup>
<ItemGroup><PackageVersion Include="Made.Up" Version="$(Ver)" /></ItemGroup>
<Target Name="Evil"><Exec Command="x" /></Target></Project>"#,
            ),
            file(
                "a/A.csproj",
                r#"<Project Sdk="Evil.Sdk/1.0"><Import Project="evil.targets" />
<Target Name="Evil" BeforeTargets="Restore"><Exec Command="x" /></Target>
<ItemGroup><PackageReference Include="Made.Up" />
<PackageReference Include="Other"><Version>1.0.0</Version></PackageReference>
<PackageReference Include="Bad" Version="1&quot; /&gt;&lt;Target" />
<PackageReference Include="Unknown" Version="$(Nowhere)" /></ItemGroup></Project>"#,
            ),
        ];
        let written = projects(&files, None);
        let [text] = &written.projects[..] else {
            panic!("{:?}", written.projects)
        };
        for part in [
            "Sdk=\"Microsoft.NET.Sdk\"",
            "Include=\"Made.Up\" Version=\"2.0.0\"",
            "Include=\"Other\" Version=\"1.0.0\"",
            "<TargetFrameworks>net10.0</TargetFrameworks>",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        for part in ["Target Name", "Exec", "Import", "Evil", "Bad", "Unknown"] {
            assert!(!text.contains(part), "{part}\n{text}");
        }
        assert_eq!(written.left_out.len(), 2, "{:?}", written.left_out);
    }

    #[test]
    fn for_one_app_only_its_projects_are_written_and_linked() {
        let file = |p: &str, t: &str| (p.to_string(), t.to_string());
        let project = |references: &str| {
            format!(
                "<Project><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\
                 <ItemGroup>{references}</ItemGroup></Project>"
            )
        };
        let files = [
            file("src/Lib/Lib.csproj", &project("")),
            file("src/Other/Other.csproj", &project("")),
            file(
                "src/Web/Web.csproj",
                &project(r#"<ProjectReference Include="..\Lib\Lib.csproj" />"#),
            ),
        ];
        let written = projects(&files, Some("src/Web/Web.csproj"));
        assert_eq!(written.projects.len(), 2, "{:?}", written.projects);
        let [app] = written.run[..] else {
            panic!("{:?}", written.run)
        };
        let lib = 1 - app;
        let link = format!("<ProjectReference Include=\"../p{lib}/p{lib}.csproj\" />");
        assert!(
            written.projects[app].contains(&link),
            "{:?}",
            written.projects
        );
        assert_eq!(projects(&files, None).run, [0, 1, 2]);
    }

    /// The build pins what comes in through other packages to these versions,
    /// so the restore must fetch those.
    #[test]
    fn central_pinning_is_written_as_the_source_has_it() {
        let file = |p: &str, t: &str| (p.to_string(), t.to_string());
        let files = [
            file(
                "Directory.Packages.props",
                r#"<Project><PropertyGroup>
<CentralPackageTransitivePinningEnabled>true</CentralPackageTransitivePinningEnabled>
</PropertyGroup><ItemGroup><PackageVersion Include="Made.Up" Version="1.0.0" />
<PackageVersion Include="Only.Pinned" Version="2.0.0" />
<PackageVersion Include="Bad&quot;" Version="1.0.0" /></ItemGroup></Project>"#,
            ),
            file(
                "A/A.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework>
</PropertyGroup><ItemGroup><PackageReference Include="made.up" /></ItemGroup></Project>"#,
            ),
        ];
        let written = projects(&files, None);
        for part in [
            "<CentralPackageTransitivePinningEnabled>true<",
            "<PackageVersion Include=\"made.up\" Version=\"1.0.0\" />",
            "<PackageVersion Include=\"only.pinned\" Version=\"2.0.0\" />",
        ] {
            assert!(written.versions.contains(part), "{}", written.versions);
        }
        assert!(!written.versions.contains("bad"), "{}", written.versions);
        assert!(written.projects[0].contains("<PackageReference Include=\"made.up\" />"));
        assert_eq!(projects(&files[1..], None).versions, "<Project />\n");
    }

    /// A template keeps versions files for frameworks it does not import.
    #[test]
    fn only_shared_files_that_the_build_reads_name_versions() {
        let file = |p: &str, t: &str| (p.to_string(), t.to_string());
        let versions = |id: &str, version: &str| {
            format!(
                "<Project><ItemGroup><PackageVersion Include=\"{id}\" Version=\"{version}\" /></ItemGroup></Project>"
            )
        };
        let files = [
            file(
                "Directory.Packages.net11.0.props",
                &versions("Made.Up", "11.0.0"),
            ),
            file("eng/Imported.props", &versions("Made.Up", "10.0.0")),
            file(
                "Directory.Packages.props",
                r#"<Project><Import Project="$(MSBuildThisFileDirectory)eng\Imported.props" /></Project>"#,
            ),
            file(
                "A/A.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework>
</PropertyGroup><ItemGroup><PackageReference Include="Made.Up" /></ItemGroup></Project>"#,
            ),
        ];
        let written = projects(&files, None);
        assert!(
            written.projects[0].contains("Version=\"10.0.0\""),
            "{:?}",
            written.projects
        );
    }

    #[test]
    fn the_config_names_the_feed_and_nothing_else() {
        let text = config("http://127.0.0.1:9/x/v3/index.json");
        assert!(text.contains("<clear />") && text.contains("127.0.0.1:9"));
        assert_eq!(text.matches("<add ").count(), 1);
    }
}
