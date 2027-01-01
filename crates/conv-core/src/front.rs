//! Who answers each address when the converted app stands in front of the old
//! one (PLAN-V2 3.4): the Rust app only an address that is open by the gate
//! and was proven the same, the old app everything else. The gate's part is
//! `report.json` (`front`), the comparison's part is [`Proven`]; the generated
//! `conv_front.rs` reads both. Nothing here opens a route.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::{Report, RouteAccess};
use crate::report::{NOT_READ, is_registered, stops_part_way};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Front {
    /// Why nothing at all may be forwarded; empty when it may.
    pub refused: Vec<String>,
    pub addresses: Vec<Address>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Address {
    pub verb: String,
    pub path: String,
    /// `rust` or `old`, by the gate alone.
    pub side: String,
    pub why: String,
    /// Who answers it, with what the comparison found: [`labelled`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// Below the output folder, beside `report.json`.
pub const PROVEN: &str = "proven.json";

/// What the comparison found of one address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Proven,
    NotProven,
    Different,
    NotTried,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proof {
    pub verb: String,
    /// As `report.json` writes it.
    pub path: String,
    pub state: State,
    /// Requests compared, those answered with content, and those refused.
    pub requests: usize,
    pub answered: usize,
    pub refused: usize,
    pub why: String,
}

/// The list a comparison writes. It can only close: an address answers in Rust
/// if the gate opens it too, and the two stamps are still those of the code.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Proven {
    /// The stamp of the generated `src` and manifest that was compared.
    pub rust: String,
    /// The stamp of the source that was compared, and where it was.
    pub source: String,
    pub source_folder: String,
    pub addresses: Vec<Proof>,
}

/// The parts of an address, a value whatever its name.
pub fn shape(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p.starts_with("{*") {
                "{*}".into()
            } else if p.contains('{') {
                "{}".into()
            } else {
                p.to_ascii_lowercase()
            }
        })
        .collect()
}

pub const RUST_PROVEN: &str = "Rust (proven)";
pub const NOT_PROVEN: &str = "old app: not proven yet";
pub const NOT_CONVERTED: &str = "old app: not converted";
pub const DIFFERS: &str = "old app: gave a different answer";

/// Who answers an address, and why.
pub fn labelled<'a>(address: &'a Address, proven: Option<&'a Proven>) -> (&'static str, &'a str) {
    if address.side != "rust" {
        return (NOT_CONVERTED, &address.why);
    }
    let proof = proven.and_then(|all| {
        all.addresses
            .iter()
            .find(|p| p.verb == address.verb && p.path == address.path)
    });
    match proof {
        Some(p) if p.state == State::Proven => (RUST_PROVEN, &p.why),
        Some(p) if p.state == State::Different => (DIFFERS, &p.why),
        Some(p) => (NOT_PROVEN, &p.why),
        None => (NOT_PROVEN, "it was not compared with the old app"),
    }
}

/// What shows that the source decides by something a front changes.
const CHANGED: [(&str, &[&str]); 5] = [
    // The old app sees every forwarded request come from this computer.
    (
        "being called from this computer",
        &[
            "Hangfire",
            "Elmah",
            "IpRateLimit",
            "AspNetCoreRateLimit",
            "Request.IsLocal",
            ".IsLocal(",
            "IsLocalRequest",
            "IsLoopback",
        ],
    ),
    (
        "the client's address",
        &["RemoteIpAddress", "LocalIpAddress", "RemotePort"],
    ),
    (
        "the host name",
        &[
            "RequireHost",
            "Request.Host",
            "req.Host",
            "Headers[\"Host\"]",
            "Headers.Host",
            "HeaderNames.Host",
            "[Host(",
        ],
    ),
    (
        "forwarded headers",
        &[
            "UseForwardedHeaders",
            "ForwardedHeaders",
            "X-Forwarded",
            "X-Real-IP",
            "X-Original-",
        ],
    ),
    (
        "a client certificate or the Windows login",
        &[
            "ClientCertificate",
            "AddCertificateForwarding",
            "AddCertificate(",
            "CertificateAuthentication",
            "AddNegotiate",
            "NegotiateDefaults",
            "IISDefaults",
            "WindowsIdentity",
            "WindowsPrincipal",
            "windowsAuthentication\": true",
            "windowsAuthentication enabled=\"true\"",
        ],
    ),
];

/// Headers by which a source takes a caller's name or another method, in any
/// case of letters. The front removes them, so such a source would do
/// something else behind it.
const TOLD: [&str; 6] = [
    "usehttpmethodoverride",
    "x-http-method",
    "x-method-override",
    "x-remote-user",
    "x-ms-client-principal",
    "x-ssl-client",
];

/// State one program holds in its memory, which two would not share.
const HELD: [&str; 4] = [
    "IMemoryCache",
    "AddMemoryCache",
    "IDistributedCache",
    "AddSession(",
];
const HELD_STATIC: [&str; 4] = ["Dictionary<", "HashSet<", "Queue<", "List<"];

const MOST_FILES: usize = 20_000;
const LARGEST: u64 = 2 * 1024 * 1024;

#[derive(Default)]
struct Source {
    refused: Vec<String>,
    held: Option<String>,
    files: usize,
}

impl Source {
    fn text(&mut self, file: &str, text: &str) {
        for (what, marks) in CHANGED {
            let found = marks.iter().any(|m| text.contains(m));
            let why = format!("the source may decide by {what} ({file})");
            if found && !self.refused.iter().any(|r| r.contains(what)) {
                self.refused.push(why);
            }
        }
        let small = text.to_ascii_lowercase();
        if TOLD.iter().any(|m| small.contains(m))
            && !self.refused.iter().any(|r| r.contains("identity"))
        {
            let why = "the source may take an identity or another method from a header";
            self.refused.push(format!("{why} ({file})"));
        }
        // A method that returns one is not state; a field ends with `;` or starts a value.
        let field = |line: &str| {
            line.contains("static ")
                && HELD_STATIC.iter().any(|m| line.contains(m))
                && (line.contains('=') || line.trim_end().ends_with(';'))
                && !line.contains("=>")
        };
        if self.held.is_none() && (HELD.iter().any(|m| text.contains(m)) || text.lines().any(field))
        {
            self.held = Some(file.to_owned());
        }
    }

    fn walk(&mut self, root: &Path, folder: &Path) {
        let Ok(entries) = fs::read_dir(folder) else {
            return self.unread(folder);
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            // A link is not followed; `file_type` does not either.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if !["bin", "obj", "node_modules", ".git", "wwwroot"].contains(&name.as_str()) {
                        self.walk(root, &path);
                    }
                }
                Ok(kind) if kind.is_file() => {
                    let read = [".cs", ".config", "launchsettings.json"];
                    let settings = name.starts_with("appsettings") && name.ends_with(".json");
                    if !settings && !read.iter().any(|end| name.ends_with(end)) {
                        continue;
                    }
                    self.files += 1;
                    let small = entry.metadata().is_ok_and(|m| m.len() <= LARGEST);
                    match small.then(|| fs::read(&path)) {
                        Some(Ok(bytes)) if self.files <= MOST_FILES => {
                            let shown = path.strip_prefix(root).unwrap_or(&path);
                            let shown = shown.to_string_lossy().replace(char::is_control, "");
                            self.text(&shown, &String::from_utf8_lossy(&bytes));
                        }
                        _ => return self.unread(&path),
                    }
                }
                _ => {}
            }
        }
    }

    /// What was not read may hold any of it.
    fn unread(&mut self, path: &Path) {
        if self
            .refused
            .iter()
            .all(|r| !r.starts_with("the source could not"))
        {
            let shown = path.to_string_lossy().replace(char::is_control, "");
            self.refused
                .push(format!("the source could not all be read ({shown})"));
        }
    }
}

fn address(route: &RouteAccess, side: &str, why: impl Into<String>) -> Address {
    Address {
        verb: route.verb.clone(),
        path: route.path.clone(),
        side: side.into(),
        why: why.into(),
        label: String::new(),
    }
}

/// The addresses of a web backend, decided; `None` for anything else.
pub fn decide(report: &Report, source: &Path) -> Option<Front> {
    if !report.converter.starts_with("backend-") {
        return None;
    }
    let mut read = Source::default();
    read.walk(source, source);
    Some(sides(&report.routes, read))
}

fn sides(routes: &[RouteAccess], read: Source) -> Front {
    let unread = routes.iter().any(|r| r.why.starts_with(NOT_READ));
    let addresses = routes
        .iter()
        // A page or a framework route has no verb: it is not asked here, and
        // goes to the old app as every other address does.
        .filter(|r| r.path.starts_with('/'))
        .map(|r| {
            if !is_registered(r) || !r.open {
                address(r, "old", &*r.why)
            } else if stops_part_way(r) {
                address(
                    r,
                    "old",
                    "open, but it runs into a part that is not converted",
                )
            } else if let Some(file) = &read.held {
                let why = format!(
                    "the app holds state in memory ({file}), and which addresses share it cannot \
                     be told: all stay together"
                );
                address(r, "old", why)
            } else if unread && r.path.contains('{') {
                let why = "a route could not be read and may stand at the same address";
                address(r, "old", why)
            } else {
                address(r, "rust", &*r.why)
            }
        })
        .collect();
    Front {
        refused: read.refused,
        addresses,
    }
}

/// `report.json` with the key `front` at its end; the rest stays as written.
pub fn added(json: &str, front: &Front) -> String {
    let rest = json.trim_end().strip_suffix('}');
    let front = serde_json::to_string(front).ok();
    match (rest, front) {
        (Some(rest), Some(front)) => format!("{},\n  \"front\": {front}\n}}", rest.trim_end()),
        _ => json.to_owned(),
    }
}

/// One proof for each address of the report from what a comparison found,
/// whose paths name their parameters in their own way. Where more than one
/// entry is an address, the worst counts; where none is, it was not tried.
pub fn proofs(front: &Front, found: &[Proof]) -> Vec<Proof> {
    let worst = |state: State| match state {
        State::Different => 3,
        State::NotProven => 2,
        State::NotTried => 1,
        State::Proven => 0,
    };
    front
        .addresses
        .iter()
        .map(|a| {
            let one = found
                .iter()
                .filter(|p| {
                    p.verb.eq_ignore_ascii_case(&a.verb) && shape(&p.path) == shape(&a.path)
                })
                .max_by_key(|p| worst(p.state));
            let mut proof = one.cloned().unwrap_or_else(|| Proof {
                verb: String::new(),
                path: String::new(),
                state: State::NotTried,
                requests: 0,
                answered: 0,
                refused: 0,
                why: "it was not compared with the old app".into(),
            });
            proof.verb.clone_from(&a.verb);
            proof.path.clone_from(&a.path);
            proof
        })
        .collect()
}

/// `report.json` and `REPORT.md` of the conversion, with what the list says.
pub fn rewritten(json: &str, markdown: &str, proven: &Proven) -> Option<(String, String)> {
    let kept: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut front: Front = serde_json::from_value(kept["front"].clone()).ok()?;
    for address in &mut front.addresses {
        address.label = labelled(address, Some(proven)).0.into();
    }
    let at = json.rfind(",\n  \"front\": ")?;
    let json = added(&format!("{}\n}}", &json[..at]), &front);
    let before = markdown
        .find(HEADING)
        .map_or(markdown, |at| &markdown[..at]);
    Some((json, format!("{before}{}", section(&front, Some(proven)))))
}

/// The first line of the section of `REPORT.md`.
pub const HEADING: &str = "\n## Front to the old app: who answers each address\n\n";

/// The section of `REPORT.md`. Without a list nothing is proven.
pub fn section(front: &Front, proven: Option<&Proven>) -> String {
    let plain = |t: &str| t.replace(['\n', '\r', '`', '|'], " ");
    let rust = front
        .addresses
        .iter()
        .filter(|a| labelled(a, proven).0 == RUST_PROVEN)
        .count();
    let mut out = String::from(HEADING);
    if !front.refused.is_empty() {
        out.push_str("Forwarding is refused for the whole app:\n\n");
        for why in &front.refused {
            out.push_str(&format!("- {}\n", plain(why)));
        }
        return out;
    }
    out.push_str(&format!(
        "With `CONV_OLD_APP` set, {rust} of {} addresses answer in Rust (open and proven the \
         same), the others in the old app; so does every address not listed. A change of the \
         generated code or of the source sends all to the old app. `CONV_FRONT_OLD` sends an \
         address back to the old app.\n\n\
         | Address | Answered by | Asked, with content, refused | Why |\n| --- | --- | --- | --- |\n",
        front.addresses.len()
    ));
    for a in &front.addresses {
        let (label, why) = labelled(a, proven);
        let counts = proven
            .and_then(|all| {
                all.addresses
                    .iter()
                    .find(|p| p.verb == a.verb && p.path == a.path)
            })
            .map_or_else(
                || "-".into(),
                |p| format!("{}, {}, {}", p.requests, p.answered, p.refused),
            );
        out.push_str(&format!(
            "| `{} {}` | {label} | {counts} | {} |\n",
            plain(&a.verb),
            plain(&a.path),
            plain(why)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stamp;

    fn route(verb: &str, path: &str, open: bool, why: &str) -> RouteAccess {
        RouteAccess {
            verb: verb.into(),
            path: path.into(),
            file: "A.cs".into(),
            line: 1,
            open,
            why: why.into(),
            reach: None,
            around: Vec::new(),
        }
    }

    fn found(files: &[(&str, &str)]) -> Source {
        let mut source = Source::default();
        for (file, text) in files {
            source.text(file, text);
        }
        source
    }

    #[test]
    fn only_an_open_address_is_answered_in_rust() {
        let routes = [
            route("GET", "/a", true, "no guard"),
            route("POST", "/a", false, "closed for a reason"),
            route(
                "",
                " UseSwagger at /",
                false,
                "found, not converted: routes",
            ),
        ];
        let front = sides(&routes, Source::default());
        let sides: Vec<&str> = front.addresses.iter().map(|a| a.side.as_str()).collect();
        assert_eq!(sides, ["rust", "old"]);
        assert!(front.refused.is_empty());
        let json = added("{\n  \"a\": 1\n}", &front);
        let read: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(read["front"]["addresses"][0]["side"], "rust", "{json}");
        let said = section(&front, None);
        assert!(said.contains("0 of 2 addresses answer in Rust"), "{said}");
        assert!(
            said.contains("| `POST /a` | old app: not converted | - | closed for a reason |"),
            "{said}"
        );
    }

    #[test]
    fn rust_answers_only_what_is_open_and_proven() {
        let front = sides(
            &[
                route("GET", "/a/{p1}", true, ""),
                route("GET", "/b", true, ""),
                route("GET", "/c", true, ""),
                route("GET", "/d", false, "closed"),
            ],
            Source::default(),
        );
        let proof = |path: &str, state| Proof {
            verb: "GET".into(),
            path: path.into(),
            state,
            requests: 3,
            answered: 1,
            refused: 2,
            why: "said".into(),
        };
        // A proof of a closed address opens nothing.
        let proven = Proven {
            addresses: vec![
                proof("/a/{p1}", State::Proven),
                proof("/b", State::Different),
                proof("/d", State::Proven),
            ],
            ..Proven::default()
        };
        let labels: Vec<&str> = front
            .addresses
            .iter()
            .map(|a| labelled(a, Some(&proven)).0)
            .collect();
        assert_eq!(labels, [RUST_PROVEN, DIFFERS, NOT_PROVEN, NOT_CONVERTED]);
        assert!(section(&front, Some(&proven)).contains("1 of 4 addresses answer in Rust"));
        assert_eq!(shape("/api/A/{p1}/{*rest}"), ["api", "a", "{}", "{*}"]);
    }

    #[test]
    fn a_comparison_is_put_on_the_addresses_of_the_report() {
        let front = sides(
            &[
                route("GET", "/a/{p1}", true, ""),
                route("GET", "/b", true, ""),
            ],
            Source::default(),
        );
        let found = |path: &str, state| Proof {
            verb: "get".into(),
            path: path.into(),
            state,
            requests: 1,
            answered: 1,
            refused: 0,
            why: "said".into(),
        };
        let all = proofs(
            &front,
            &[
                found("/a/{id}", State::Proven),
                found("/A/{slug}", State::Different),
            ],
        );
        assert_eq!(all[0].path, "/a/{p1}");
        assert_eq!(all[0].state, State::Different);
        assert_eq!(all[1].state, State::NotTried);
        let report = added("{\n  \"a\": 1\n}", &front);
        let markdown = format!("# R\n{}", section(&front, None));
        let proven = Proven {
            addresses: all,
            ..Proven::default()
        };
        let (json, markdown) = rewritten(&report, &markdown, &proven).unwrap();
        let read: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(read["a"], 1);
        assert_eq!(read["front"]["addresses"][0]["label"], DIFFERS);
        assert_eq!(read["front"]["addresses"][1]["label"], NOT_PROVEN);
        assert_eq!(markdown.matches(HEADING).count(), 1);
        assert!(markdown.starts_with("# R\n") && markdown.contains(DIFFERS));
    }

    #[test]
    fn a_stamp_changes_with_a_name_or_a_content() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("obj")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "a").unwrap();
        std::fs::write(root.join("src/A.cs"), "a").unwrap();
        let (rust, source) = (stamp::generated(root), stamp::source(root));
        assert!(rust.is_some() && source.is_some());
        // What a build leaves is not the source.
        std::fs::write(root.join("obj/B.cs"), "b").unwrap();
        assert_eq!(stamp::source(root), source);
        std::fs::write(root.join("src/A.cs"), "b").unwrap();
        assert_ne!(stamp::source(root), source);
        assert_ne!(stamp::generated(root), rust);
        std::fs::write(root.join("src/A.cs"), "a").unwrap();
        std::fs::rename(root.join("src/A.cs"), root.join("src/C.cs")).unwrap();
        assert_ne!(stamp::source(root), source);
        std::os::unix::fs::symlink(root.join("Cargo.toml"), root.join("src/D.cs")).unwrap();
        assert_eq!(stamp::source(root), None);
    }

    #[test]
    fn a_source_that_decides_by_what_a_front_changes_refuses_forwarding() {
        for planted in [
            "var ip = context.Connection.RemoteIpAddress;",
            "app.MapGet(\"/x\", h).RequireHost(\"admin.example\");",
            "app.UseForwardedHeaders();",
            "var who = Request.Headers[\"X-Forwarded-For\"];",
            "services.AddAuthentication().AddCertificate();",
            "builder.Services.AddAuthentication(NegotiateDefaults.AuthenticationScheme);",
        ] {
            let source = found(&[("P.cs", planted)]);
            assert_eq!(source.refused.len(), 1, "{planted}");
            let front = sides(&[route("GET", "/a", true, "")], source);
            assert!(section(&front, None).contains("refused for the whole app"));
        }
        assert!(found(&[("P.cs", "var x = 1;")]).refused.is_empty());
    }

    #[test]
    fn state_in_memory_keeps_every_address_in_the_old_app() {
        for held in [
            "services.AddMemoryCache();",
            "private static readonly Dictionary<int, int> Seen = new();",
        ] {
            let front = sides(&[route("GET", "/a", true, "")], found(&[("S.cs", held)]));
            assert_eq!(front.addresses[0].side, "old", "{held}");
            assert!(front.addresses[0].why.contains("cannot"), "{held}");
        }
        let method = "private static List<int> Get(int a) { return new(); }";
        assert!(found(&[("S.cs", method)]).held.is_none());
    }

    #[test]
    fn a_route_that_could_not_be_read_keeps_the_addresses_with_a_value_old() {
        let routes = [
            route("GET", "/a/{p1}", true, ""),
            route("GET", "/b", true, ""),
            route("GET", "/?", false, NOT_READ),
        ];
        let front = sides(&routes, Source::default());
        assert_eq!(front.addresses[0].side, "old");
        assert_eq!(front.addresses[1].side, "rust");
    }

    #[test]
    fn what_a_front_would_change_is_refused_in_every_form_seen() {
        for text in [
            "var h = req.Host;",
            "var h = Request.Headers[\"Host\"];",
            "var h = context.Request.Headers.Host;",
            "services.AddCertificateForwarding(o => {});",
            "app.UseHangfireDashboard();",
            "app.UseIpRateLimiting();",
            "if (Request.IsLocal) {}",
            "if (IPAddress.IsLoopback(ip)) {}",
            "app.UseHttpMethodOverride();",
            "var m = Request.Headers[\"x-http-method-override\"];",
            "var u = Request.Headers[\"X-Remote-User\"];",
            "var p = Request.Headers[\"X-MS-CLIENT-PRINCIPAL\"];",
            "var c = Request.Headers[\"X-SSL-Client-Cert\"];",
        ] {
            assert!(!found(&[("A.cs", text)]).refused.is_empty(), "{text}");
        }
        let plain = "if (env.IsLocalDevelopment()) app.UseHsts();";
        assert!(found(&[("A.cs", plain)]).refused.is_empty());
    }

    #[test]
    fn every_appsettings_file_is_read() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("appsettings.Production.json"),
            r#"{"IpRateLimiting":{}}"#,
        )
        .unwrap();
        let mut source = Source::default();
        source.walk(folder.path(), folder.path());
        assert!(!source.refused.is_empty());
    }
}
