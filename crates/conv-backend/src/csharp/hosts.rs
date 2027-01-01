//! A solution with several start-up programs (rule book 2.13k). Each program
//! is its own process: its `Program.cs`, the projects it is built from by
//! `ProjectReference`, their settings. One of them becomes the new app. Where
//! this cannot be proven from the build files nothing is split, and the whole
//! solution is judged as one.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Detection, Diagnostic, Project, Severity, SourceFile};

use super::detect::{self, CsProj, Projects, extension};
use super::{mapped, msbuild};

/// The setting on the `Program.cs` of the converted program: it becomes
/// `main.rs` (read by `rustgen/layout.rs` under the same name).
pub(super) const MAIN: &str = "main_program";
/// The sign, for the report, of a program in front that is not in the folder.
pub(super) const BEHIND_FACT: &str = "behind_front";
/// Build files that could bring in source which no `ProjectReference` names.
const BUILD: &[&str] = &[
    "csproj",
    "props",
    "targets",
    "rsp",
    "user",
    "shproj",
    "projitems",
];
const SHARED: &[&str] = &["<import", "link=", "<link>", "<reference "];
/// Code that loads or adds another assembly while the program runs.
const LOADS: &[&str] = &[
    "Assembly.Load",
    "LoadFrom",
    "LoadFile",
    "AssemblyLoadContext",
    "AddApplicationPart",
    "ApplicationPartManager",
];

/// What only a program that forwards requests holds: the reverse proxy
/// packages and their calls.
const PROXIES: &[&str] = &[
    "ReverseProxy",
    "HttpForwarder",
    "MapForwarder",
    "Ocelot",
    "ProxyKit",
    "RunProxy",
    "AspNetCore.Proxy",
    "HttpProxyAsync",
    "Yarp",
    "UseProxyToSpaDevelopmentServer",
];
/// What sends a request on. A program that answers requests and has one of
/// these cannot be told not to forward them.
const SENDS: &[&str] = &[
    "HttpClient",
    "HttpMessageInvoker",
    "SocketsHttpHandler",
    "WebRequest",
    "WebClient",
    "RestClient",
    "RestService.For",
    "AddRefitClient",
    "GrpcChannel",
    "AddGrpcClient",
    "TcpClient",
    "ClientWebSocket",
    "System.Net.Sockets",
    "UdpClient",
    "QuicConnection",
    "System.IO.Pipes",
    "Process.Start",
    "ProcessStartInfo",
    "HubConnection",
];
/// Packages, with what is under their names, that send no request on by
/// themselves. A program that answers requests and has any other one is not
/// wholly known: a list of the words that send can never be whole.
const QUIET: &[&str] = &[
    "Ardalis",
    "Asp.Versioning",
    "AutoMapper",
    "BCrypt.Net-Next",
    "coverlet",
    "Dapper",
    "FluentValidation",
    "Hellang.Middleware.ProblemDetails",
    "MediatR",
    "Microsoft.AspNetCore",
    "Microsoft.Data",
    "Microsoft.EntityFrameworkCore",
    "Microsoft.Extensions",
    "Microsoft.IdentityModel",
    "Microsoft.NET.ILLink",
    "Microsoft.OpenApi",
    "Microsoft.VisualStudio",
    "Newtonsoft.Json",
    "NLog",
    "Npgsql",
    "NSwag.AspNetCore",
    "Pomelo.EntityFrameworkCore.MySql",
    "Scalar.AspNetCore",
    "Serilog",
    "SonarAnalyzer.CSharp",
    "StyleCop.Analyzers",
    "Swashbuckle",
    "System.IdentityModel.Tokens.Jwt",
];
/// Items that bring in code, or make a client, that is not in the folder.
const BRINGS: &[&str] = &[
    "<Reference ",
    "<OpenApiReference",
    "<OpenApiProjectReference",
    "<ServiceReference",
    "<Protobuf",
    "<COMReference",
    "<NativeReference",
];
/// How a program that is not a web project may still answer requests.
const SERVES: &[&str] = &[
    "WebApplication",
    "WebHost",
    "UseKestrel",
    "HttpListener",
    "TcpListener",
];
/// A header that a program in front writes, or the code that reads it.
const BEHIND: &[&str] = &["UseForwardedHeaders", "ForwardedHeaders", "X-Forwarded-"];

pub(super) struct Split {
    /// The project file of the program that becomes the new app.
    pub(super) main: String,
    /// Its `Program.cs`.
    pub(super) program: String,
    /// The project files of the other programs.
    pub(super) others: Vec<String>,
    /// What the chosen program is built from: its projects, and what belongs
    /// to no other project.
    pub(super) view: Project,
    /// Source files whose routes are not the chosen program's alone, with why.
    pub(super) elsewhere: BTreeMap<String, String>,
}

struct Host<'a> {
    project: &'a str,
    program: &'a str,
    /// The project files it is built from, itself among them.
    built: BTreeSet<&'a str>,
}

fn projects_of(project: &Project) -> Projects<'_> {
    let mut projects: Projects<'_> = BTreeMap::new();
    for file in &project.files {
        if extension(&file.path) == "csproj" && !detect::is_build_output(&file.path) {
            let read = detect::read_project(file);
            let folder = detect::folder(&file.path);
            projects.entry(folder).or_default().push(read);
        }
    }
    projects
}

/// The project files `from` is built from by `ProjectReference`, itself among
/// them.
fn built_from<'a>(all: &BTreeMap<&'a str, &CsProj<'a>>, from: &str) -> BTreeSet<&'a str> {
    let mut reached = BTreeSet::new();
    let mut work = vec![from.to_owned()];
    while let Some(next) = work.pop() {
        if let Some(one) = all.get(next.as_str())
            && reached.insert(one.path)
        {
            work.extend(one.references.iter().cloned());
        }
    }
    reached
}

fn every<'p, 'a>(projects: &'p Projects<'a>) -> BTreeMap<&'a str, &'p CsProj<'a>> {
    projects.values().flatten().map(|p| (p.path, p)).collect()
}

fn worker(project: &Project, one: &str) -> bool {
    let sdk = |f: &SourceFile| f.path == one && f.text.contains("Microsoft.NET.Sdk.Worker");
    project.files.iter().any(sdk)
}

/// Why another program may be a door in front of the converted one, if one
/// may: a login it does is not in the new app. `main` is the project file of
/// the converted program; without a split, the only web program.
pub(super) fn front(project: &Project, main: Option<&str>) -> Option<String> {
    let projects = projects_of(project);
    let all = every(&projects);
    let main = main.or_else(|| {
        let sdk = |path: &str| {
            let mut files = project.files.iter();
            files.any(|f| f.path == path && f.text.contains("Microsoft.NET.Sdk.Web"))
        };
        let mut apps = all
            .values()
            .filter(|p| !p.test && p.web.is_some() && (p.executable || sdk(p.path)));
        let one = apps.next()?;
        apps.next().is_none().then_some(one.path)
    })?;
    let own = built_from(&all, main);
    for one in all.values() {
        let runs = one.web.is_some() || one.executable || one.aspire || worker(project, one.path);
        // A test project is told by its test framework: a name alone would let
        // a gateway called `Edge.Test` through.
        let marked = one.test
            && project.files.iter().any(|f| {
                f.path == one.path && detect::TEST_MARKS.iter().any(|m| f.text.contains(m))
            });
        if marked || one.browser || !runs || own.contains(one.path) {
            continue;
        }
        // An orchestrator runs the others; it is not built from them.
        let built = if one.aspire {
            BTreeSet::from([one.path])
        } else {
            built_from(&all, one.path)
        };
        let files: Vec<&SourceFile> = project
            .files
            .iter()
            .filter(|f| {
                matches!(extension(&f.path).as_str(), "cs" | "csproj")
                    && !detect::is_build_output(&f.path)
                    && detect::owner(&projects, &f.path)
                        .is_some_and(|p| built.contains(p.path) && !p.browser)
            })
            .collect();
        let held = |marks: &[&'static str]| {
            files.iter().find_map(|f| {
                let mark = marks.iter().find(|m| f.text.contains(**m))?;
                Some((*mark, f.path.as_str()))
            })
        };
        let serves = one.web.is_some() || held(SERVES).is_some();
        let found = held(PROXIES)
            .or_else(|| held(SENDS).filter(|_| serves))
            .map(|(mark, file)| (mark.to_owned(), file))
            .or_else(|| unknown(project, &all, &built).filter(|_| serves));
        if let Some((mark, file)) = found {
            return Some(format!(
                "the program `{}` forwards requests, or cannot be told not to (`{mark}` in \
                 {file}): a login it does in front of this one is not in the new app",
                one.path
            ));
        }
    }
    None
}

/// The first part of what a program is built from that is not known: a package
/// outside [`QUIET`], an item of [`BRINGS`], or a referenced project that is
/// not in the folder. Settings added to every project count with it.
fn unknown<'a>(
    project: &'a Project,
    all: &BTreeMap<&str, &CsProj<'_>>,
    built: &BTreeSet<&str>,
) -> Option<(String, &'a str)> {
    let outside = built.iter().find_map(|path| {
        let one = all.get(path)?;
        let gone = one
            .references
            .iter()
            .find(|r| !all.contains_key(r.as_str()))?;
        Some((gone.clone(), *path))
    });
    let part = |f: &'a SourceFile| {
        let shared = matches!(extension(&f.path).as_str(), "props" | "targets");
        if !(built.contains(f.path.as_str()) || shared && !detect::is_build_output(&f.path)) {
            return None;
        }
        let text = detect::without_comments(&f.text);
        let lower = text.to_ascii_lowercase();
        let item = BRINGS
            .iter()
            .find(|m| lower.contains(&m.to_ascii_lowercase()));
        item.map(|m| m.trim_end().to_owned())
            .or_else(|| loud_package(&text))
            .map(|found| (found, f.path.as_str()))
    };
    let found = project.files.iter().find_map(part);
    found.or_else(|| {
        let (gone, by) = outside?;
        let file = project.files.iter().find(|f| f.path == by)?;
        Some((gone, file.path.as_str()))
    })
}

/// The first package a project file asks for that is not in [`QUIET`]. MSBuild
/// takes the names of items and attributes in any case.
fn loud_package(xml: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let tags = ["<packagereference", "<globalpackagereference"];
    let mut starts = tags
        .iter()
        .flat_map(|tag| lower.match_indices(tag).map(|(at, _)| at + tag.len()));
    starts.find_map(|from| {
        // An attribute may hold `>`, never `<`.
        let tag = lower[from..].split('<').next()?;
        let value = tag.match_indices("include").find_map(|(at, word)| {
            let after = tag[at + word.len()..]
                .trim_start()
                .strip_prefix('=')?
                .trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let start = from + tag.len() - after.len() + 1;
            Some(start..start + after[1..].find(quote)?)
        })?;
        let name = xml[value].trim();
        let quiet = QUIET.iter().any(|known| {
            name.get(..known.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(known))
                && matches!(name.as_bytes().get(known.len()), None | Some(b'.'))
        });
        (!quiet).then(|| name.to_owned())
    })
}

/// What shows that something which is not in this folder stands in front of
/// the app, for the report.
pub(super) fn behind(project: &Project) -> Option<String> {
    project.files.iter().find_map(|f| {
        let sign = match extension(&f.path).as_str() {
            "cs" => BEHIND
                .iter()
                .find(|m| f.text.contains(**m))
                .map(|m| format!("`{m}`")),
            "json" if f.text.contains("\"ReverseProxy\"") => {
                Some("a `ReverseProxy` section".to_owned())
            }
            "json" if f.text.contains("Routes\"") && f.text.contains("\"Downstream") => {
                Some("a gateway's `Routes`".to_owned())
            }
            _ => None,
        }?;
        Some(format!(
            "{} has {sign}: something in front of the old app may check who calls. It is not in \
             this app: keep the new app reachable only the way the old one was",
            f.path
        ))
    })
}

pub(super) fn split(project: &Project, found: &Detection) -> Option<Split> {
    let projects = projects_of(project);
    if !closed_by_references(project, &projects) {
        return None;
    }
    let all = every(&projects);
    let owner = |path: &str| detect::owner(&projects, path).map(|p| p.path);
    let mut hosts = Vec::new();
    for one in all.values() {
        let runs = one.web.is_some() || one.executable || worker(project, one.path);
        if one.test || one.aspire || one.browser || !runs {
            continue;
        }
        let program = found.sources.iter().find(|s| {
            let name = s.rsplit('/').next().unwrap_or(s);
            name.eq_ignore_ascii_case("Program.cs") && owner(s) == Some(one.path)
        });
        if let Some(program) = program {
            hosts.push(Host {
                project: one.path,
                program,
                built: built_from(&all, one.path),
            });
        }
    }
    if hosts.len() < 2 {
        return None;
    }
    // The program with routes that are not pages. Two alike: none is chosen.
    let routes: Vec<usize> = hosts
        .iter()
        .map(|host| {
            let alone = |path: &str| {
                owner(path) == Some(host.project)
                    || owner(path).is_some_and(|p| {
                        host.built.contains(p)
                            && hosts.iter().filter(|h| h.built.contains(p)).count() == 1
                    })
            };
            api_routes(project, &found.sources, &alone)
        })
        .collect();
    let most = routes.iter().copied().max().filter(|n| *n > 0)?;
    let mut chosen = routes.iter().enumerate().filter(|(_, n)| **n == most);
    let (at, None) = (chosen.next()?.0, chosen.next()) else {
        return None;
    };
    let main = &hosts[at];
    let mut elsewhere = BTreeMap::new();
    for path in &found.sources {
        let users: Vec<&str> = owner(path).map_or_else(Vec::new, |p| {
            hosts
                .iter()
                .filter(|h| h.built.contains(p))
                .map(|h| h.project)
                .collect()
        });
        let why = match users.as_slice() {
            [one] if *one == main.project => continue,
            [] => "it cannot be told which program runs it".to_owned(),
            [one] => format!("it belongs to the program `{one}`, which is not converted"),
            many => format!(
                "the programs `{}` use it, so what stands around it in each one counts",
                many.join("` and `")
            ),
        };
        elsewhere.insert(path.clone(), why);
    }
    let view = Project {
        root: project.root.clone(),
        files: project
            .files
            .iter()
            .filter(|f| {
                detect::owner(&projects, &f.path)
                    .is_none_or(|p| p.test || main.built.contains(p.path))
            })
            .cloned()
            .collect(),
        skipped: project.skipped.clone(),
    };
    Some(Split {
        main: main.project.to_owned(),
        program: main.program.to_owned(),
        others: hosts
            .iter()
            .filter(|h| h.project != main.project)
            .map(|h| h.project.to_owned())
            .collect(),
        view,
        elsewhere,
    })
}

/// What the report says, from the setting [`MAIN`]: which program the new app
/// is, and which are not.
pub(super) fn told(named: &str) -> Diagnostic {
    let (main, others) = named.split_once('|').unwrap_or((named, ""));
    let text = format!(
        "this solution has several programs: the new app is `{main}`. Not converted into an app \
         of their own, so keep running them from the old code: `{others}`"
    );
    Diagnostic::new(Severity::Warning, text)
}

/// Whether what a project is built from is exactly its folder and the folders
/// of its `ProjectReference`s.
fn closed_by_references(project: &Project, projects: &Projects<'_>) -> bool {
    // One project in a folder, and none inside another's folder.
    let folders: Vec<&str> = projects.keys().copied().collect();
    let nested = folders.iter().any(|outer| {
        folders.iter().any(|inner| {
            inner != outer
                && (outer.is_empty()
                    || inner
                        .strip_prefix(outer)
                        .is_some_and(|rest| rest.starts_with('/')))
        })
    });
    if nested || projects.values().any(|p| p.len() != 1) {
        return false;
    }
    let paths: BTreeSet<&str> = projects.values().flatten().map(|p| p.path).collect();
    let known = projects.values().flatten().all(|one| {
        let written = project
            .files
            .iter()
            .find(|f| f.path == one.path)
            .map_or(0, |f| {
                f.text
                    .to_ascii_lowercase()
                    .matches("<projectreference")
                    .count()
            });
        written == one.references.len() && one.references.iter().all(|r| paths.contains(r.as_str()))
    });
    let above = msbuild::above(project, &folders);
    let build =
        |path: &str| BUILD.contains(&extension(path).as_str()) && !detect::is_build_output(path);
    let brings = |path: &str, text: &str| {
        let lower = text.to_ascii_lowercase();
        matches!(extension(path).as_str(), "shproj" | "projitems")
            || SHARED.iter().any(|mark| lower.contains(mark))
            || compiles(&lower)
            || takes_settings(&lower)
            || (extension(path) != "csproj" && lower.contains("<projectreference"))
    };
    known
        && !project
            .files
            .iter()
            .any(|f| build(&f.path) && brings(&f.path, &f.text))
        && !above.iter().any(|f| {
            f.text.as_ref().map_or(true, |text| {
                !msbuild::NUGET.iter().any(|n| f.path.ends_with(n)) && brings(&f.path, text)
            })
        })
        && !project
            .files
            .iter()
            .any(|f| extension(&f.path) == "cs" && LOADS.iter().any(|mark| f.text.contains(mark)))
}

/// A `Compile` element that adds source; `Remove` and `Update` add none. An
/// attribute may hold `>`, never `<`.
fn compiles(lower: &str) -> bool {
    lower.split("<compile").skip(1).any(|rest| {
        let tag: String = rest
            .split('<')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        tag.contains("include=")
    })
}

/// An item that may bring a settings file of another folder into the program's
/// output: that file would be its own, and the split would drop it.
fn takes_settings(lower: &str) -> bool {
    lower.split('<').skip(1).any(|rest| {
        let tag: String = rest.split_whitespace().collect();
        let item = ["content", "none"].iter().any(|name| {
            tag.strip_prefix(name)
                .is_some_and(|r| r.starts_with("include=") || r.starts_with("update="))
                || (rest.starts_with(name) && tag.contains("include="))
        });
        let away = |value: &str| {
            let out = value.contains("..") || value.contains("$(") || value.contains("@(");
            let settings = value.ends_with(".json") || value.contains('*') || value.contains("@(");
            out && (value.contains("appsettings") || (item && settings))
        };
        tag.split(['"', '\''])
            .skip(1)
            .step_by(2)
            .any(|quoted| quoted.split(';').any(away))
    })
}

/// How many routes that are not pages stand in the files `alone` picks.
fn api_routes(project: &Project, sources: &[String], alone: &dyn Fn(&str) -> bool) -> usize {
    let files: Vec<(&str, &str)> = project
        .files
        .iter()
        .filter(|f| sources.contains(&f.path) && alone(&f.path))
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    let actions: usize = files
        .iter()
        .filter(|(_, text)| text.contains("ApiController") || text.contains("ControllerBase"))
        .map(|(_, text)| {
            [
                "[HttpGet",
                "[HttpPost",
                "[HttpPut",
                "[HttpDelete",
                "[HttpPatch",
            ]
            .iter()
            .map(|verb| text.matches(verb).count())
            .sum::<usize>()
        })
        .sum();
    actions + mapped::read(&files).routes.len()
}

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod tests;
