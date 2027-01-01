//! The settings files of a project, read as .NET reads them (rule book 2.13i).
//! The one reader for everything in the converter that looks at a settings
//! key. What it is not sure of it does not read.
//!
//! .NET: `JsonConfigurationFileParser` (comments skipped, trailing commas
//! taken, sections joined by `:`, a key twice is an error) and
//! `ConfigurationRoot` (no difference of case, the later file wins).

use std::collections::BTreeSet;

use conv_core::model::Project;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// `appsettings.json` and `appsettings.{Environment}.json`.
pub(super) fn is_settings_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    name == "appsettings.json" || (name.starts_with("appsettings.") && name.ends_with(".json"))
}

/// The file that is read whatever the environment is.
fn base(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.eq_ignore_ascii_case("appsettings.json")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Value {
    Text(String),
    /// `null`, and an empty object or list.
    Null,
    /// A number or `true` / `false`.
    Other(String),
}

/// The keys of one file, sections joined by `:`, in the order written.
#[derive(Debug, Default)]
pub(super) struct Settings(pub(super) Vec<(String, Value)>);

impl Settings {
    /// `Configuration[key]` of this file; `None` if it does not set it.
    pub(super) fn get(&self, key: &str) -> Option<&Value> {
        let wanted = folded(key);
        self.0
            .iter()
            .find(|(k, _)| folded(k) == wanted)
            .map(|(_, v)| v)
    }
}

/// `OrdinalIgnoreCase` compares in upper case. This may call two names the
/// same that .NET keeps apart, which closes and never opens.
fn folded(key: &str) -> String {
    key.to_uppercase()
}

/// `None`: .NET does not read this text, or this reader is not sure how.
pub(super) fn parse(text: &str) -> Option<Settings> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Bytes that were not UTF-8.
    if text.contains('\u{fffd}') {
        return None;
    }
    let Tree::Object(members) = serde_json::from_str::<Tree>(&strict(text)?).ok()? else {
        return None;
    };
    let mut out = Settings::default();
    flatten(&Tree::Object(members), "", &mut out);
    let mut seen = BTreeSet::new();
    let once = out.0.iter().all(|(key, _)| seen.insert(folded(key)));
    once.then_some(out)
}

fn flatten(tree: &Tree, at: &str, out: &mut Settings) {
    let below = |name: &str| match at {
        "" => name.to_owned(),
        _ => format!("{at}:{name}"),
    };
    match tree {
        Tree::Object(members) if !members.is_empty() => {
            for (name, value) in members {
                flatten(value, &below(name), out);
            }
        }
        Tree::List(items) if !items.is_empty() => {
            for (index, value) in items.iter().enumerate() {
                flatten(value, &below(&index.to_string()), out);
            }
        }
        _ if at.is_empty() => {}
        Tree::Text(text) => out.0.push((at.to_owned(), Value::Text(text.clone()))),
        Tree::Other(text) => out.0.push((at.to_owned(), Value::Other(text.clone()))),
        _ => out.0.push((at.to_owned(), Value::Null)),
    }
}

/// The text without comments and trailing commas, which is what .NET takes
/// more than JSON.
fn strict(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // The comma not written yet, and the last mark that is no space.
    let (mut comma, mut last) = (false, ' ');
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => out.push(c),
            '/' => {
                match chars.next()? {
                    '/' => while chars.next_if(|c| !matches!(c, '\r' | '\n')).is_some() {},
                    '*' => {
                        let mut star = false;
                        loop {
                            let c = chars.next()?;
                            if star && c == '/' {
                                break;
                            }
                            star = c == '*';
                        }
                    }
                    _ => return None,
                }
                out.push(' ');
            }
            ',' => {
                // `[,]`, `{,}` and `,,` are errors in .NET too.
                if comma || matches!(last, '{' | '[' | ':' | ' ') {
                    return None;
                }
                comma = true;
            }
            _ => {
                if comma && !matches!(c, '}' | ']') {
                    out.push(',');
                }
                comma = false;
                last = c;
                out.push(c);
                if c == '"' {
                    loop {
                        let c = chars.next()?;
                        out.push(c);
                        match c {
                            '\\' => out.push(chars.next()?),
                            '"' => break,
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    (!comma).then_some(out)
}

enum Tree {
    Object(Vec<(String, Tree)>),
    List(Vec<Tree>),
    Text(String),
    Other(String),
    Null,
}

impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: Deserializer<'de>>(reader: D) -> Result<Self, D::Error> {
        reader.deserialize_any(Read)
    }
}

struct Read;

impl<'de> Visitor<'de> for Read {
    type Value = Tree;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Tree, E> {
        Ok(Tree::Other(v.to_string()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Tree, E> {
        Ok(Tree::Other(v.to_string()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Tree, E> {
        Ok(Tree::Other(v.to_string()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Tree, E> {
        Ok(Tree::Other(v.to_string()))
    }
    fn visit_str<E>(self, v: &str) -> Result<Tree, E> {
        Ok(Tree::Text(v.to_owned()))
    }
    fn visit_unit<E>(self) -> Result<Tree, E> {
        Ok(Tree::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut all: A) -> Result<Tree, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = all.next_element()? {
            items.push(item);
        }
        Ok(Tree::List(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut all: A) -> Result<Tree, A::Error> {
        let mut members = Vec::new();
        while let Some(member) = all.next_entry::<String, Tree>()? {
            members.push(member);
        }
        Ok(Tree::Object(members))
    }
}

/// Each settings file of the project with its keys, `None` where unsure.
pub(super) fn files(project: &Project) -> impl Iterator<Item = (&str, Option<Settings>)> {
    project
        .files
        .iter()
        .filter(|f| is_settings_file(&f.path))
        .map(|f| (f.path.as_str(), parse(&f.text)))
}

/// Whether a settings file may set `key`: one that is not read may set any.
pub(super) fn may_set(project: &Project, key: &str) -> bool {
    files(project).any(|(_, read)| read.is_none_or(|s| s.get(key).is_some()))
}

/// What the host filtering of ASP.NET is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Hosts {
    Any,
    /// The names of `AllowedHosts`; a request for another is refused.
    Only(Vec<String>),
}

/// `AllowedHosts` as `WebApplication.CreateBuilder` reads it, the same in
/// every environment the settings files tell of. `Err` says why it is not
/// known.
pub(super) fn allowed_hosts(project: &Project) -> Result<Hosts, String> {
    let (mut based, mut said) = (false, Vec::new());
    for (path, read) in files(project) {
        let read = read.ok_or_else(|| format!("{path} is not read as .NET reads it"))?;
        let value = read.get("AllowedHosts");
        if base(path) {
            based = true;
        } else if value.is_none() {
            continue;
        }
        let hosts = match value {
            None | Some(Value::Null) => Some(Hosts::Any),
            Some(Value::Text(text)) => listed(text),
            Some(Value::Other(_)) => None,
        };
        said.push(hosts.ok_or_else(|| format!("{path}: AllowedHosts cannot be checked exactly"))?);
    }
    if !based {
        said.push(Hosts::Any);
    }
    let first = said.first().cloned().unwrap_or(Hosts::Any);
    if said.iter().all(|h| *h == first) {
        Ok(first)
    } else {
        Err("AllowedHosts is not the same in every environment".into())
    }
}

/// The value split as `ConfigureWebDefaults` and `HostFilteringMiddleware` do.
/// `None`: a name that .NET rewrites first (not ASCII, or `::1` without
/// brackets) or that this cannot judge.
fn listed(text: &str) -> Option<Hosts> {
    let names: Vec<&str> = text.split(';').filter(|n| !n.is_empty()).collect();
    let plain = |n: &&str| {
        n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_*[]:".contains(&b))
            && (n.starts_with('[') || n.matches(':').count() < 2)
    };
    if names.is_empty() {
        return Some(Hosts::Any);
    }
    if !names.iter().all(plain) {
        return None;
    }
    if names.iter().any(|n| matches!(*n, "*" | "[::]" | "0.0.0.0")) {
        return Some(Hosts::Any);
    }
    Some(Hosts::Only(names.into_iter().map(str::to_owned).collect()))
}

#[cfg(test)]
mod tests {
    use super::{Hosts, Value, allowed_hosts, may_set, parse};
    use conv_core::model::{Project, SourceFile};

    fn project(files: &[(&str, &str)]) -> Project {
        let files = files
            .iter()
            .map(|(path, text)| SourceFile::new(*path, *text))
            .collect();
        Project {
            root: Default::default(),
            files,
            skipped: Vec::new(),
        }
    }

    #[test]
    fn a_key_is_found_as_dotnet_finds_it() {
        let read = parse(
            "\u{feff}{ // one\n \"Api\": { /* two */ \"Prefix\": \"x\", }, \"l\": [1, null,], \"a:b\": \"//\" }",
        )
        .expect("read");
        assert_eq!(read.get("api:PREFIX"), Some(&Value::Text("x".into())));
        assert_eq!(read.get("L:1"), Some(&Value::Null));
        assert_eq!(read.get("A:B"), Some(&Value::Text("//".into())));
        assert_eq!(read.get("Api"), None);
        for bad in [
            "{,}",
            "{\"a\":[,]}",
            "{\"a\":1,,}",
            "[1]",
            "{\"a\":1} x",
            "{a:1}",
            "{\"a\":1}/*",
            "{\"a\":1,\"A\":2}",
            "{\"a\":{\"b\":1},\"a:b\":2}",
            "{\"a\":1}\u{fffd}",
            "",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_settings_file_that_names_the_key_or_is_not_read_counts() {
        let nested = project(&[(
            "Api/appsettings.Development.json",
            "{\"Api\":{\"prefix\":1}}",
        )]);
        assert!(may_set(&nested, "api:Prefix"));
        assert!(!may_set(&nested, "Prefix"));
        assert!(may_set(&project(&[("appsettings.json", "{")]), "x"));
    }

    #[test]
    fn allowed_hosts_is_known_or_refused() {
        let only = |names: &[&str]| Ok(Hosts::Only(names.iter().map(|n| (*n).into()).collect()));
        let of = |files: &[(&str, &str)]| allowed_hosts(&project(files));
        let base = |v: &str| of(&[("appsettings.json", &format!("{{\"allowedhosts\":{v}}}"))]);
        for any in [
            "\"*\"",
            "\"\"",
            "null",
            "\";\"",
            "\"a.test;*\"",
            "\"0.0.0.0\"",
        ] {
            assert_eq!(base(any), Ok(Hosts::Any), "{any}");
        }
        assert_eq!(
            base("\"a.test;;*.b.test;[::1]\""),
            only(&["a.test", "*.b.test", "[::1]"])
        );
        for unsure in ["1", "\"a.test; b.test\"", "\"::1\"", "\"b\u{fc}.test\""] {
            assert!(base(unsure).is_err(), "{unsure}");
        }
        let restrictive = ("appsettings.json", "{\"AllowedHosts\":\"a.test\"}");
        let silent = ("appsettings.Development.json", "{}");
        assert_eq!(of(&[restrictive, silent]), only(&["a.test"]));
        for other in [
            ("appsettings.Development.json", "{\"AllowedHosts\":\"*\"}"),
            ("Lib/appsettings.json", "{}"),
        ] {
            assert!(of(&[restrictive, other]).is_err(), "{}", other.0);
        }
        assert!(
            of(&[(
                "appsettings.Production.json",
                "{\"AllowedHosts\":\"a.test\"}"
            )])
            .is_err()
        );
        assert_eq!(of(&[("appsettings.json", "{}"), silent]), Ok(Hosts::Any));
    }
}
