//! The token writer and the password hasher of the app, by exact shape (row
//! 2914). The whole project is read once, as the set-up of the writer stands in
//! another file than the writer; what is found goes to each file as one fact.
//! Names are free; every other token must be the one of the shape. No key is
//! kept: the signing key and the key of old password rows come from settings.

use crate::csharp::data::Dialect;
use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Project as Sources, Symbol};
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::walk;
use super::items::File;
use super::types::Ty;
use crate::csharp::syntax;

// The hasher shape is read by the module of the security review, unchanged.
#[allow(clippy::duplicate_mod)]
#[path = "auth_hash.rs"]
mod auth_hash;

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;

/// The name of the fact in the settings of each file.
pub(in crate::csharp) const TOKEN: &str = "conv_token";

/// The type `PasswordVerificationResult` in the new app. No source symbol has
/// this id.
pub(super) const VERIFIED: &str = "conv_auth#Verified";

/// The setting that takes the key of old password rows. The source writes the
/// key in its code; it is not copied.
const OLD_KEY: &str = "PasswordHasher:LegacyKey";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Found {
    pub(super) writer: Option<Writer>,
    pub(super) hasher: Option<Secrets>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Writer {
    path: String,
    class: String,
    /// Where the class is declared, in the text without a byte order mark.
    start: usize,
    method: String,
    /// The setting that holds the signing key, base64.
    setting: String,
    issuer: String,
    audience: String,
    minutes: u32,
    claim: String,
    value: String,
    prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Secrets {
    path: String,
    class: String,
    start: usize,
    make: String,
    check: String,
    rounds: u32,
    old: bool,
}

const WRITER: &str = "class __Class(IOptions<__Options> __given) : __Trait {
    private readonly __Options __set = __given.Value;
    public string __make(int __who) {
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(__who);
        var __claims = new[] {
            new Claim(\"__claim\", \"__value\"),
            new Claim(JwtRegisteredClaimNames.Sub, \"__prefix\" + __who.ToString(CultureInfo.InvariantCulture)),
            new Claim(JwtRegisteredClaimNames.Jti, __set.JtiGenerator()),
            new Claim(JwtRegisteredClaimNames.Iat,
                new DateTimeOffset(__set.IssuedAt).ToUnixTimeSeconds().ToString(),
                ClaimValueTypes.Integer64),
        };
        var __jwt = new JwtSecurityToken(__set.Issuer, __set.Audience, __claims,
            __set.NotBefore, __set.Expiration, __set.SigningCredentials);
        var __text = new JwtSecurityTokenHandler().WriteToken(__jwt);
        return __text;
    }
}";

const CONSTANT: &str = "public const string __scheme = \"__named\";";

const OPTIONS: &str = "public string? Issuer { get; set; }
    public string? Subject { get; set; }
    public string? Audience { get; set; }
    public DateTime NotBefore => DateTime.UtcNow;
    public DateTime IssuedAt => DateTime.UtcNow;
    public TimeSpan ValidFor { get; set; } = TimeSpan.FromMinutes(__minutes);
    public DateTime Expiration => IssuedAt.Add(ValidFor);
    public Func<string> JtiGenerator => () => Guid.NewGuid().ToString();
    public SigningCredentials? SigningCredentials { get; set; }
}";

/// Names of the library the shapes rest on: a project that declares one of
/// them, or gives the name to another type, may mean something else.
const LIBRARY: &[&str] = &[
    "ArgumentOutOfRangeException",
    "Claim",
    "ClaimValueTypes",
    "Convert",
    "CryptographicOperations",
    "CultureInfo",
    "DateTime",
    "DateTimeOffset",
    "Encoding",
    "Guid",
    "HMACSHA512",
    "IOptions",
    "JwtRegisteredClaimNames",
    "JwtSecurityToken",
    "JwtSecurityTokenHandler",
    "Options",
    "PasswordHasherOptions",
    "PasswordVerificationResult",
    "SecurityAlgorithms",
    "SigningCredentials",
    "SymmetricSecurityKey",
    "TimeSpan",
];

struct Source<'a> {
    path: &'a str,
    text: &'a str,
    tree: tree_sitter::Tree,
}

impl Source<'_> {
    fn nodes(&self) -> Vec<Node<'_>> {
        walk(self.tree.root_node())
    }

    fn text(&self, node: Node<'_>) -> &str {
        self.text.get(node.byte_range()).unwrap_or("")
    }

    fn canonical(&self, node: Node<'_>) -> String {
        syntax::canonical(node, self.text)
    }
}

/// The tokens of a text that parses.
fn tokens(text: &str) -> Option<Vec<(String, usize)>> {
    syntax::code(text)
}

/// What the `__` names of `shape` stand for in `code`, if it is that shape.
fn matched(code: &[(String, usize)], shape: &str) -> Option<BTreeMap<String, String>> {
    let found = syntax::shaped(code, shape)?;
    Some(found.into_iter().map(|(name, (t, _))| (name, t)).collect())
}

/// The tokens of a class from the word `class` on, when nothing but its access
/// stands in front.
fn class_tokens(class: &str) -> Option<Vec<(String, usize)>> {
    let mut code = tokens(class)?;
    let start = code.iter().position(|t| t.0 == "class")?;
    code[..start]
        .iter()
        .all(|t| matches!(t.0.as_str(), "public" | "internal" | "sealed"))
        .then_some(())?;
    code.drain(..start);
    Some(code)
}

/// The classes of the project, each with its file.
fn classes<'a, 's>(sources: &'a [Source<'s>]) -> Vec<(&'a Source<'s>, Node<'a>)> {
    sources
        .iter()
        .flat_map(|s| {
            s.nodes()
                .into_iter()
                .filter(|n| n.kind() == "class_declaration")
                .map(move |n| (s, n))
        })
        .collect()
}

fn name<'a>(source: &'a Source<'_>, node: Node<'_>) -> &'a str {
    node.child_by_field_name("name")
        .map_or("", |n| bare(source.text(n)))
}

/// `@name` is `name`.
fn bare(written: &str) -> &str {
    written.trim_start_matches('@')
}

/// Whether the project takes a library name for itself, or changes how claim
/// names are written.
fn own_names(sources: &[Source<'_>]) -> bool {
    sources.iter().any(|s| {
        s.nodes().into_iter().any(|node| {
            let kind = node.kind();
            if kind == "identifier" {
                return s.text(node).ends_with("OutboundClaimTypeMap");
            }
            if kind == "using_directive" {
                return node
                    .child_by_field_name("name")
                    .is_some_and(|n| LIBRARY.contains(&bare(s.text(n))));
            }
            kind.ends_with("_declaration")
                && kind != "property_declaration"
                && kind != "constructor_declaration"
                && LIBRARY.contains(&name(s, node))
        })
    })
}

/// The minutes a token of this options class holds, and its one constant.
fn minutes(source: &Source<'_>, class: Node<'_>) -> Option<(u32, Option<String>)> {
    let code = class_tokens(source.text(class))?;
    let declared = name(source, class);
    [CONSTANT, ""].iter().find_map(|constant| {
        let shape = format!("class {declared} {{ {constant} {OPTIONS}");
        let found = matched(&code, &shape)?;
        let minutes = found.get("__minutes")?.parse().ok().filter(|m| *m > 0)?;
        Some((minutes, found.get("__scheme").cloned()))
    })
}

/// The tokens of the only value a name of the method is given: at its
/// declaration or in one assignment, never both.
fn given(source: &Source<'_>, method: Node<'_>, local: &str) -> Option<Vec<(String, usize)>> {
    let mut values = Vec::new();
    for node in walk(method) {
        let named = match node.kind() {
            "variable_declarator" => name(source, node) == local,
            "assignment_expression" => node
                .child_by_field_name("left")
                .is_some_and(|l| source.text(l) == local),
            _ => false,
        };
        if !named {
            continue;
        }
        let code = syntax::tokens(node, source.text);
        match code.get(1) {
            Some(&("=", _)) => values.push(
                code[2..]
                    .iter()
                    .map(|(t, at)| ((*t).to_owned(), *at))
                    .collect::<Vec<_>>(),
            ),
            // A declaration without a value.
            None if node.kind() == "variable_declarator" => {}
            _ => return None,
        }
    }
    let [value] = values.as_slice() else {
        return None;
    };
    Some(value.clone())
}

/// The names of a value of exactly this shape.
fn valued(value: &[(String, usize)], shape: &str) -> Option<BTreeMap<String, String>> {
    let start = ["x", "="].map(|t| (t.to_owned(), 0));
    let code = [&start[..], value, &[(";".to_owned(), 0)]].concat();
    matched(&code, &format!("x = {shape};"))
}

/// Printable ASCII, spaces included, with nothing that was escaped.
fn plain(literal: &str) -> Option<String> {
    let inner = literal.strip_prefix('"')?.strip_suffix('"')?;
    inner
        .chars()
        .all(|c| (c.is_ascii_graphic() || c == ' ') && c != '\\' && c != '"')
        .then(|| inner.to_owned())
}

/// The setting of the key, the issuer and the audience, as the one
/// `Configure<options>` of the project gives them.
fn configured(sources: &[Source<'_>], options: &str) -> Option<(String, String, String)> {
    let wanted = format!("Configure<{options}>");
    let mut calls = sources.iter().flat_map(|s| {
        s.nodes()
            .into_iter()
            .filter(|n| n.kind() == "invocation_expression")
            .filter(|n| {
                n.child_by_field_name("function")
                    .is_some_and(|f| s.canonical(f).ends_with(&wanted))
            })
            .map(move |n| (s, n))
    });
    let (source, call) = calls.next()?;
    calls.next().is_none().then_some(())?;
    let lambda = walk(call)
        .into_iter()
        .find(|n| n.kind() == "lambda_expression")?;
    let code = tokens(&format!("x = {};", source.text(lambda)))?;
    let found = matched(
        &code,
        "x = __o => { __o.Issuer = __issuer; __o.Audience = __audience; __o.SigningCredentials = __signing; };",
    )?;
    let mut method = call;
    while method.kind() != "method_declaration" {
        method = method.parent()?;
    }
    let local = |wanted: &str| given(source, method, found.get(wanted)?);
    let text = |wanted: &str| match local(wanted)?.as_slice() {
        [(literal, _)] => plain(literal),
        _ => None,
    };
    let issuer = text("__issuer")?;
    let audience = text("__audience")?;
    let signing = valued(
        &local("__signing")?,
        "new SigningCredentials(__key, SecurityAlgorithms.HmacSha256)",
    )?;
    let key = valued(
        &given(source, method, signing.get("__key")?)?,
        "new SymmetricSecurityKey(__bytes)",
    )?;
    let read = valued(
        &given(source, method, key.get("__bytes")?)?,
        r#"Convert.FromBase64String(configuration["__setting"] ?? "")"#,
    )?;
    let setting = plain(&format!("\"{}\"", read.get("__setting")?))?;
    Some((setting, issuer, audience))
}

/// Whether the options class is named only where the shapes expect it: its own
/// declaration and constant, the one `Configure<..>`, and the constructor
/// parameter and field of the writer. Whoever else holds it may change it.
fn only_here(
    sources: &[Source<'_>],
    options: &str,
    constant: Option<&str>,
    writer: (&str, usize),
) -> bool {
    sources.iter().all(|s| {
        let written = |n: Node<'_>| (s.path, n.start_byte()) == writer;
        s.nodes()
            .into_iter()
            .filter(|n| n.kind() == "identifier" && bare(s.text(*n)) == options)
            .all(|n| {
                let Some(parent) = n.parent() else {
                    return false;
                };
                let above = |mut at: Node<'_>, kinds: [&str; 2]| {
                    kinds.iter().all(|kind| {
                        let next = at.parent().filter(|p| p.kind() == *kind);
                        at = next.unwrap_or(at);
                        next.is_some()
                    }) && at.parent().is_some_and(written)
                };
                match parent.kind() {
                    "class_declaration" => parent.child_by_field_name("name") == Some(n),
                    // `Options.Schemes`.
                    "member_access_expression" => {
                        parent.child_by_field_name("expression") == Some(n)
                            && parent
                                .child_by_field_name("name")
                                .map(|m| s.text(m))
                                .is_some_and(|m| Some(m) == constant)
                    }
                    "type_argument_list" => parent.parent().is_some_and(|generic| {
                        let whole = s.canonical(generic);
                        whole == format!("Configure<{options}>")
                            || whole == format!("IOptions<{options}>")
                                && above(generic, ["parameter", "parameter_list"])
                    }),
                    "variable_declaration" => {
                        above(parent, ["field_declaration", "declaration_list"])
                    }
                    _ => false,
                }
            })
    })
}

/// Whether the one declaration of `name` is an interface of the project.
fn interface(sources: &[Source<'_>], wanted: &str) -> bool {
    let declared: Vec<&str> = sources
        .iter()
        .flat_map(|s| {
            s.nodes()
                .into_iter()
                .filter(|n| n.kind().ends_with("_declaration") && name(s, *n) == wanted)
                .filter(|n| n.kind() != "method_declaration" && n.kind() != "property_declaration")
                .map(|n| n.kind())
        })
        .collect();
    declared == ["interface_declaration"]
}

fn writer(sources: &[Source<'_>]) -> Option<Writer> {
    let all = classes(sources);
    let mut found = all.iter().filter_map(|(s, class)| {
        let names = matched(&class_tokens(s.text(*class))?, WRITER)?;
        Some((*s, *class, names))
    });
    let (source, class, names) = found.next()?;
    found.next().is_none().then_some(())?;
    let part = |wanted: &str| names.get(wanted).cloned();
    // Its one base is an interface of the project, never a class.
    interface(sources, &part("__Trait")?).then_some(())?;
    let options = part("__Options")?;
    let mut declared = all.iter().filter(|(s, c)| name(s, *c) == options);
    let (at, held) = declared.next()?;
    declared.next().is_none().then_some(())?;
    let (minutes, constant) = minutes(at, *held)?;
    let here = (source.path, class.start_byte());
    only_here(sources, &options, constant.as_deref(), here).then_some(())?;
    let (setting, issuer, audience) = configured(sources, &options)?;
    let claim = plain(&format!("\"{}\"", part("__claim")?))?;
    // A name the payload has already would join it as a list.
    (!["sub", "jti", "iat", "exp", "nbf", "iss", "aud"].contains(&claim.as_str())).then_some(())?;
    // The new app writes by file and name: no other class there may have it.
    let declared = part("__Class")?;
    let named =
        |(s, c): &&(&Source<'_>, Node<'_>)| s.path == source.path && name(s, *c) == declared;
    (all.iter().filter(named).count() == 1).then_some(())?;
    Some(Writer {
        path: source.path.to_owned(),
        class: declared.clone(),
        start: class.start_byte(),
        method: part("__make")?,
        setting,
        issuer,
        audience,
        minutes,
        claim,
        value: plain(&format!("\"{}\"", part("__value")?))?,
        prefix: plain(&format!("\"{}\"", part("__prefix")?))?,
    })
}

fn hasher(sources: &[Source<'_>]) -> Option<Secrets> {
    let texts: Vec<&str> = sources.iter().map(|s| s.text).collect();
    let mut found = classes(sources).into_iter().filter_map(|(s, class)| {
        let read = auth_hash::hasher(s.text(class), &texts)?;
        Some(Secrets {
            path: s.path.to_owned(),
            start: class.start_byte(),
            class: name(s, class).to_owned(),
            make: read.make,
            check: read.check,
            rounds: read.rounds,
            old: read.old_key_line.is_some(),
        })
    });
    let first = found.next();
    found.next().is_none().then_some(first)?
}

/// The check of a known hasher that has a key for old rows in this class: its
/// name and the line of the file where the key is written. Not the key.
pub(super) fn old_key(file: &str, class: Node<'_>) -> Option<(String, usize)> {
    let read = auth_hash::hasher(file.get(class.byte_range())?, &[file])?;
    Some((read.check, class.start_position().row + read.old_key_line?))
}

/// What the project has of the two shapes, as the text each file is given.
pub(in crate::csharp) fn found(project: &Sources, files: &BTreeSet<String>) -> Option<String> {
    let sources: Vec<Source<'_>> = project
        .files
        .iter()
        .filter(|f| files.contains(&f.path) && f.path.to_ascii_lowercase().ends_with(".cs"))
        .map(|f| {
            let text = f.text.trim_start_matches('\u{feff}');
            Some(Source {
                path: &f.path,
                text,
                tree: syntax::parse(text)?,
            })
        })
        .collect::<Option<_>>()?;
    (!sources.iter().any(|s| syntax::disguised(s.text))).then_some(())?;
    (!own_names(&sources)).then_some(())?;
    let out = Found {
        writer: writer(&sources),
        hasher: hasher(&sources),
    };
    serde_json::to_string(&out).ok()
}

/// Whether `class` is the hasher, whose body is written by rule and only reads
/// what it is given. Only while account handlers are written (row 3025).
pub(super) fn is_hasher(project: &super::types::Project<'_>, class: &Symbol) -> bool {
    project.accounts()
        && project.token().is_some_and(|found| {
            class
                .id
                .0
                .split_once('#')
                .is_some_and(|(path, _)| found.hashes(path, &class.name))
        })
}

impl Found {
    /// Whether the class is the hasher, whose body is written by rule.
    pub(super) fn hashes(&self, path: &str, class: &str) -> bool {
        self.hasher
            .as_ref()
            .is_some_and(|h| h.path == path && h.class == class)
    }

    /// Whether the class is the writer: it is made from the set-up.
    pub(super) fn writes(&self, path: &str, class: &str) -> bool {
        self.writer
            .as_ref()
            .is_some_and(|w| w.path == path && w.class == class)
    }
}

/// The classes of `found` the walk of the code does not read, as their bodies
/// are written by rule: each by its file and where it starts. The hasher only
/// while account handlers are read (row 3025).
pub(super) fn written_at(found: &str, database: Option<Dialect>) -> Vec<(String, usize)> {
    let Ok(found) = serde_json::from_str::<Found>(found) else {
        return Vec::new();
    };
    let writer = found.writer.map(|w| (w.path, w.start));
    let hasher = found.hasher.filter(|_| super::accounts::opens_on(database));
    writer
        .into_iter()
        .chain(hasher.map(|h| (h.path, h.start)))
        .collect()
}

/// The values of the options of the writer, as the new app makes them.
pub(super) fn made(file: &File<'_, '_>, class: &Symbol) -> Option<(Vec<String>, String)> {
    let writer = file.project.token()?.writer.clone()?;
    (writer.path == file.source.path && writer.class == class.name).then_some(())?;
    let fields = file.project.fields(class);
    let [field] = &fields[..] else {
        return None;
    };
    let Some(Ty::Class(id)) = &field.ty else {
        return None;
    };
    let options = file.project.name(id, &file.uses);
    let text = |value: &str| format!("Some({value:?}.to_owned())");
    Some((
        Vec::new(),
        format!(
            "Self {{ {}: {options} {{ Issuer: {}, Subject: None, Audience: {}, ValidFor: chrono::TimeDelta::seconds({}) }} }}",
            field.name,
            text(&writer.issuer),
            text(&writer.audience),
            u64::from(writer.minutes) * 60
        ),
    ))
}

/// The body of a method of the writer or the hasher, where this is one.
pub(super) fn lines(
    file: &File<'_, '_>,
    owner: &Symbol,
    member: &Symbol,
    params: &[(String, Ty, bool)],
) -> Option<String> {
    let found = file.project.token()?;
    let here = |path: &str, class: &str| path == file.source.path && class == owner.name;
    let bytes = Ty::Vec(Box::new(Ty::Int("u8")));
    if let Some(w) = &found.writer
        && here(&w.path, &w.class)
        && member.name == w.method
    {
        let [(who, Ty::Int("i32"), false)] = params else {
            return None;
        };
        let fields = file.project.fields(owner);
        let [field] = &fields[..] else {
            return None;
        };
        return Some(written(w, &field.name, who));
    }
    let hasher = found.hasher.as_ref().filter(|h| here(&h.path, &h.class))?;
    if member.name == hasher.make {
        let [(word, Ty::Str, false), (_, salt, _)] = params else {
            return None;
        };
        return (*salt == bytes).then(|| hashed(hasher.rounds, word));
    }
    if member.name == hasher.check {
        let [(word, Ty::Str, false), (kept, a, false), (salt, b, false)] = params else {
            return None;
        };
        let open = file.project.accounts();
        return (*a == bytes && *b == bytes).then(|| checked(hasher, word, kept, salt, open));
    }
    None
}

/// The payload is in the order `JwtPayload` writes it.
fn written(w: &Writer, options: &str, who: &str) -> String {
    let Writer {
        setting,
        claim,
        value,
        prefix,
        ..
    } = w;
    let prefix = prefix.replace('{', "{{").replace('}', "}}");
    format!(
        r#"        if {who} <= 0 {{
            return Err(AppError::internal("ArgumentOutOfRangeException"));
        }}
        static CONV_KEY: std::sync::OnceLock<Option<crate::conv_auth::Key>> = std::sync::OnceLock::new();
        let conv_key = CONV_KEY.get_or_init(|| {{
            let value = crate::conv_auth::setting({setting:?}).ok().flatten();
            crate::conv_auth::Key::from_setting({setting:?}, value.as_deref(), crate::conv_auth::Encoding::Base64).ok()
        }});
        let Some(conv_key) = conv_key else {{
            return Err(AppError::internal("InvalidOperationException"));
        }};
        let conv_now = chrono::Utc::now().timestamp();
        let conv_claims = [
            ({claim:?}, serde_json::Value::from({value:?})),
            ("sub", serde_json::Value::from(format!("{prefix}{{{who}}}"))),
            ("jti", serde_json::Value::from(uuid::Uuid::new_v4().to_string())),
            ("iat", serde_json::Value::from(conv_now)),
            ("nbf", serde_json::Value::from(conv_now)),
            ("exp", serde_json::Value::from(conv_now + self.{options}.ValidFor.num_seconds())),
            ("iss", serde_json::Value::from(self.{options}.Issuer.clone().unwrap_or_default())),
            ("aud", serde_json::Value::from(self.{options}.Audience.clone().unwrap_or_default())),
        ];
        crate::conv_auth::write_token(crate::conv_auth::Algorithm::Hs256, conv_key, None, &conv_claims)
            .ok_or_else(|| AppError::internal("InvalidOperationException"))
"#
    )
}

/// The salt is new and random; the one given is not used, as in the source.
fn hashed(rounds: u32, word: &str) -> String {
    format!(
        "        crate::conv_token::hash({rounds}, &{word}).ok_or_else(|| AppError::internal(\"FormatException\"))\n"
    )
}

fn checked(hasher: &Secrets, word: &str, kept: &str, salt: &str, open: bool) -> String {
    // A missing setting is an error of the set-up. `not_converted` would also
    // stub every writer that checks a password (row 3025).
    let missing = match open {
        true => "internal",
        false => "not_converted",
    };
    let rounds = hasher.rounds;
    let old = if hasher.old {
        format!(
            r#"        // Old rows. Their key stands in the C# source and is not copied: it
        // comes from the setting. Without it such a row is not judged.
        if {kept}.len() == 64 && {salt}.len() == 16 {{
            let conv_key = crate::conv_auth::setting("{OLD_KEY}").ok().flatten();
            let Some(conv_key) = conv_key.filter(|v| !v.is_empty()) else {{
                return Err(AppError::{missing}("{OLD_KEY} is not set"));
            }};
            return Ok(if crate::conv_auth::salted_hmac_sha512(conv_key.as_bytes(), &{word}, &{salt}, &{kept}) {{
                crate::conv_auth::Verified::Rehash
            }} else {{
                crate::conv_auth::Verified::Failed
            }});
        }}
"#
        )
    } else {
        String::new()
    };
    format!(
        r#"{old}        if {kept}.is_empty() {{
            return Ok(crate::conv_auth::Verified::Failed);
        }}
        Ok(crate::conv_token::verify({rounds}, &{kept}, &{word}))
"#
    )
}

/// Whether the source hashes passwords with a hasher that is written by rule.
pub(super) fn hashes_passwords(found: &str) -> bool {
    serde_json::from_str::<Found>(found).is_ok_and(|f| f.hasher.is_some())
}

/// The set-up of the login with the key of the old password rows asked for as
/// the signing key is: without it the program does not start, where otherwise
/// only the old users fail and the answer tells them apart (row 3025, A3).
pub(super) fn at_start(found: &str, options: &str) -> Option<String> {
    let old = serde_json::from_str::<Found>(found).ok()?.hasher?.old;
    let before = "        let mut options =";
    let asked = format!("        conv_login_setting(\"{OLD_KEY}\");\n{before}");
    old.then(|| options.replacen(before, &asked, 1))
}
