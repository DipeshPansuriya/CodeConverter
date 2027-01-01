//! The build files (MSBuild) of the source, read as far as the walk needs:
//! what brings a name into view, and what takes a file into the build.

use std::collections::BTreeSet;

use conv_core::model::{Project, SourceFile};

pub(super) struct Element {
    /// Lower case: MSBuild does not tell the cases apart.
    pub(super) name: String,
    pub(super) attributes: Vec<(String, String)>,
    /// The text directly after the opening tag.
    pub(super) text: String,
    /// Names of the elements around it.
    pub(super) parents: Vec<String>,
}

impl Element {
    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str())
    }
}

/// A file that MSBuild or the compiler takes settings from, by its ending or
/// by what it holds: an import may have any name.
pub(super) fn files(project: &Project) -> impl Iterator<Item = &SourceFile> {
    project.files.iter().filter(|f| {
        let path = f.path.to_ascii_lowercase();
        let ending = [".csproj", ".props", ".targets", ".projitems", ".proj"];
        let start = f
            .text
            .trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
        ending.iter().any(|e| path.ends_with(e))
            || start.starts_with('<') && start.contains("<Project")
    })
}

fn decode(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name.strip_prefix('#').and_then(|n| {
                    let code = match n.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => n.parse(),
                    };
                    code.ok().and_then(char::from_u32)
                }),
            };
            c.map(|c| (c, end))
        });
        let (c, end) = named.unwrap_or(('&', 0));
        out.push(c);
        rest = &rest[end + 1..];
    }
    out + rest
}

/// Every element of an XML text; `None` if it cannot be read to its end.
pub(super) fn elements(xml: &str) -> Option<Vec<Element>> {
    let mut found: Vec<Element> = Vec::new();
    let mut open: Vec<String> = Vec::new();
    let mut rest = xml;
    // The element that the next text belongs to.
    let mut last: Option<usize> = None;
    while let Some(at) = rest.find('<') {
        if let Some(e) = last {
            found[e].text.push_str(&decode(&rest[..at]));
        }
        rest = &rest[at..];
        if let Some(inner) = rest.strip_prefix("<!--") {
            rest = &inner[inner.find("-->")? + 3..];
        } else if let Some(inner) = rest.strip_prefix("<![CDATA[") {
            let end = inner.find("]]>")?;
            if let Some(e) = last {
                found[e].text.push_str(&inner[..end]);
            }
            rest = &inner[end + 3..];
        } else if let Some(inner) = rest.strip_prefix("<?") {
            rest = &inner[inner.find("?>")? + 2..];
        } else if rest.starts_with("<!") {
            // A type declaration can quote anything: it is not read.
            return None;
        } else if rest.starts_with("</") {
            rest = &rest[rest.find('>')? + 1..];
            open.pop()?;
            last = None;
        } else {
            let mut quote = None;
            let end = rest.char_indices().find(|&(_, c)| match quote {
                Some(q) => {
                    if c == q {
                        quote = None;
                    }
                    false
                }
                None => {
                    if c == '"' || c == '\'' {
                        quote = Some(c);
                    }
                    c == '>'
                }
            });
            let end = end?.0;
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            let (tag, alone) = match tag.strip_suffix('/') {
                Some(tag) => (tag, true),
                None => (tag, false),
            };
            let cut = tag.find(char::is_whitespace).unwrap_or(tag.len());
            let (name, mut tail) = tag.split_at(cut);
            let name = name.to_ascii_lowercase();
            let mut attributes = Vec::new();
            while let Some((key, after)) = tail.split_once('=') {
                let after = after.trim_start();
                let q = after.chars().next()?;
                let (value, next) = after.get(1..)?.split_once(q)?;
                attributes.push((key.trim().to_ascii_lowercase(), decode(value)));
                tail = next;
            }
            found.push(Element {
                name: name.clone(),
                attributes,
                text: String::new(),
                parents: open.clone(),
            });
            last = (!alone).then_some(found.len() - 1);
            if !alone {
                open.push(name);
            }
        }
    }
    open.is_empty().then_some(found)
}

/// What the build files bring into view of every source file.
#[derive(Default)]
pub(in crate::csharp::rules) struct Brought {
    pub(in crate::csharp::rules) aliases: BTreeSet<String>,
    /// Types whose members can be named bare, by their last name.
    pub(super) statics: BTreeSet<String>,
    /// Why what is in view cannot be told.
    pub(super) unread: Option<String>,
}

fn last_name(dotted: &str) -> &str {
    let head = dotted.split('<').next().unwrap_or(dotted);
    head.trim().rsplit(['.', ':']).next().unwrap_or(head)
}

/// `path` written in the folder of `from`; `None` if it leaves the source.
fn inside(from: &str, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let mut path = path.trim();
    for own in ["$(MSBuildThisFileDirectory)", "$(MSBuildProjectDirectory)"] {
        path = path
            .strip_prefix(own)
            .map_or(path, |p| p.trim_start_matches('/'));
    }
    if path.starts_with('/') || path.contains(':') || path.contains("$(") {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether a `Compile` value takes in only source files of the source.
fn only_sources(from: &str, value: &str) -> bool {
    value
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .all(|one| {
            let lower = one.to_ascii_lowercase();
            // A leading `..` must stay inside; wildcards are not folders to leave.
            let kept = inside(from, &one.replace(['*', '?'], "x")).is_some();
            // Folders the walk never reads.
            let unread = lower.split(['/', '\\']).any(|part| {
                [
                    "bin",
                    "obj",
                    "node_modules",
                    ".git",
                    ".hg",
                    ".svn",
                    ".converter",
                ]
                .contains(&part)
            });
            lower.ends_with(".cs") && !one.contains(['@', '%']) && kept && !unread
        })
}

/// One element that can bring names into view, or code that is not walked.
fn element(project: &Project, from: &str, e: &Element) -> Result<(), String> {
    let in_using = e.parents.iter().any(|p| p == "using");
    let defaults = e.parents.iter().any(|p| p == "itemdefinitiongroup");
    let value = |name: &str| e.attribute(name).unwrap_or("").trim();
    match e.name.as_str() {
        // Metadata written as elements is read with its `Using`.
        "using" if defaults => Err("gives every Using a setting".into()),
        "using" => Ok(()),
        "static" | "alias" if in_using => Ok(()),
        "output" if value("itemname").eq_ignore_ascii_case("using") => {
            Err("makes Using items in a target".into())
        }
        "projectreference" if value("outputitemtype").eq_ignore_ascii_case("analyzer") => {
            Err("generates code".into())
        }
        "compile" => ["include", "update"]
            .iter()
            .all(|a| only_sources(from, value(a)))
            .then_some(())
            .ok_or_else(|| "compiles a file that is not walked".into()),
        "import" if e.attribute("sdk").is_none() => {
            let to = inside(from, value("project"));
            let found = to.is_some_and(|to| {
                project
                    .files
                    .iter()
                    .any(|f| f.path.eq_ignore_ascii_case(&to))
            });
            found
                .then_some(())
                .ok_or_else(|| "imports a file that is not read".into())
        }
        _ => Ok(()),
    }
}

/// The `Using` item at `at`, with the metadata written as elements after it.
fn using(all: &[Element], at: usize, ours: &dyn Fn(&str) -> bool, out: &mut Brought) -> bool {
    let e = &all[at];
    let depth = e.parents.len();
    let inner = all[at + 1..].iter().take_while(|c| c.parents.len() > depth);
    let mut alias = e.attribute("alias").unwrap_or("").trim().to_owned();
    let mut shared = e.attribute("static").unwrap_or("").trim().to_owned();
    for c in inner {
        match c.name.as_str() {
            "alias" => c.text.trim().clone_into(&mut alias),
            "static" => c.text.trim().clone_into(&mut shared),
            _ => {}
        }
    }
    let shared = !shared.is_empty() && !shared.eq_ignore_ascii_case("false");
    let include = e.attribute("include").or_else(|| e.attribute("update"));
    let include = include.unwrap_or("").trim();
    // Items made of other items carry their settings with them.
    if include.contains("@(") || include.contains("%(") {
        return false;
    }
    if alias.is_empty() && !shared {
        return true;
    }
    if include.contains(['$', '*', '%']) || alias.contains(['$', '@', '%']) {
        return false;
    }
    for one in include.split(';').map(last_name).filter(|n| !n.is_empty()) {
        if ours(one) {
            return false;
        }
        if shared {
            out.statics.insert(one.to_owned());
        }
    }
    if !alias.is_empty() {
        out.aliases.insert(alias);
    }
    true
}

/// Read every build file; `ours` tells whether the project has a type of a name.
pub(in crate::csharp::rules) fn brought(project: &Project, ours: &dyn Fn(&str) -> bool) -> Brought {
    let mut out = Brought::default();
    for f in files(project) {
        let why = |what: &str| Some(format!("{} {what}", f.path));
        let Some(all) = elements(&f.text) else {
            out.unread = why("cannot be read");
            continue;
        };
        for (at, e) in all.iter().enumerate() {
            let in_group = !e.parents.iter().any(|p| p == "itemdefinitiongroup");
            if e.name == "using" && in_group && !using(&all, at, ours, &mut out) {
                out.unread = why("brings names into view that cannot be told");
            }
            if let Err(what) = element(project, &f.path, e) {
                out.unread = why(&what);
            }
        }
    }
    out
}

#[cfg(test)]
mod element_tests {
    use super::elements;

    /// What a processing instruction or a type declaration holds hides no
    /// element.
    #[test]
    fn an_instruction_ends_where_xml_ends_it() {
        let using = "<Project><Using Include=\"A\" /><!-- x --></Project>";
        let read = |text: String| elements(&text).map(|all| all.iter().any(|e| e.name == "using"));
        assert_eq!(read(format!("<?xml version=\"1.0\"?>{using}")), Some(true));
        assert_eq!(read(format!("<?p > <!-- ?>{using}")), Some(true));
        assert_eq!(
            read(format!("<!DOCTYPE p [<!ENTITY a \"><!--\">]>{using}")),
            None
        );
    }
}
