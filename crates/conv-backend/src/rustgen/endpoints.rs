//! Route mappings of minimal APIs: their stubs and routes (rule book 2.13 and
//! 2.15).

use std::collections::BTreeSet;

use conv_core::model::{
    Diagnostic, Location, Outcome, OutputFile, Part, Plan, RouteAccess, Symbol, SymbolKind,
};
use conv_core::report::{NOT_CONVERTED, NOT_READ};
use serde::Deserialize;

use super::ident::allow_lint;
use super::layout::{Layout, marked};
use super::routes::{Route, Verb, routes_file_with};
use super::stub::{clean, origin};
use conv_core::llm::hide_quoted;

/// The text of a C# string literal; `None` for anything else.
fn literal(text: &str) -> Option<String> {
    if let Some(raw) = text.strip_prefix("\"\"\"") {
        let inner = raw.strip_suffix("\"\"\"")?;
        return (!inner.contains("\"\"\"")).then(|| inner.to_owned());
    }
    if let Some(verbatim) = text.strip_prefix("@\"") {
        let inner = verbatim.strip_suffix('"')?;
        let lone = inner.replace("\"\"", "").contains('"');
        return (!lone).then(|| inner.replace("\"\"", "\""));
    }
    let mut chars = text.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            // Other escapes make no sense in a route.
            '\\' => out.push(chars.next().filter(|c| matches!(c, '\\' | '"'))?),
            _ => out.push(c),
        }
    }
    Some(out)
}

/// The segments of a route template. A `/` inside `{..}` does not split, and
/// `{{` `}}` are escaped braces.
fn segments(template: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.peek() == Some(&c) => {
                chars.next();
                current.extend([c, c]);
                continue;
            }
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => {
                found.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    found.push(current);
    found.retain(|s| !s.is_empty());
    found
}

enum Segment {
    Text(String),
    /// `optional` also for a catch-all, which matches nothing too.
    Parameter {
        catch_all: bool,
        optional: bool,
    },
}

fn segment(text: &str) -> Result<Segment, &'static str> {
    let inner = text.strip_prefix('{').and_then(|t| t.strip_suffix('}'));
    let single = inner.filter(|i| !i.replace("{{", "").replace("}}", "").contains(['{', '}']));
    if let Some(inner) = single {
        let catch_all = inner.starts_with('*');
        let inner = inner.trim_start_matches('*');
        let name = inner.split([':', '=', '?']).next().unwrap_or_default();
        if name.is_empty() {
            return Err("a parameter has no name");
        }
        let optional = catch_all || inner.ends_with('?') || inner.contains('=');
        return Ok(Segment::Parameter {
            catch_all,
            optional,
        });
    }
    if text.contains(['{', '}']) {
        Err("a segment mixes a parameter or a brace with text")
    } else if text.starts_with([':', '*']) {
        Err("a segment starts with `:` or `*`")
    } else {
        Ok(Segment::Text(text.to_owned()))
    }
}

/// The Axum paths of the templates joined: one, and one less segment for each
/// optional parameter at the end. Constraints are dropped.
fn axum_paths(templates: &[String]) -> Result<Vec<String>, &'static str> {
    let mut written = Vec::new();
    let mut required = 0;
    let all: Vec<String> = templates.iter().flat_map(|t| segments(t)).collect();
    for (n, text) in all.iter().enumerate() {
        let (part, optional) = match segment(text)? {
            Segment::Text(text) => (text, false),
            Segment::Parameter {
                catch_all,
                optional,
            } => {
                if catch_all && n + 1 != all.len() {
                    return Err("a catch-all is not the last segment");
                }
                let star = if catch_all { "*" } else { "" };
                (format!("{{{star}p{n}}}"), optional)
            }
        };
        written.push(part);
        if !optional {
            required = written.len();
        }
    }
    Ok((required..=written.len())
        .rev()
        .map(|n| format!("/{}", written[..n].join("/")))
        .collect())
}

/// `MapGroup(..)` prefixes and the route, decoded.
fn templates(endpoint: &Symbol) -> Option<Vec<String>> {
    let prefixes = endpoint.attributes.iter().map(|a| {
        a.strip_prefix("MapGroup(")
            .and_then(|a| a.strip_suffix(')'))
            .unwrap_or(a)
    });
    let route = endpoint.name.split_once(' ').map_or("", |(_, route)| route);
    prefixes.chain([route]).map(literal).collect()
}

fn verb(endpoint: &Symbol) -> Verb {
    match endpoint.name.split(' ').next() {
        Some("MapPost") => Verb::Post,
        Some("MapPut") => Verb::Put,
        Some("MapDelete") => Verb::Delete,
        Some("MapPatch") => Verb::Patch,
        _ => Verb::Get,
    }
}

/// The handler of one route mapping: it answers 501.
fn handler(path: &str, symbol: &Symbol, name: &str) -> Part {
    let mapping = symbol.attributes.iter().chain([&symbol.name]);
    let mapping: Vec<&str> = mapping.map(String::as_str).collect();
    // No string of the source in a comment: the route is in the router.
    let mapping = hide_quoted(&clean(&mapping.join(" ")).replace('\n', " "));
    let text = format!(
        "{}// | {mapping}\n{}async fn {name}() -> crate::conv_runtime::AppResult<axum::response::Response> {{\n    Err(crate::conv_runtime::AppError::not_converted(\"BE-X013\"))\n}}\n",
        origin("BE-X013", path, symbol),
        allow_lint(name).unwrap_or_default(),
    );
    Part::function(symbol.id.clone(), text.clone(), text)
}

/// The setting that holds the route mappings read over the whole project.
pub const MAPPED: &str = "mapped";

/// The parts of that reading the router needs.
#[derive(Default, Deserialize)]
struct Table {
    routes: Vec<Mapped>,
    framework: Vec<Added>,
}

#[derive(Deserialize)]
struct Mapped {
    verb: String,
    path: String,
    templates: Vec<String>,
    unknown: Option<String>,
    handler: String,
    lambda: bool,
    file: String,
    line: u32,
    call: (usize, usize),
}

#[derive(Deserialize)]
struct Added {
    what: String,
    path: String,
    file: String,
    line: u32,
    #[serde(default)]
    prefix: Option<Vec<String>>,
}

/// The setting of a program that answers any origin, header and method.
pub(crate) const CORS: &str = "cors";

/// The names of `AllowedHosts`, joined by `;`, where it names any.
pub(crate) const HOSTS: &str = "hosts";

fn table(plan: &Plan) -> Option<Table> {
    let mut kept = plan.files.iter().filter_map(|f| f.settings.get(MAPPED));
    serde_json::from_str(kept.next()?).ok()
}

impl Mapped {
    fn verb(&self) -> Verb {
        match self.verb.as_str() {
            "GET" => Verb::Get,
            "POST" => Verb::Post,
            "PUT" => Verb::Put,
            "DELETE" => Verb::Delete,
            "PATCH" => Verb::Patch,
            "HEAD" => Verb::Head,
            "OPTIONS" => Verb::Options,
            _ => Verb::Any,
        }
    }

    /// The Axum paths, or why there is none.
    fn paths(&self) -> Result<Vec<String>, String> {
        match &self.unknown {
            Some(why) => Err(format!("not known: {why}")),
            None => axum_paths(&self.templates).map_err(str::to_owned),
        }
    }

    fn access(&self, why: String) -> RouteAccess {
        RouteAccess {
            verb: self.verb.clone(),
            path: self.path.clone(),
            file: self.file.clone(),
            line: self.line,
            open: false,
            why,
            reach: None,
            around: Vec::new(),
        }
    }

    fn told(&self, code: &str, message: String) -> Diagnostic {
        let mut told = Diagnostic::coded(code, message);
        told.location = Some(Location {
            path: self.file.clone(),
            line: self.line,
            column: 1,
        });
        told
    }
}

/// What `MapIdentityApi<T>()` adds under its group, from ASP.NET Core 10:
/// https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Identity/Core/src/IdentityApiEndpointRouteBuilderExtensions.cs
const IDENTITY: [(&str, &str); 10] = [
    ("POST", "register"),
    ("POST", "login"),
    ("POST", "refresh"),
    ("GET", "confirmEmail"),
    ("POST", "resendConfirmationEmail"),
    ("POST", "forgotPassword"),
    ("POST", "resetPassword"),
    ("POST", "manage/2fa"),
    ("GET", "manage/info"),
    ("POST", "manage/info"),
];

/// The addresses of a group the framework maps itself, where its prefix is
/// known: registered as mappings of the source are, to answer 501.
fn added_routes(table: &Table) -> impl Iterator<Item = Mapped> + '_ {
    let identity = table.framework.iter().filter_map(|added| {
        let prefix = added.prefix.as_ref()?;
        Some((added, prefix))
    });
    identity.flat_map(|(added, prefix)| {
        IDENTITY.iter().map(move |(verb, address)| {
            let mut templates = prefix.clone();
            templates.push((*address).to_owned());
            let path: Vec<&str> = templates
                .iter()
                .flat_map(|t| t.split('/'))
                .filter(|p| !p.is_empty())
                .collect();
            Mapped {
                verb: (*verb).to_owned(),
                path: format!("/{}", path.join("/")),
                templates,
                unknown: None,
                handler: added.what.clone(),
                lambda: false,
                file: added.file.clone(),
                line: added.line,
                call: (0, 0),
            }
        })
    })
}

const REGISTERED: &str = "a route mapping: registered, answers 501 (BE-X013)";

/// The stub of a mapping that names its handler: it is no function of its own.
fn registration(route: &Mapped, taken: &mut BTreeSet<String>) -> (String, Part) {
    let slug: String = format!("{} {}", route.verb, route.path)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    let slug: Vec<&str> = slug.split_whitespace().take(12).collect();
    let base = format!("found_{}", slug.join("_"));
    let mut name = base.clone();
    let mut n = 1;
    while !taken.insert(name.clone()) {
        n += 1;
        name = format!("{base}_{n}");
    }
    let what = clean(&format!(
        "{} {} -> {} ({} line {})",
        route.verb, route.path, route.handler, route.file, route.line
    ))
    .replace('\n', " ");
    let text = format!(
        "// BE-X013: not converted.\n// | {what}\nasync fn {name}() -> crate::conv_runtime::AppResult<axum::response::Response> {{\n    Err(crate::conv_runtime::AppError::not_converted(\"BE-X013\"))\n}}\n"
    );
    (name, Part::fixed(text))
}

/// `src/conv_routes.rs` with the routes of the controllers and every route
/// mapping of the plan: use it in place of `routes_file`, so that neither set
/// is lost. `uses` and `controllers` are as for `routes_file`; no controllers
/// is valid. A mapping that cannot be routed keeps its handler (`BE-X009`).
pub fn router_file(plan: &Plan, uses: &[String], controllers: Vec<Route>) -> Outcome<OutputFile> {
    router_with(plan, uses, controllers, &BTreeSet::new()).0
}

/// [`router_file`], and what the report says of each mapping: registered,
/// not read, or found and not converted. None of them is open.
pub fn router_with(
    plan: &Plan,
    uses: &[String],
    controllers: Vec<Route>,
    // Mappings the caller wrote a handler for and tells itself.
    told: &BTreeSet<(String, (usize, usize))>,
) -> (Outcome<OutputFile>, Vec<RouteAccess>) {
    let layout = Layout::new(plan);
    let mut files: Vec<_> = plan.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut endpoints: Vec<(&str, &Symbol)> = files
        .iter()
        .flat_map(|f| f.symbols.iter().map(move |s| (f.path.as_str(), s)))
        .filter(|(_, s)| s.kind == SymbolKind::Endpoint)
        .collect();
    endpoints.sort_by_key(|(_, s)| marked(s));

    let shape = |verb: Verb, path: &str| (verb, path.trim_start_matches('/').to_lowercase());
    let mut taken: BTreeSet<(Verb, String)> =
        controllers.iter().map(|r| shape(r.verb, &r.path)).collect();
    let mut routes = controllers;
    let mut unrouted = Vec::new();
    let mut diagnostics = Vec::new();
    let read = table(plan);
    let symbols: BTreeSet<(&str, (usize, usize))> = endpoints
        .iter()
        .map(|(file, s)| (*file, (s.span.start_byte, s.span.end_byte)))
        .collect();
    let mut names: BTreeSet<String> = routes.iter().map(|r| r.handler.clone()).collect();
    for (file, symbol) in endpoints {
        let Some(name) = layout.handler_name(&symbol.id) else {
            continue;
        };
        let part = handler(file, symbol, name);
        names.insert(name.to_owned());
        // With the project read, only that says the prefixes of a mapping.
        let paths = match &read {
            Some(table) => {
                let span = (symbol.span.start_byte, symbol.span.end_byte);
                let found: Vec<&Mapped> = table
                    .routes
                    .iter()
                    .filter(|r| r.lambda && r.file == file && r.call == span)
                    .collect();
                if found.is_empty() {
                    Err("the mapping was not followed".to_owned())
                } else {
                    found
                        .iter()
                        .map(|r| r.paths())
                        .collect::<Result<Vec<_>, _>>()
                        .map(|all| all.concat())
                }
            }
            None => match templates(symbol) {
                Some(templates) => axum_paths(&templates).map_err(str::to_owned),
                None => Err("the route or a prefix is not a string literal".to_owned()),
            },
        };
        let verb = verb(symbol);
        let mut paths = paths.unwrap_or_else(|why| {
            let message = format!("{}: not routed, {why}", symbol.name);
            let mut d = Diagnostic::coded("BE-X009", message);
            d.symbol = Some(symbol.id.clone());
            d.location = Some(Location {
                path: file.to_owned(),
                line: symbol.span.start_line,
                column: 1,
            });
            diagnostics.push(d);
            Vec::new()
        });
        // What is not compiled takes no route from what is (rule 2.16).
        if marked(symbol) {
            paths.retain(|p| !taken.contains(&shape(verb, p)));
        } else {
            taken.extend(paths.iter().map(|p| shape(verb, p)));
        }
        if paths.is_empty() {
            unrouted.push(part.clone());
        }
        routes.extend(paths.into_iter().map(|path| Route {
            path,
            verb,
            handler: name.to_owned(),
            part: part.clone(),
        }));
    }
    let mut access = Vec::new();
    if let Some(table) = &read {
        let added: Vec<Mapped> = added_routes(table).collect();
        let written = table.routes.iter().map(|r| (r, false));
        for (route, by_framework) in written.chain(added.iter().map(|r| (r, true))) {
            if !by_framework && told.contains(&(route.file.clone(), route.call)) {
                continue;
            }
            let paths = route.paths();
            let mut listed = route.access(match &paths {
                Ok(_) => REGISTERED.to_owned(),
                Err(why) => format!("{NOT_READ}: {why}"),
            });
            // Listed by address but, as every set the framework adds, not
            // counted as an address of the source (no verb of its own).
            if by_framework {
                listed.path = format!("{} {}", listed.verb, listed.path);
                listed.verb = String::new();
            }
            access.push(listed);
            // A lambda with a symbol of its own is routed and told above.
            if route.lambda && symbols.contains(&(route.file.as_str(), route.call)) {
                continue;
            }
            let what = format!("route {} {} ({})", route.verb, route.path, route.handler);
            match paths {
                Ok(paths) => {
                    let (name, part) = registration(route, &mut names);
                    let message = format!("{what}: registered, answers 501");
                    diagnostics.push(route.told("BE-X013", message));
                    routes.extend(paths.into_iter().map(|path| Route {
                        path,
                        verb: route.verb(),
                        handler: name.clone(),
                        part: part.clone(),
                    }));
                }
                Err(why) => {
                    let message = format!("{what}: {NOT_READ}: {why}");
                    diagnostics.push(route.told("BE-X009", message));
                }
            }
        }
        // A group whose addresses are listed above is not named again.
        for added in table.framework.iter().filter(|a| a.prefix.is_none()) {
            let (path, why) = if added.path.is_empty() {
                let why = "a user interface is outside an API conversion";
                (added.what.clone(), why)
            } else {
                let path = format!("{} at {}", added.what, added.path);
                (path, "routes added by the framework")
            };
            access.push(RouteAccess {
                verb: String::new(),
                path,
                file: added.file.clone(),
                line: added.line,
                open: false,
                why: format!("{NOT_CONVERTED}: {why}"),
                reach: None,
                around: Vec::new(),
            });
        }
    }
    let cors = plan.files.iter().any(|f| f.settings.contains_key(CORS));
    let hosts: Vec<String> = plan
        .files
        .iter()
        .find_map(|f| f.settings.get(HOSTS))
        .map(|kept| kept.split(';').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut out = routes_file_with(uses, routes, cors, &hosts);
    for part in unrouted {
        out.value.parts.extend([Part::fixed("\n"), part]);
    }
    diagnostics.append(&mut out.diagnostics);
    let out = Outcome {
        value: out.value,
        diagnostics,
    };
    (out, access)
}

#[cfg(test)]
mod tests {
    use super::{axum_paths, literal};

    fn paths(templates: &[&str]) -> Result<Vec<String>, &'static str> {
        axum_paths(
            &templates
                .iter()
                .map(|t| (*t).to_owned())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn templates_become_axum_paths() {
        let ok = |t: &[&str], p: &[&str]| {
            assert_eq!(paths(t).unwrap(), p, "{t:?}");
        };
        ok(&["/"], &["/"]);
        ok(&["/todos", "/"], &["/todos"]);
        ok(&["api/", "/{id:int}/x/"], &["/api/{p1}/x"]);
        ok(&[r"/{x:regex(^\d{{3}}/$)}"], &["/{p0}"]);
        ok(&["/a/{b?}/{c=1}"], &["/a/{p1}/{p2}", "/a/{p1}", "/a"]);
        ok(&["/f/{**rest}"], &["/f/{*p1}", "/f"]);
        ok(&["{*rest}"], &["/{*p0}", "/"]);
        let bad = [
            "/{a}.json",
            "/{a}-{b}",
            "/x{a}",
            "/{*a}/b",
            "/{}",
            "/:a",
            "/*a",
            "/{{a}}",
        ];
        for bad in bad {
            assert!(paths(&[bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_string_literals_are_read() {
        assert_eq!(literal(r#""/a\\b\"""#).as_deref(), Some("/a\\b\""));
        assert_eq!(literal(r#"@"/a""b\""#).as_deref(), Some("/a\"b\\"));
        assert_eq!(literal(r#""""/a"b""""#).as_deref(), Some("/a\"b"));
        let others = [
            "pattern",
            r#"$"/{x}""#,
            r#""/a" + "b""#,
            r#""/a" + b"#,
            "\"",
            r#""\n""#,
        ];
        for other in others {
            assert_eq!(literal(other), None, "{other}");
        }
    }
}
