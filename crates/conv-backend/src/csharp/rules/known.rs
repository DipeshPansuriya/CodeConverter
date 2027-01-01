//! Two facts about the source that a write route needs (row 2983). Each is
//! worked out once at analysis, only with saving reviewed, and kept with the
//! application: the `[GeneratedRegex]` methods the translator writes out, and
//! where a request marker of the Mediator packages means the package's own.

use std::collections::BTreeSet;

use conv_core::model::Project;
use tree_sitter::{Node, Tree};

use crate::csharp::{packages, syntax};

use super::public::build;

/// Each package with the namespace and the markers it declares.
const MARKERS: &[(&str, &str, &[&str])] = &[
    (
        "Mediator.Abstractions",
        "Mediator",
        &["IRequest", "ICommand", "IQuery"],
    ),
    ("MediatR", "MediatR", &["IRequest"]),
    ("MediatR.Contracts", "MediatR", &["IRequest"]),
];

struct File<'a> {
    path: &'a str,
    text: &'a str,
    tree: Tree,
}

/// Every C# file of the project; `None` if one cannot be parsed.
fn parsed(project: &Project) -> Option<Vec<File<'_>>> {
    project
        .files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().ends_with(".cs"))
        .map(|f| {
            let text = f.text.trim_start_matches('\u{feff}');
            syntax::parse(text).map(|tree| File {
                path: &f.path,
                text,
                tree,
            })
        })
        .collect()
}

fn nodes(root: Node<'_>) -> Vec<Node<'_>> {
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let node = found[at];
        found.extend(node.children(&mut node.walk()));
        at += 1;
    }
    found
}

fn named(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|c| c.kind() != "comment")
        .collect()
}

fn word<'a>(file: &File<'a>, node: Node<'_>) -> &'a str {
    &file.text[node.byte_range()]
}

fn is_name_of(node: Node<'_>, parent: Node<'_>) -> bool {
    parent.child_by_field_name("name") == Some(node)
}

/// Whether the project gives `name` a meaning of its own: a type, a type
/// parameter or an alias.
fn taken(files: &[File<'_>], aliases: &BTreeSet<String>, name: &str) -> bool {
    aliases.contains(name)
        || files.iter().any(|f| {
            nodes(f.tree.root_node()).into_iter().any(|n| {
                if n.kind() != "identifier" || word(f, n) != name {
                    return false;
                }
                let Some(parent) = n.parent() else {
                    return false;
                };
                let declares = matches!(
                    parent.kind(),
                    "class_declaration"
                        | "interface_declaration"
                        | "struct_declaration"
                        | "record_declaration"
                        | "enum_declaration"
                        | "delegate_declaration"
                        | "type_parameter"
                );
                let alias = parent.kind() == "using_directive"
                    && parent.children(&mut parent.walk()).any(|c| c.kind() == "=");
                declares && is_name_of(n, parent) || alias && named(parent).first() == Some(&n)
            })
        })
}

/// `(path, namespace)` of each plain `using` that holds for a whole file; the
/// path of a `global using` is empty.
fn usings<'a>(files: &[File<'a>]) -> BTreeSet<(&'a str, &'a str)> {
    let mut found = BTreeSet::new();
    for file in files {
        for node in named(file.tree.root_node()) {
            if node.kind() != "using_directive" {
                continue;
            }
            let line = word(file, node).trim_end_matches(';').trim();
            let (global, line) = match line.strip_prefix("global ") {
                Some(rest) => (true, rest.trim()),
                None => (false, line),
            };
            let Some(space) = line.strip_prefix("using ") else {
                continue;
            };
            found.insert((if global { "" } else { file.path }, space.trim()));
        }
    }
    found
}

/// `path|name`: in this file `name` is the marker interface of a Mediator
/// package the project references, which has no members.
pub(super) fn markers(project: &Project) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Some(files) = parsed(project) else {
        return found;
    };
    let used = packages::used(project);
    let aliases = build::brought(project, &|_| false).aliases;
    let usings = usings(&files);
    for (package, space, names) in MARKERS {
        if !used.iter().any(|p| p.name.eq_ignore_ascii_case(package)) {
            continue;
        }
        for name in *names {
            if taken(&files, &aliases, name) {
                continue;
            }
            for file in &files {
                if usings.contains(&("", *space)) || usings.contains(&(file.path, *space)) {
                    found.insert(format!("{}|{name}", file.path));
                }
            }
        }
    }
    found
}

/// What one pattern matches: a test of `conv_c`, and whether a run is one match.
pub(super) struct Atom {
    /// Whether `conv_c` matches, as Rust.
    pub(super) test: String,
    /// Whether a run of matches is one match (`+`).
    pub(super) run: bool,
}

/// One character, or `\s`, or an escaped mark, as a test of `conv_c`.
/// `\w`, `\d`, `.` and the rest have no exact Rust form: refused.
fn single(chars: &[char], at: &mut usize) -> Option<(Option<char>, String)> {
    let mut next = || {
        let found = chars.get(*at).copied();
        *at += 1;
        found
    };
    let first = next()?;
    let literal = match first {
        '\\' => match next()? {
            's' => return Some((None, "conv_c.is_whitespace()".into())),
            mark if mark.is_ascii_punctuation() => mark,
            _ => return None,
        },
        other if other.is_ascii() && !other.is_ascii_control() => other,
        _ => return None,
    };
    Some((Some(literal), format!("conv_c == {literal:?}")))
}

fn atom(pattern: &str) -> Option<Atom> {
    let chars: Vec<char> = pattern.chars().collect();
    let (body, run) = match chars.split_last() {
        Some(('+', body)) => (body, true),
        _ => (&chars[..], false),
    };
    let mut at = 0;
    let test = if body.first() == Some(&'[') {
        (body.last() == Some(&']') && body.len() > 2).then_some(())?;
        let negated = body[1] == '^';
        let inside = &body[if negated { 2 } else { 1 }..body.len() - 1];
        let mut tests = Vec::new();
        while at < inside.len() {
            // A class in a class, or a subtraction, is not read.
            (inside[at] != '[' && inside[at] != ']').then_some(())?;
            let (low, test) = single(inside, &mut at)?;
            if inside.get(at) == Some(&'-') && at + 1 < inside.len() {
                at += 1;
                (inside[at] != '[').then_some(())?;
                let (high, _) = single(inside, &mut at)?;
                let (low, high) = (low?, high?);
                (low <= high).then_some(())?;
                tests.push(format!("({low:?}..={high:?}).contains(&conv_c)"));
            } else {
                tests.push(test);
            }
        }
        (!tests.is_empty()).then_some(())?;
        let any = tests.join(" || ");
        if negated { format!("!({any})") } else { any }
    } else {
        // Outside a class these have a meaning of their own.
        (!matches!(
            body.first(),
            Some('.' | '^' | '$' | '|' | '(' | ')' | '*' | '+' | '?' | '{')
        ))
        .then_some(())?;
        let (_, test) = single(body, &mut at)?;
        (at == body.len()).then_some(())?;
        test
    };
    Some(Atom { test, run })
}

/// The one fact about a `[GeneratedRegex]` member, for the walk and for the
/// translator: what it matches, when it is exactly that declaration and the
/// pattern is one that is written out.
pub(super) fn pattern(text: &str, method: Node<'_>) -> Option<Atom> {
    if !generated(text, method) {
        return None;
    }
    let attribute = nodes(method)
        .into_iter()
        .find(|n| n.kind() == "attribute")?;
    let list = named(attribute)
        .into_iter()
        .find(|c| c.kind() == "attribute_argument_list")?;
    let [argument] = named(list)[..] else {
        return None;
    };
    atom(&syntax::string_value(argument.named_child(0)?, text)?)
}

/// The declaration is `[GeneratedRegex("..")] partial Regex Name();` and
/// nothing more.
fn generated(source: &str, method: Node<'_>) -> bool {
    let mut lists = 0;
    let mut partial = false;
    for part in named(method) {
        match part.kind() {
            "attribute_list" => {
                lists += 1;
                let [attribute] = named(part)[..] else {
                    return false;
                };
                let name = attribute.child_by_field_name("name");
                if name.map(|n| &source[n.byte_range()]) != Some("GeneratedRegex") {
                    return false;
                }
                let arguments = named(attribute)
                    .into_iter()
                    .find(|c| c.kind() == "attribute_argument_list");
                let arguments = arguments.map(named).unwrap_or_default();
                let [argument] = arguments[..] else {
                    return false;
                };
                let plain = argument.child_count() == 1
                    && argument
                        .named_child(0)
                        .and_then(|v| syntax::string_value(v, source))
                        .is_some();
                if !plain {
                    return false;
                }
            }
            "modifier" => partial |= &source[part.byte_range()] == "partial",
            _ => {}
        }
    }
    let returns = method
        .child_by_field_name("returns")
        .or_else(|| method.child_by_field_name("type"));
    let empty = method
        .child_by_field_name("parameters")
        .is_some_and(|p| named(p).is_empty());
    lists == 1
        && partial
        && empty
        && returns.map(|r| &source[r.byte_range()]) == Some("Regex")
        && method.child_by_field_name("body").is_none()
        && method.child_by_field_name("type_parameters").is_none()
}

fn enclosing<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut at = node.parent()?;
    while at.kind() != kind {
        at = at.parent()?;
    }
    Some(at)
}

/// `Name().Replace(input, "text")` in a method of `class`: the one use the
/// translator writes out.
fn replaces(file: &File<'_>, name: Node<'_>, class: Node<'_>) -> bool {
    let shape = || {
        let call = name.parent()?;
        (call.kind() == "invocation_expression"
            && call.child_by_field_name("function") == Some(name)
            && named(call.child_by_field_name("arguments")?).is_empty())
        .then_some(())?;
        let member = call.parent()?;
        (member.kind() == "member_access_expression"
            && member.child_by_field_name("expression") == Some(call)
            && word(file, member.child_by_field_name("name")?) == "Replace")
            .then_some(())?;
        let outer = member.parent()?;
        (outer.kind() == "invocation_expression"
            && outer.child_by_field_name("function") == Some(member))
        .then_some(())?;
        let [_, with] = named(outer.child_by_field_name("arguments")?)[..] else {
            return None;
        };
        let with = syntax::string_value(with.named_child(0)?, file.text)?;
        (!with.contains('$')).then_some(())?;
        enclosing(outer, "method_declaration")?;
        (enclosing(outer, "class_declaration")? == class).then_some(())
    };
    shape().is_some()
}

/// `(path, start byte)` of each `[GeneratedRegex]` method every mention of
/// which is a use the translator writes out, so that the walk of a write need
/// not ask for its code.
pub(super) fn regexes(project: &Project) -> BTreeSet<(String, usize)> {
    let mut found = BTreeSet::new();
    let Some(files) = parsed(project) else {
        return found;
    };
    let aliases = build::brought(project, &|_| false).aliases;
    let ours = ["GeneratedRegex", "GeneratedRegexAttribute", "Regex"];
    if ours.iter().any(|name| taken(&files, &aliases, name)) {
        return found;
    }
    for file in &files {
        for method in nodes(file.tree.root_node()) {
            if method.kind() != "method_declaration" || pattern(file.text, method).is_none() {
                continue;
            }
            let (Some(declared), Some(class)) = (
                method.child_by_field_name("name"),
                enclosing(method, "class_declaration"),
            ) else {
                continue;
            };
            let name = word(file, declared);
            let only = files.iter().all(|other| {
                nodes(other.tree.root_node()).into_iter().all(|n| {
                    n.kind() != "identifier"
                        || word(other, n) != name
                        || other.path == file.path && (n == declared || replaces(other, n, class))
                })
            });
            if only {
                found.insert((file.path.to_owned(), method.start_byte()));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::*;

    fn names(more: &str) -> usize {
        let project = Project {
            root: "/x".into(),
            files: vec![
                SourceFile::new("A.cs", "using Mediator;\nnamespace Shop;\n"),
                SourceFile::new("B.cs", more),
                SourceFile::new(
                    "App.csproj",
                    r#"<Project><ItemGroup><PackageReference Include="Mediator.Abstractions" /></ItemGroup></Project>"#,
                ),
            ],
            skipped: Vec::new(),
        };
        markers(&project).len()
    }

    #[test]
    fn a_name_the_project_gives_a_meaning_is_not_the_package_marker() {
        assert_eq!(names("namespace Shop;"), 3);
        for more in [
            "global using IRequest = System.IDisposable;",
            "namespace Shop; public record IRequest;",
            "namespace Shop; public class Box<IRequest> { }",
        ] {
            assert_eq!(names(more), 2, "{more}");
        }
    }

    /// Row 2983: the walk lets a `[GeneratedRegex]` member by only when it is
    /// one the translator writes out: the same proof, asked in one place.
    #[test]
    fn a_pattern_the_translator_refuses_is_not_let_by_the_walk() {
        let used = |pattern: &str| {
            let source = format!(
                "using System.Text.RegularExpressions;\nnamespace Shop; public static partial class Slug {{ public static string Of(string s) => Bad().Replace(s, \"-\"); [GeneratedRegex({pattern})] private static partial Regex Bad(); }}"
            );
            let project = Project {
                root: "/x".into(),
                files: vec![SourceFile::new("A.cs", &source)],
                skipped: Vec::new(),
            };
            regexes(&project).len()
        };
        assert_eq!(used("\"[^a-z]+\""), 1);
        assert_eq!(used("\"\\\\s\""), 1);
        for refused in [
            "\"\\\\w+\"",
            "\"a|b\"",
            "\"[^a-z]+\", RegexOptions.IgnoreCase",
        ] {
            assert_eq!(used(refused), 0, "{refused}");
        }
    }
}
