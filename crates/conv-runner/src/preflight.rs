//! "Before we start" (PLAN-V2 3.1): what the old app needs to build and run.
//!
//! It reads files and folder names only. No program is started, nothing is
//! downloaded, links and pipes are not opened, and no setting value or password
//! is put in the result.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A larger file is not read.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 100_000;
const SKIP_DIRS: [&str; 5] = [".git", "bin", "obj", "node_modules", "packages"];

/// What this computer has.
#[derive(Debug, Clone, Default)]
pub struct Installed {
    /// .NET SDK versions.
    pub sdks: Vec<String>,
    pub node: bool,
}

impl Installed {
    /// From folder names; no program is started.
    pub fn detect() -> Self {
        let mut sdks = Vec::new();
        if let Some(root) = dotnet_root() {
            for entry in fs::read_dir(root.join("sdk"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(|c: char| c.is_ascii_digit()) {
                    sdks.push(name);
                }
            }
        }
        sdks.sort();
        Self {
            sdks,
            node: on_path("node").is_some(),
        }
    }
}

fn on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

/// The folder of the .NET install: `DOTNET_ROOT`, else where `dotnet` on the
/// `PATH` really is, else the macOS default.
pub fn dotnet_root() -> Option<PathBuf> {
    let named = std::env::var_os("DOTNET_ROOT").map(PathBuf::from);
    let found = on_path("dotnet")
        .and_then(|p| p.canonicalize().ok())
        .and_then(|p| p.parent().map(Path::to_path_buf));
    [named, found, Some("/usr/local/share/dotnet".into())]
        .into_iter()
        .flatten()
        .find(|root| root.join("sdk").is_dir())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Needs {
    /// Projects that start as an app.
    pub apps: Vec<String>,
    pub sdk: Vec<String>,
    pub stores: Vec<String>,
    /// Names of the private stores among `stores`.
    pub private_stores: Vec<String>,
    /// Hosts other than nuget.org that the project names. None of them is
    /// reached unless the user says yes to it by name.
    pub other_hosts: Vec<String>,
    pub databases: Vec<String>,
    /// Names of the connection strings the app has or reads.
    pub connections: Vec<String>,
    /// Whole settings, other than those, that the code reads a database
    /// connection from.
    pub connection_keys: Vec<String>,
    /// Settings that choose the database.
    pub provider_keys: Vec<String>,
    pub services: Vec<String>,
    /// Names of settings for which no value was found.
    pub settings: Vec<String>,
    /// Default choices of a template project.
    pub template: Vec<String>,
    /// What is missing on this computer and stops the old app.
    pub missing: Vec<String>,
}

impl Needs {
    /// How many database files of the box's own the app is given.
    pub fn files(&self) -> usize {
        let keyed = usize::from(!self.connection_keys.is_empty());
        self.connections.len().max(keyed)
    }

    /// The questions of the one screen. `run_old_app` is the user's explicit yes.
    pub fn questions(&self, run_old_app: bool) -> Vec<String> {
        let mut asks = Vec::new();
        if self.apps.len() > 1 {
            asks.push("This folder holds more than one app. Which one?".to_string());
        }
        if !self.databases.is_empty() {
            asks.push(format!(
                "Where is a test copy of your database ({})? Never the live one. Default: an empty \
                 test database",
                self.databases.join(", ")
            ));
        }
        for store in &self.private_stores {
            asks.push(format!(
                "Your private package store {store} cannot be used yet: the locked box fetches \
                 from nuget.org only, so the old app cannot be built if it needs packages from there"
            ));
        }
        for host in &self.other_hosts {
            asks.push(format!(
                "This project names the host {host} as a package store. It is not reached"
            ));
        }
        for service in &self.services {
            asks.push(format!(
                "Test keys for {service}. Default: none, and that part stays on the old app"
            ));
        }
        let answer = if run_old_app {
            "Yes (--run-old-app)"
        } else {
            "No (the default)"
        };
        asks.push(format!(
            "May we build and run your old app in a locked box on this computer? {answer}"
        ));
        asks
    }

    /// The whole list, for a terminal.
    pub fn lines(&self, run_old_app: bool) -> Vec<String> {
        let mut out = vec!["Before we start".to_string()];
        let mut part = |title: &str, list: &[String], none: &str| {
            if list.is_empty() && none.is_empty() {
                return;
            }
            out.push(format!("{title}:"));
            if list.is_empty() {
                out.push(format!("  {none}"));
            }
            out.extend(list.iter().map(|l| format!("  {l}")));
        };
        part("App", &self.apps, "no app project found");
        part("Needed to build", &self.sdk, "no .NET version named");
        part("Missing on this computer", &self.missing, "");
        part("Package stores", &self.stores, "none");
        part("Databases", &self.databases, "none found");
        part("Outside services", &self.services, "none found");
        part(
            "Settings with no value (names only)",
            &self.settings,
            "none",
        );
        part("Template project, default choices", &self.template, "");
        part("Questions", &self.questions(run_old_app), "");
        part("What the locked box does and cannot do", &box_limits(), "");
        out.push(
            "Made by reading files only. Nothing of the project was run and nothing downloaded."
                .to_string(),
        );
        out.iter()
            .map(|l| l.replace(|c: char| c.is_control(), " "))
            .collect()
    }
}

/// Said with the question, before the user says yes.
pub fn box_limits() -> Vec<String> {
    [
        "This tool fetches the packages from nuget.org, using project files it writes itself, so \
         your build files do not run while packages are fetched. Package names and versions reach \
         nuget.org",
        "Your old app is then built without any network and run on this computer only. Real \
         values in its appsettings files are visible to it",
        "macOS cannot stop an app from listening to other computers, or cap its memory, disk or \
         number of processes. The tool watches these and ends the run, and it can be a moment late",
        "Your old app and the new one are then asked the same requests, also ones that change \
         data. Each run has its own box and its own test database; your data is not used",
        "If a project is written to keep restarting itself, a part of it may stay running, locked \
         in the box (no internet, cannot read your files), until you restart the Mac. It may still \
         use CPU or its local port. Compare only projects you trust",
    ]
    .map(str::to_string)
    .to_vec()
}

/// Relative path (with `/`) and text of every file worth reading.
pub(crate) fn read(source: &Path) -> io::Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    let mut seen = 0usize;
    fs::read_dir(source)?;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(source.join(&folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let (name, path) = (entry.file_name(), folder.join(entry.file_name()));
            let name = name.to_string_lossy();
            // `file_type` does not follow a link.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            seen += 1;
            if seen > MAX_FILES {
                return Err(io::Error::other("too many files in the source folder"));
            }
            if kind.is_dir() {
                if !SKIP_DIRS.contains(&&*name) {
                    folders.push(path);
                }
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let wanted = [
                ".cs",
                ".csproj",
                ".props",
                ".targets",
                "nuget.config",
                "package.json",
            ]
            .iter()
            .any(|end| lower.ends_with(end))
                || lower == "global.json"
                || lower == "template.json"
                || lower.starts_with("appsettings") && lower.ends_with(".json");
            if !wanted || !kind.is_file() {
                continue;
            }
            if !entry.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
                continue;
            }
            if let Ok(text) = fs::read_to_string(source.join(&path)) {
                found.push((path.to_string_lossy().replace('\\', "/"), text));
            }
        }
    }
    found.sort();
    Ok(found)
}

pub(crate) struct Tag<'a> {
    pub(crate) name: &'a str,
    attributes: &'a str,
    /// The text up to the next tag.
    pub(crate) text: &'a str,
}

impl Tag<'_> {
    pub(crate) fn attribute(&self, wanted: &str) -> Option<&str> {
        let mut rest = self.attributes;
        loop {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next()?;
            let (value, after) = after.get(1..)?.split_once(quote)?;
            if name.trim().eq_ignore_ascii_case(wanted) {
                return Some(value);
            }
            rest = after;
        }
    }
}

pub(crate) fn without_xml_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out
}

/// Opening and closing tags of an XML text without comments.
pub(crate) fn tags(xml: &str) -> impl Iterator<Item = Tag<'_>> {
    xml.split('<').skip(1).filter_map(|piece| {
        let (tag, text) = piece.split_once('>')?;
        let tag = tag.trim_end_matches('/');
        let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        Some(Tag {
            name,
            attributes,
            text: text.trim(),
        })
    })
}

/// Whether the SDK `have` serves a `global.json` that asks for `want`.
pub fn sdk_ok(want: &str, roll_forward: &str, have: &str) -> bool {
    let parts = |v: &str| {
        let mut n = v.split(['.', '-']).map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor, patch) = (n.next(), n.next(), n.next());
        (major.unwrap_or(0), minor.unwrap_or(0), patch.unwrap_or(0))
    };
    let (w, h) = (parts(want), parts(have));
    match roll_forward.to_ascii_lowercase().as_str() {
        "disable" => w == h,
        "patch" | "latestpatch" => (w.0, w.1, w.2 / 100) == (h.0, h.1, h.2 / 100) && h.2 >= w.2,
        "feature" | "latestfeature" => (w.0, w.1) == (h.0, h.1) && h.2 >= w.2,
        "minor" | "latestminor" => w.0 == h.0 && (h.1, h.2) >= (w.1, w.2),
        _ => h >= w,
    }
}

struct Proj {
    path: String,
    web: bool,
    exe: bool,
    test: bool,
    frameworks: Vec<String>,
    packages: Vec<String>,
}

pub(crate) fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

pub(crate) fn frameworks(xml: &str) -> Vec<String> {
    tags(xml)
        .filter(|t| t.name == "TargetFramework" || t.name == "TargetFrameworks")
        .flat_map(|t| t.text.split(';'))
        .filter(|f| !f.is_empty() && !f.starts_with("$("))
        .map(str::to_string)
        .collect()
}

fn project(path: &str, text: &str, shared: &[(String, Vec<String>)]) -> Proj {
    let xml = without_xml_comments(text);
    let sdk = tags(&xml)
        .find(|t| t.name == "Project")
        .and_then(|t| t.attribute("Sdk").map(str::to_string))
        .unwrap_or_default();
    let packages: Vec<String> = tags(&xml)
        .filter(|t| t.name == "PackageReference" || t.name == "FrameworkReference")
        .filter_map(|t| t.attribute("Include").map(str::to_string))
        .collect();
    let mut found = frameworks(&xml);
    if found.is_empty() {
        // The nearest shared file above that names one.
        let above = shared
            .iter()
            .filter(|(at, f)| {
                !f.is_empty() && (at.is_empty() || path.starts_with(&format!("{at}/")))
            })
            .max_by_key(|(at, _)| at.len());
        found = above.map(|(_, f)| f.clone()).unwrap_or_default();
    }
    let name = path.to_ascii_lowercase();
    Proj {
        path: path.to_string(),
        web: sdk.contains(".Web") || sdk.ends_with(".Worker") || sdk.ends_with("WebAssembly"),
        exe: tags(&xml).any(|t| t.name == "OutputType" && t.text.contains("Exe")),
        test: packages.iter().any(|p| p == "Microsoft.NET.Test.Sdk")
            || name.starts_with("test")
            || name.contains("/test")
            || name.starts_with("build/"),
        frameworks: found,
        packages,
    }
}

fn database(package: &str) -> Option<&'static str> {
    let p = package.to_ascii_lowercase();
    [
        ("sqlite", "SQLite"),
        ("sqlserver", "SQL Server"),
        ("sqlclient", "SQL Server"),
        ("npgsql", "PostgreSQL"),
        ("postgresql", "PostgreSQL"),
        ("mysql", "MySQL"),
        ("mongodb", "MongoDB"),
        ("redis", "Redis"),
        ("cosmos", "Azure Cosmos DB"),
        ("oracle.", "Oracle"),
    ]
    .iter()
    // `bundle_e_sqlite3` is the engine itself, not a use of it.
    .find(|(part, _)| p.contains(part) && !p.starts_with("sqlitepclraw"))
    .map(|(_, name)| *name)
}

fn service(package: &str) -> Option<&'static str> {
    let p = package.to_ascii_lowercase();
    [
        ("sendgrid", "e-mail"),
        ("mailkit", "e-mail"),
        ("mailgun", "e-mail"),
        ("postmark", "e-mail"),
        ("stripe", "payment"),
        ("braintree", "payment"),
        ("paypal", "payment"),
        ("adyen", "payment"),
        ("rabbitmq", "queue"),
        ("masstransit", "queue"),
        ("confluent.kafka", "queue"),
        ("servicebus", "queue"),
        ("awssdk.", "Amazon service"),
        ("azure.identity", "Azure sign-in"),
        ("azure.storage", "Azure storage"),
        ("azure.security.keyvault", "Azure Key Vault"),
        ("configuration.azurekeyvault", "Azure Key Vault"),
        ("secrets", "secret store"),
        ("twilio", "SMS"),
        ("openai", "AI service"),
    ]
    .iter()
    .find(|(part, _)| p.contains(part) && !p.ends_with("usersecrets"))
    .map(|(_, kind)| *kind)
}

/// A store URL without user, password, query and fragment.
fn bare(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let (host, path) = rest
        .split_once('/')
        .map_or((rest, None), |(h, p)| (h, Some(p)));
    let host = host.rsplit('@').next().unwrap_or_default();
    match path {
        Some(path) => format!("{scheme}://{host}/{path}"),
        None => format!("{scheme}://{host}"),
    }
}

fn public(url: &str) -> bool {
    ["https://api.nuget.org/", "https://www.nuget.org/"]
        .iter()
        .any(|p| url.starts_with(p))
}

/// Comments of C# and JSON out, strings left as they are.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
                continue;
            }
            '"' => quoted = !quoted,
            '\n' => quoted = false,
            '/' if !quoted && chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
                continue;
            }
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

/// Flat `A:B` keys of a settings file, and whether each holds a usable value.
fn flatten(value: &serde_json::Value, at: &str, into: &mut BTreeMap<String, bool>) {
    if let Some(map) = value.as_object() {
        for (key, value) in map {
            let key = if at.is_empty() {
                key.clone()
            } else {
                format!("{at}:{key}")
            };
            flatten(value, &key, into);
        }
        if !at.is_empty() && !map.is_empty() {
            into.insert(at.to_string(), true);
        }
        return;
    }
    let empty = match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            s.is_empty()
                || s.starts_with('<') && s.ends_with('>')
                || ["changeme", "change_me", "your-", "your_", "replace"]
                    .iter()
                    .any(|p| s.contains(p))
        }
        _ => false,
    };
    *into.entry(at.to_string()).or_default() |= !empty;
}

/// The string at the start of `text`: its content and what follows.
fn literal(text: &str) -> Option<(&str, &str)> {
    text.trim_start().strip_prefix('"')?.split_once('"')
}

/// `const string NAME = "value"` of every file; a name with two values is left
/// out.
fn constants(code: &[String]) -> BTreeMap<String, Option<String>> {
    let mut found: BTreeMap<String, Option<String>> = BTreeMap::new();
    for code in code {
        for (at, marker) in code.match_indices("const string ") {
            let Some((name, rest)) = code[at + marker.len()..].split_once('=') else {
                continue;
            };
            let Some((value, _)) = literal(rest) else {
                continue;
            };
            found
                .entry(name.trim().to_string())
                .and_modify(|v| {
                    if v.as_deref() != Some(value) {
                        *v = None;
                    }
                })
                .or_insert_with(|| Some(value.to_string()));
        }
    }
    found
}

/// A name that can be part of the name of an environment variable.
fn setting(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.:".contains(c))
}

/// The names of connections and the settings that the code takes a database
/// from, with or without a fallback. Only names are kept, never a value.
fn named_in_code(code: &[String], needs: &mut Needs, names: &mut BTreeSet<String>) {
    let constants = constants(code);
    let (mut keys, mut providers) = (BTreeSet::new(), BTreeSet::new());
    for code in code {
        for (at, marker) in code.match_indices("GetConnectionString(") {
            let rest = &code[at + marker.len()..];
            let name = literal(rest).map(|(n, _)| n).or_else(|| {
                let (written, _) = rest.split_once(')')?;
                let last = written.trim().rsplit('.').next()?;
                constants.get(last)?.as_deref()
            });
            if let Some(name) = name.filter(|n| setting(n) && !n.contains(':')) {
                names.insert(name.to_ascii_lowercase());
            }
        }
        for marker in ["Configuration[", "configuration[", "config[", "Config["] {
            for (at, _) in code.match_indices(marker) {
                let Some((key, _)) = literal(&code[at + marker.len()..]) else {
                    continue;
                };
                if !setting(key) {
                    continue;
                }
                let lower = key.to_ascii_lowercase();
                if let Some(name) = lower.strip_prefix("connectionstrings:") {
                    if !name.contains(':') {
                        names.insert(name.to_string());
                    }
                } else if lower.ends_with("connectionstring") {
                    keys.insert(key.to_string());
                } else if lower.ends_with("provider")
                    && (lower.contains("database") || lower.contains("db"))
                {
                    providers.insert(key.to_string());
                }
            }
        }
    }
    needs.connection_keys = keys.into_iter().collect();
    needs.provider_keys = providers.into_iter().collect();
}

/// Settings that the code reads and has no fallback for. A `??` chain that ends
/// in a text that is not empty is a fallback, also through one variable.
fn reads(code: &str, into: &mut BTreeSet<String>) {
    for statement in code.split(';') {
        let mut names = Vec::new();
        for (marker, prefix) in [
            ("Configuration[", ""),
            ("configuration[", ""),
            ("config[", ""),
            ("Config[", ""),
            ("GetConnectionString(", "ConnectionStrings:"),
            ("GetEnvironmentVariable(", ""),
            ("GetSection(", ""),
            ("GetValue(", ""),
            ("GetValue<", ""),
        ] {
            for (at, _) in statement.match_indices(marker) {
                let mut rest = &statement[at + marker.len()..];
                if marker == "GetValue<" {
                    let Some((_, after)) = rest.split_once('(') else {
                        continue;
                    };
                    rest = after;
                }
                let Some((name, after)) = literal(rest) else {
                    continue;
                };
                // A second argument is the default.
                if marker.starts_with("GetValue") && after.trim_start().starts_with(',') {
                    continue;
                }
                names.push(format!("{prefix}{name}"));
            }
        }
        if names.is_empty() || has_fallback(statement) {
            continue;
        }
        let variable = statement
            .split_once('=')
            .and_then(|(left, _)| left.trim().rsplit(char::is_whitespace).next());
        let later = variable.is_some_and(|v| {
            code.match_indices(&format!("{v} ??"))
                .any(|(at, _)| has_fallback(code[at..].split(';').next().unwrap_or_default()))
        });
        if !later {
            into.extend(names);
        }
    }
}

fn has_fallback(statement: &str) -> bool {
    statement
        .match_indices("??")
        .any(|(at, _)| literal(&statement[at + 2..]).is_some_and(|(text, _)| !text.is_empty()))
}

fn template(text: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&without_comments(text)) else {
        return Vec::new();
    };
    let symbols = json.get("symbols").and_then(|s| s.as_object());
    symbols
        .into_iter()
        .flatten()
        .filter(|(_, s)| s.get("type").and_then(|t| t.as_str()) == Some("parameter"))
        .filter_map(|(name, s)| {
            let value = s.get("defaultValue")?.as_str()?;
            Some(format!("{name} = {value}"))
        })
        .collect()
}

pub fn look(source: &Path, installed: &Installed) -> io::Result<Needs> {
    let files = read(source)?;
    let lower = |p: &str| {
        p.rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let shared: Vec<(String, Vec<String>)> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".props"))
        .filter(|(p, _)| {
            ["directory.build.props", "directory.packages.props"].contains(&lower(p).as_str())
        })
        .map(|(p, t)| (folder(p).to_string(), frameworks(&without_xml_comments(t))))
        .collect();
    let projects: Vec<Proj> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".csproj") && !p.contains(".template.config/"))
        .filter(|(p, _)| !p.starts_with("templates/"))
        .map(|(p, t)| project(p, t, &shared))
        .collect();
    let used: Vec<&Proj> = projects.iter().filter(|p| !p.test).collect();
    let mut needs = Needs::default();

    for p in used.iter().filter(|p| p.web || p.exe) {
        let kind = if p.web { "web" } else { "program" };
        let on = p.frameworks.join(", ");
        needs.apps.push(format!("{} ({kind}, {on})", p.path));
    }

    let have = if installed.sdks.is_empty() {
        "none".to_string()
    } else {
        installed.sdks.join(", ")
    };
    let mut want = |wanted: String, ok: Option<&String>| match ok {
        Some(sdk) => needs.sdk.push(format!("{wanted}: installed {sdk}")),
        None => {
            needs.sdk.push(wanted.clone());
            needs.missing.push(format!(
                "{wanted} is not installed (installed: {have}). The old app cannot be built. \
                     Nothing was downloaded."
            ));
        }
    };
    let global = files
        .iter()
        .find(|(p, _)| p == "global.json")
        .and_then(|(_, t)| {
            let json: serde_json::Value = serde_json::from_str(&without_comments(t)).ok()?;
            let sdk = json.get("sdk")?;
            let version = sdk.get("version")?.as_str()?.to_string();
            let roll = sdk.get("rollForward").and_then(|r| r.as_str());
            Some((version, roll.unwrap_or("patch").to_string()))
        });
    if let Some((version, roll)) = &global {
        let ok = installed
            .sdks
            .iter()
            .rev()
            .find(|h| sdk_ok(version, roll, h));
        want(format!(".NET SDK {version} or newer (global.json)"), ok);
    }
    let targets: BTreeSet<&str> = used
        .iter()
        .flat_map(|p| p.frameworks.iter().map(String::as_str))
        .collect();
    for target in targets {
        // `net8.0` and later; `netstandard` builds with any SDK.
        let Some(number) = target.strip_prefix("net").and_then(|v| v.split_once('.')) else {
            continue;
        };
        let Ok(major) = number.0.parse::<u32>() else {
            continue;
        };
        let ok = installed
            .sdks
            .iter()
            .rev()
            .find(|h| h.split('.').next().and_then(|m| m.parse::<u32>().ok()) >= Some(major));
        // Already said by the `global.json` line.
        let named = global.as_ref().is_some_and(|(v, _)| {
            v.split('.').next().and_then(|m| m.parse::<u32>().ok()) >= Some(major)
        });
        if ok.is_none() && !named {
            want(format!(".NET SDK {major} or newer (target {target})"), None);
        } else if global.is_none() {
            want(format!(".NET SDK {major} or newer (target {target})"), ok);
        }
    }
    if files.iter().any(|(p, _)| lower(p) == "package.json") {
        needs.sdk.push("Node.js (package.json)".to_string());
        if !installed.node {
            needs
                .missing
                .push("Node.js is not installed; the web page part cannot be built.".to_string());
        }
    }

    let mut cleared = false;
    let mut stores: Vec<(String, String)> = Vec::new();
    for (_, text) in files.iter().filter(|(p, _)| lower(p) == "nuget.config") {
        let xml = without_xml_comments(text);
        let mut inside = false;
        for tag in tags(&xml) {
            match tag.name {
                "packageSources" => inside = true,
                "/packageSources" => inside = false,
                "clear" if inside => cleared = true,
                "add" if inside => {
                    if let (Some(key), Some(value)) = (tag.attribute("key"), tag.attribute("value"))
                    {
                        stores.push((key.to_string(), bare(value)));
                    }
                }
                _ => {}
            }
        }
    }
    for (path, text) in &files {
        if path.ends_with(".csproj") || path.ends_with(".props") {
            for tag in tags(&without_xml_comments(text)) {
                if tag.name == "RestoreSources" || tag.name == "RestoreAdditionalProjectSources" {
                    let urls = tag
                        .text
                        .split(';')
                        .filter(|u| !u.is_empty() && !u.starts_with("$("));
                    stores.extend(urls.map(|u| (bare(u), bare(u))));
                }
            }
        }
    }
    if !projects.is_empty() && (!cleared || stores.iter().any(|(_, u)| public(u))) {
        needs
            .stores
            .push("nuget.org (public, nothing to set up)".to_string());
    }
    for (name, url) in stores {
        if public(&url) || needs.private_stores.contains(&name) {
            continue;
        }
        if let Some((_, rest)) = url.split_once("://") {
            let host = rest.split(['/', ':']).next().unwrap_or_default();
            if !needs.other_hosts.iter().any(|h| h == host) {
                needs.other_hosts.push(host.to_string());
            }
        }
        needs.stores.push(format!("{name} (private): {url}"));
        needs.private_stores.push(name);
    }

    let packages: BTreeSet<&str> = used
        .iter()
        .flat_map(|p| p.packages.iter().map(String::as_str))
        .collect();
    let databases: BTreeSet<&str> = packages.iter().filter_map(|p| database(p)).collect();
    needs.databases = databases.iter().map(|d| (*d).to_string()).collect();
    needs.services = packages
        .iter()
        .filter_map(|p| Some(format!("{}: {p}", service(p)?)))
        .collect();

    let skipped: Vec<&str> = projects
        .iter()
        .filter(|p| p.test)
        .map(|p| folder(&p.path))
        .filter(|f| !f.is_empty())
        .collect();
    let in_use = |p: &str| !skipped.iter().any(|f| p.starts_with(&format!("{f}/")));
    let mut values = BTreeMap::new();
    for (path, text) in &files {
        if !in_use(path) || !lower(path).starts_with("appsettings") {
            continue;
        }
        let text = without_comments(text.trim_start_matches('\u{feff}'));
        if let Ok(json) = serde_json::from_str(&text) {
            flatten(&json, "", &mut values);
        }
    }
    let values: BTreeMap<String, bool> = values
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .collect::<BTreeMap<_, _>>();
    let mut wanted = BTreeSet::new();
    let code: Vec<String> = files
        .iter()
        .filter(|(path, _)| path.ends_with(".cs") && in_use(path))
        .map(|(_, text)| without_comments(text))
        .collect();
    for code in &code {
        reads(code, &mut wanted);
    }
    let connection = |key: &str| {
        let (first, name) = key.split_once(':')?;
        (first.eq_ignore_ascii_case("ConnectionStrings") && !name.contains(':'))
            .then(|| name.to_ascii_lowercase())
    };
    let mut connections: BTreeSet<String> = values
        .keys()
        .chain(&wanted)
        .filter_map(|key| connection(key))
        .collect();
    named_in_code(&code, &mut needs, &mut connections);
    connections.retain(|name| setting(name));
    needs.connections = connections.into_iter().collect();
    let filled = |k: &str| values.get(&k.to_ascii_lowercase()) == Some(&true);
    let own = ["ASPNETCORE_", "DOTNET_"];
    needs.settings = wanted
        .into_iter()
        .filter(|k| !filled(k) && !own.iter().any(|p| k.starts_with(p)))
        .collect();

    if let Some((_, text)) = files
        .iter()
        .find(|(p, _)| p == ".template.config/template.json")
    {
        needs.template = template(text);
    }
    Ok(needs)
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    /// A database that only the code names is given the box's own file too.
    #[test]
    fn a_connection_named_in_code_is_found_also_behind_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in [
            (
                "App/App.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk.Web"></Project>"#,
            ),
            (
                "App/Program.cs",
                r#"var provider = configuration["Database:Provider"] ?? "sqlite";
                var connection = configuration.GetConnectionString("Made")
                    ?? configuration["Made_ConnectionString"];
                options.UseSqlite(connection ?? "Data Source=made.db");
                var other = builder.Configuration.GetConnectionString(Names.Other);
                var third = configuration["ConnectionStrings:Third"] ?? "x";
                var odd = configuration.GetConnectionString("a b\n=c");"#,
            ),
            (
                "Shared/Names.cs",
                r#"public static class Names { public const string Other = "SecondDb"; }"#,
            ),
        ] {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let needs = look(dir.path(), &Installed::default()).unwrap();
        assert_eq!(needs.connections, ["made", "seconddb", "third"]);
        assert_eq!(needs.connection_keys, ["Made_ConnectionString"]);
        assert_eq!(needs.provider_keys, ["Database:Provider"]);
    }
}
