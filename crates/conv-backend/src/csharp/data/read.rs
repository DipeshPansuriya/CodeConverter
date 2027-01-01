//! The C# declarations the model needs, read from the syntax tree.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::SourceFile;

use super::names::{self, Decl, Seen};
use tree_sitter::{Node, Parser};

use crate::csharp::syntax;

#[derive(Debug, Clone)]
pub(super) struct Attribute {
    pub name: String,
    /// Positional arguments, then `Name = value` ones; a literal or `nameof`
    /// as its value.
    pub args: Vec<String>,
    pub named: BTreeMap<String, String>,
    /// An argument is neither a literal nor `nameof`: its value is not known.
    pub unread: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Property {
    pub name: String,
    pub ty: String,
    pub attributes: Vec<Attribute>,
    /// A property EF maps by convention: public, not static, with a setter.
    pub settable: bool,
    /// Has no setter but stores a value (`{ get; }`), not computed.
    pub get_only: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Class {
    pub name: String,
    pub bases: Vec<String>,
    pub attributes: Vec<Attribute>,
    pub properties: Vec<Property>,
    /// `#nullable` or the project's `<Nullable>`.
    pub nullable_context: bool,
    pub project: String,
    pub file: usize,
    pub is_abstract: bool,
    pub generic: bool,
    /// Byte ranges of the method declarations, by name.
    pub methods: Vec<(String, usize, usize)>,
    /// More than one declaration with this name (and not `partial`).
    pub ambiguous: bool,
    pub namespace: String,
}

pub(super) struct Code<'a> {
    pub files: Vec<(&'a SourceFile, tree_sitter::Tree)>,
    pub classes: BTreeMap<String, Class>,
    /// Enum name to underlying type.
    pub enums: BTreeMap<String, String>,
    /// Further declarations of a name, told apart after all files are read.
    others: Vec<Class>,
}

pub(super) fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}

pub(super) fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

/// Every node below `node` (itself too), in source order.
pub(super) fn all(node: Node<'_>) -> Vec<Node<'_>> {
    let mut found = vec![node];
    let mut at = 0;
    while at < found.len() {
        let next = children(found[at]);
        found.extend(next);
        at += 1;
    }
    found.sort_by_key(Node::start_byte);
    found
}

/// The text a string literal or a `nameof(..)` gives; `None` for every other
/// expression, and for an escape this does not decode.
pub(super) fn string_of(node: Node<'_>, source: &str) -> Option<String> {
    let written = text(node, source);
    match node.kind() {
        "string_literal" => syntax::string_value(node, source),
        "verbatim_string_literal" => Some(
            written
                .strip_prefix("@\"")?
                .strip_suffix('"')?
                .replace("\"\"", "\""),
        ),
        "raw_string_literal" => {
            let inner = written.trim_matches('"');
            (!inner.contains('\n')).then(|| inner.to_owned())
        }
        "invocation_expression" => {
            let called = syntax::bare(text(node.child_by_field_name("function")?, source));
            (called == "nameof").then_some(())?;
            let arguments = children(node.child_by_field_name("arguments")?);
            let [only] = arguments[..] else { return None };
            let value = *children(only).last()?;
            let last = match value.kind() {
                "member_access_expression" => value.child_by_field_name("name")?,
                _ => value,
            };
            Some(syntax::bare(text(last, source)))
        }
        _ => None,
    }
}

/// `System.DateTime?` as `DateTime?`; generic arguments are kept.
pub(super) fn short_type(ty: &str) -> String {
    let ty = ty.trim();
    let head = ty.split('<').next().unwrap_or(ty);
    let skip = head.rfind(['.', ':']).map_or(0, |i| i + 1);
    syntax::bare(&ty[skip..])
}

fn attributes(node: Node<'_>, source: &str) -> Vec<Attribute> {
    let mut out = Vec::new();
    for list in children(node) {
        if list.kind() != "attribute_list" {
            continue;
        }
        for attribute in children(list) {
            if attribute.kind() != "attribute" {
                continue;
            }
            let Some(name) = attribute.child_by_field_name("name") else {
                continue;
            };
            let name = short_type(text(name, source));
            let mut a = Attribute {
                name: name.strip_suffix("Attribute").unwrap_or(&name).to_owned(),
                args: Vec::new(),
                named: BTreeMap::new(),
                unread: false,
            };
            for list in children(attribute) {
                if list.kind() != "attribute_argument_list" {
                    continue;
                }
                for argument in children(list) {
                    let parts = children(argument);
                    let Some(value) = parts.last() else { continue };
                    let written = string_of(*value, source).unwrap_or_else(|| {
                        a.unread |= !(value.kind().ends_with("_literal")
                            && !value.kind().ends_with("string_literal"));
                        syntax::canonical(*value, source)
                    });
                    let tokens = syntax::tokens(argument, source);
                    match tokens.as_slice() {
                        [(key, _), (sign, _), ..] if *sign == "=" => {
                            a.named.insert(syntax::bare(key), written);
                        }
                        _ => a.args.push(written),
                    }
                }
            }
            out.push(a);
        }
    }
    out
}

fn modifiers<'s>(node: Node<'_>, source: &'s str) -> Vec<&'s str> {
    children(node)
        .into_iter()
        .filter(|c| c.kind() == "modifier")
        .map(|c| text(c, source))
        .collect()
}

fn property(node: Node<'_>, source: &str) -> Option<Property> {
    let name = syntax::bare(text(node.child_by_field_name("name")?, source));
    let ty = short_type(text(node.child_by_field_name("type")?, source));
    let words = modifiers(node, source);
    let mut set = false;
    let mut auto_get = false;
    if let Some(list) = children(node)
        .into_iter()
        .find(|c| c.kind() == "accessor_list")
    {
        for accessor in children(list) {
            let mut cursor = accessor.walk();
            let head = accessor
                .children(&mut cursor)
                .map(|c| text(c, source))
                .find(|w| matches!(*w, "get" | "set" | "init"));
            match head {
                Some("set" | "init") => set = true,
                Some("get") => {
                    auto_get = accessor.child_by_field_name("body").is_none()
                        && text(accessor, source).ends_with(';');
                }
                _ => {}
            }
        }
    }
    let public = words.contains(&"public") && !words.contains(&"static");
    Some(Property {
        name,
        ty,
        attributes: attributes(node, source),
        settable: public && set,
        get_only: public && !set && auto_get,
    })
}

pub(super) fn namespace_of(node: Node<'_>, source: &str) -> String {
    let mut at = node;
    while let Some(parent) = at.parent() {
        at = parent;
        if at.kind() == "namespace_declaration"
            && let Some(name) = at.child_by_field_name("name")
        {
            return text(name, source).to_owned();
        }
    }
    // `namespace A.B;` holds for the whole file.
    children(at)
        .into_iter()
        .find(|n| n.kind() == "file_scoped_namespace_declaration")
        .and_then(|n| n.child_by_field_name("name"))
        .map_or_else(String::new, |n| text(n, source).to_owned())
}

/// A project file as MSBuild reads it: a comment sets nothing.
fn without_xml_comments(text: &str) -> String {
    let mut parts = text.split("<!--");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.split_once("-->").map_or("", |(_, rest)| rest));
    }
    out
}

/// The symbols `<DefineConstants>` of the project files set.
fn defined_symbols(projects: &[&SourceFile]) -> BTreeSet<String> {
    projects
        .iter()
        .flat_map(|p| {
            without_xml_comments(&p.text)
                .split("<DefineConstants>")
                .skip(1)
                .filter_map(|rest| rest.split("</DefineConstants>").next())
                .flat_map(|list| list.split(';'))
                .map(|s| s.trim().to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `a && !(b || c)`; `None` for a symbol the build sets on its own.
fn holds(condition: &str, defined: &BTreeSet<String>) -> Option<bool> {
    let spaced = ["(", ")", "!", "&&", "||"]
        .iter()
        .fold(condition.to_owned(), |c, t| c.replace(t, &format!(" {t} ")));
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    fn any(t: &[&str], at: &mut usize, d: &BTreeSet<String>) -> Option<bool> {
        let mut value = all_of(t, at, d)?;
        while t.get(*at) == Some(&"||") {
            *at += 1;
            value |= all_of(t, at, d)?;
        }
        Some(value)
    }
    fn all_of(t: &[&str], at: &mut usize, d: &BTreeSet<String>) -> Option<bool> {
        let mut value = one(t, at, d)?;
        while t.get(*at) == Some(&"&&") {
            *at += 1;
            value &= one(t, at, d)?;
        }
        Some(value)
    }
    fn one(t: &[&str], at: &mut usize, d: &BTreeSet<String>) -> Option<bool> {
        let token = *t.get(*at)?;
        *at += 1;
        match token {
            "!" => one(t, at, d).map(|v| !v),
            "(" => {
                let value = any(t, at, d);
                *at += 1;
                value
            }
            "true" => Some(true),
            "false" => Some(false),
            s if s == "DEBUG" || s == "RELEASE" || s.starts_with("NET") => None,
            s => Some(d.contains(s)),
        }
    }
    any(&tokens, &mut 0, defined)
}

/// The text with the lines the compiler leaves out blanked. A condition that
/// cannot be told keeps both sides.
pub(super) fn active(source: &str, defined: &BTreeSet<String>) -> String {
    // (this branch is built, an earlier branch was built)
    let mut stack: Vec<(bool, bool)> = Vec::new();
    let mut out = String::with_capacity(source.len());
    let hidden = syntax::not_code(source);
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let word = line.trim_start().trim_start_matches('\u{feff}');
        let at = start + line.len() - word.len();
        start += line.len();
        let word = word.split("//").next().unwrap_or_default().trim_end();
        // `# if(A)` is a directive; one inside a comment or a literal is not.
        let directive = word
            .strip_prefix('#')
            .filter(|_| !hidden.iter().any(|r| r.start < at && at < r.end))
            .map(str::trim_start);
        let (name, rest) = directive.map_or(("", ""), |d| {
            let end = d.find(|c: char| !c.is_ascii_alphabetic());
            d.split_at(end.unwrap_or(d.len()))
        });
        let mut keep = stack.iter().all(|s| s.0);
        match name {
            "if" => {
                let value = holds(rest, defined);
                stack.push((value != Some(false), value == Some(true)));
                keep = false;
            }
            "elif" => {
                if let Some(top) = stack.last_mut() {
                    let value = holds(rest, defined);
                    top.0 = !top.1 && value != Some(false);
                    top.1 |= value == Some(true);
                }
                keep = false;
            }
            "else" => {
                if let Some(top) = stack.last_mut() {
                    top.0 = !top.1;
                }
                keep = false;
            }
            "endif" => {
                stack.pop();
                keep = false;
            }
            _ => {}
        }
        if keep {
            out.push_str(line);
        } else {
            out.extend(line.chars().map(|c| match c {
                '\n' | '\r' => c.to_string(),
                c => " ".repeat(c.len_utf8()),
            }));
        }
    }
    out
}

/// The project folder of `path` and whether it enables nullable references.
fn project_of(path: &str, projects: &[&SourceFile]) -> (String, bool) {
    let mut home: Option<&SourceFile> = None;
    let mut shared = false;
    let mut best = 0;
    for p in projects {
        let folder = p.path.rsplit_once('/').map_or("", |(f, _)| f);
        let inside = folder.is_empty() || path.starts_with(&format!("{folder}/"));
        if !inside {
            continue;
        }
        if p.path.ends_with(".csproj") {
            if home.is_none() || folder.len() >= best {
                best = folder.len();
                home = Some(p);
            }
        } else if p.path.ends_with("Directory.Build.props") {
            shared |= p.text.contains("<Nullable>enable</Nullable>");
        }
    }
    let Some(home) = home else {
        return (String::new(), shared);
    };
    let enabled = if home.text.contains("<Nullable>") {
        home.text.contains("<Nullable>enable</Nullable>")
    } else {
        shared
    };
    (home.path.clone(), enabled)
}

impl<'a> Code<'a> {
    pub fn of(sources: &[&'a SourceFile], projects: &[&SourceFile]) -> Self {
        let mut parser = Parser::new();
        let ready = parser
            .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
            .is_ok();
        let mut code = Code {
            files: Vec::new(),
            classes: BTreeMap::new(),
            enums: BTreeMap::new(),
            others: Vec::new(),
        };
        let defined = defined_symbols(projects);
        let mut sorted: Vec<&'a SourceFile> = sources.to_vec();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        for file in sorted {
            if !ready || file.path.contains("/Migrations/") {
                continue;
            }
            // Parsed as the compiler sees it; the offsets stay the same.
            let built = active(&file.text, &defined);
            let Some(tree) = parser.parse(&built, None) else {
                continue;
            };
            let (project, mut nullable) = project_of(&file.path, projects);
            if file.text.contains("#nullable enable") {
                nullable = true;
            } else if file.text.contains("#nullable disable") {
                nullable = false;
            }
            let index = code.files.len();
            for node in all(tree.root_node()) {
                code.declare(node, &file.text, index, &project, nullable);
            }
            code.files.push((file, tree));
        }
        let texts: Vec<(&str, &str)> = sources
            .iter()
            .map(|f| (f.path.as_str(), f.text.as_str()))
            .collect();
        let homes: Vec<(&str, &str)> = projects
            .iter()
            .map(|f| (f.path.as_str(), f.text.as_str()))
            .collect();
        code.resolve(&Seen::of(&texts, &homes));
        code
    }

    /// Of two classes with one name, the one the database context means
    /// (`names.rs`). Two it can mean leave the class ambiguous.
    fn resolve(&mut self, seen: &Seen) {
        let contexts: Vec<(usize, String)> = self
            .classes
            .values()
            .filter(|c| c.bases.iter().any(|b| b.contains("DbContext")))
            .map(|c| (c.file, c.namespace.clone()))
            .collect();
        let others = std::mem::take(&mut self.others);
        let shared: BTreeSet<String> = others.iter().map(|c| c.name.clone()).collect();
        for name in shared {
            let mut all: Vec<Class> = others.iter().filter(|c| c.name == name).cloned().collect();
            let Some(kept) = self.classes.get(&name) else {
                continue;
            };
            all.push(kept.clone());
            // What the contexts that name it mean; they have to agree.
            let meant: Vec<usize> = contexts
                .iter()
                .filter_map(|(file, namespace)| {
                    let (source, _) = &self.files[*file];
                    let mut imports = names::usings(&source.text);
                    imports.extend(seen.globals(&source.path).iter().cloned());
                    let imports: Vec<&str> = imports.iter().map(String::as_str).collect();
                    seen.meant(&name, &source.path, namespace, &imports, &|short| {
                        all.iter()
                            .enumerate()
                            .filter(|(_, c)| c.name == short)
                            .map(|(at, c)| {
                                let d = Decl {
                                    namespace: &c.namespace,
                                    name: &c.name,
                                    file: &self.files[c.file].0.path,
                                };
                                (d, at)
                            })
                            .collect()
                    })
                })
                .flatten()
                .collect();
            // The parts of a partial class are one type.
            let one = meant.first().and_then(|first| {
                let first = &all[*first];
                meant
                    .iter()
                    .all(|i| all[*i].namespace == first.namespace)
                    .then(|| first.clone())
            });
            let Some(kept) = self.classes.get_mut(&name) else {
                continue;
            };
            match one {
                Some(one) if one.namespace != kept.namespace => *kept = one,
                Some(_) => {}
                None => kept.ambiguous = true,
            }
        }
    }

    fn declare(
        &mut self,
        node: Node<'_>,
        source: &str,
        file: usize,
        project: &str,
        nullable: bool,
    ) {
        let kind = node.kind();
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        let name = syntax::bare(text(name, source));
        let base_list = children(node).into_iter().find(|c| c.kind() == "base_list");
        if kind == "enum_declaration" {
            let under = base_list.map_or_else(
                || "int".to_owned(),
                |b| text(b, source).trim_start_matches(':').trim().to_owned(),
            );
            self.enums.insert(name, under);
            return;
        }
        if !matches!(kind, "class_declaration" | "record_declaration") {
            return;
        }
        let words = modifiers(node, source);
        let mut class = Class {
            namespace: namespace_of(node, source),
            name: name.clone(),
            attributes: attributes(node, source),
            nullable_context: nullable,
            project: project.to_owned(),
            file,
            is_abstract: words.contains(&"abstract"),
            generic: children(node)
                .iter()
                .any(|c| c.kind() == "type_parameter_list"),
            ..Class::default()
        };
        if let Some(list) = base_list {
            class.bases = children(list)
                .into_iter()
                .filter(|c| c.kind() != "argument_list")
                .map(|c| short_type(text(c, source)))
                .collect();
        }
        if let Some(body) = node.child_by_field_name("body") {
            for member in children(body) {
                match member.kind() {
                    "property_declaration" => class.properties.extend(property(member, source)),
                    "method_declaration" => {
                        if let Some(m) = member.child_by_field_name("name") {
                            class.methods.push((
                                syntax::bare(text(m, source)),
                                member.start_byte(),
                                member.end_byte(),
                            ));
                        }
                    }
                    k if k.starts_with("preproc")
                        && all(member)
                            .iter()
                            .any(|n| n.kind() == "property_declaration") =>
                    {
                        class.ambiguous = true;
                    }
                    _ => {}
                }
            }
        }
        match self.classes.get_mut(&name) {
            Some(old) if words.contains(&"partial") => {
                old.properties.extend(class.properties);
                old.bases.extend(class.bases);
                old.attributes.extend(class.attributes);
            }
            Some(_) => self.others.push(class),
            None => {
                self.classes.insert(name, class);
            }
        }
    }

    pub fn source(&self, file: usize) -> &'a str {
        &self.files[file].0.text
    }

    /// The method declaration `name` of `class`.
    pub fn method<'t>(&'t self, class: &Class, name: &str) -> Vec<Node<'t>> {
        let root = self.files[class.file].1.root_node();
        class
            .methods
            .iter()
            .filter(|m| m.0 == name)
            .filter_map(|m| root.descendant_for_byte_range(m.1, m.2))
            .collect()
    }
}
