//! Generic repositories (row 3007): `Repository<T>` has no type to write, so one
//! ordinary class is made per used `T`, and the ordinary rules convert it. The
//! class is the template's own text with `T` replaced, put after the text of its
//! file, so every node and symbol is a real one.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::Project;
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser, Tree};

use super::names::{Decl, Seen};
use super::read::{all, children, namespace_of, text};

/// The setting of every file: a [`Closed`] table.
pub(crate) const GENERICS: &str = "generics";
/// The setting of a file with templates: its text with the classes made.
pub(crate) const EXPANDED: &str = "generics_text";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Closed {
    /// (template, `T`, the class or interface made for it)
    pub made: Vec<(String, String, String)>,
    /// (template class, `T`, the class without interfaces others derive from)
    pub bases: Vec<(String, String, String)>,
    /// (template, `T`, why none was made)
    pub refused: Vec<(String, String, String)>,
    /// Why a repository call with a specification is left as written.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Closed {
    /// The row of a written `Name<Arg>`, by the short names of both.
    fn row<'a>(
        rows: &'a [(String, String, String)],
        written: &str,
    ) -> Option<&'a (String, String, String)> {
        let (head, rest) = written.trim().split_once('<')?;
        // A base may hand on its arguments: `Repository<T>(context)`.
        let (arg, after) = rest.split_once('>')?;
        if arg.contains(['<', ',']) || !(after.is_empty() || after.starts_with('(')) {
            return None;
        }
        let (head, arg) = (short(head), short(arg));
        rows.iter().find(|r| r.0 == head && r.1 == arg)
    }

    pub(crate) fn name(&self, written: &str) -> Option<&str> {
        Self::row(&self.made, written).map(|r| r.2.as_str())
    }

    pub(crate) fn base(&self, written: &str) -> Option<&str> {
        Self::row(&self.bases, written).map(|r| r.2.as_str())
    }

    pub(crate) fn why_not(&self, written: &str) -> Option<&str> {
        Self::row(&self.refused, written).map(|r| r.2.as_str())
    }
}

fn short(name: &str) -> &str {
    name.trim()
        .rsplit(['.', ':'])
        .next()
        .unwrap_or_default()
        .trim()
}

struct Source<'a> {
    path: &'a str,
    text: &'a str,
    tree: Tree,
}

struct Template<'t> {
    file: usize,
    node: Node<'t>,
    name: &'t str,
    param: &'t str,
}

/// The name and type arguments of `Name<A, B>`.
fn parts<'s>(node: Node<'_>, source: &'s str) -> Option<(&'s str, Vec<&'s str>)> {
    (node.kind() == "generic_name").then_some(())?;
    let found = children(node);
    let name = text(*found.first()?, source);
    let list = found.iter().find(|c| c.kind() == "type_argument_list")?;
    Some((
        name,
        children(*list)
            .into_iter()
            .map(|a| text(a, source))
            .collect(),
    ))
}

fn name_of<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    node.child_by_field_name("name")
        .map_or("", |n| text(n, source))
}

fn modified(node: Node<'_>, source: &str, wanted: &str) -> bool {
    children(node)
        .into_iter()
        .any(|c| c.kind() == "modifier" && text(c, source) == wanted)
}

fn type_params<'s>(node: Node<'_>, source: &'s str) -> Vec<&'s str> {
    children(node)
        .into_iter()
        .filter(|c| c.kind() == "type_parameter_list")
        .flat_map(children)
        .map(|p| name_of(p, source))
        .collect()
}

/// `Name<Arg>` in the base list.
fn generic_bases<'s>(node: Node<'_>, source: &'s str) -> Vec<(&'s str, Vec<&'s str>)> {
    children(node)
        .into_iter()
        .filter(|c| c.kind() == "base_list")
        .flat_map(all)
        .filter_map(|n| parts(n, source))
        .collect()
}

fn is_type(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "class_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "record_struct_declaration"
            | "struct_declaration"
            | "enum_declaration"
    )
}

/// The namespace a block around the declaration gives it.
fn block_namespace(node: Node<'_>, source: &str) -> Option<String> {
    let mut names = Vec::new();
    let mut at = node.parent();
    while let Some(up) = at {
        if up.kind() == "namespace_declaration" {
            names.push(name_of(up, source).to_owned());
        }
        at = up.parent();
    }
    names.reverse();
    (!names.is_empty()).then(|| names.join("."))
}

/// What all the types of the project say about a name.
struct Types<'t> {
    by_name: BTreeMap<&'t str, Vec<(usize, Node<'t>)>>,
}

impl<'t> Types<'t> {
    /// Why `T` as this class would not mean what the type parameter meant.
    fn changes(
        &self,
        sources: &'t [Source<'t>],
        name: &str,
        space: Option<&str>,
        depth: usize,
    ) -> Option<String> {
        for (file, node) in self.by_name.get(name)? {
            // Of two types of one name, only the one that `T` is.
            if space.is_some_and(|space| namespace_of(*node, sources[*file].text) != space) {
                continue;
            }
            let source = sources[*file].text;
            // A constraint: what matters is how the class implements it.
            if node.kind() == "interface_declaration" && depth > 0 {
                continue;
            }
            if node.kind() != "class_declaration" {
                return Some(format!("`{name}` is not a plain class"));
            }
            for member in all(*node) {
                let hides = modified(member, source, "new");
                let explicit = children(member)
                    .into_iter()
                    .any(|c| c.kind() == "explicit_interface_specifier");
                if hides || explicit || member.kind() == "operator_declaration" {
                    return Some(format!(
                        "`{name}` has a member that means something else through `T`"
                    ));
                }
            }
            let bases = children(*node)
                .into_iter()
                .filter(|c| c.kind() == "base_list")
                .flat_map(children);
            for base in bases {
                let base = short(text(base, source));
                if depth < 8
                    && base != name
                    && let Some(why) = self.changes(sources, base, None, depth + 1)
                {
                    return Some(why);
                }
            }
        }
        None
    }
}

/// Why no class is made from this template, whatever `T` is.
fn unfit(node: Node<'_>, source: &str) -> Option<&'static str> {
    if modified(node, source, "partial") {
        return Some("it is partial");
    }
    if modified(node, source, "static") {
        return Some("it is static");
    }
    let body = node.child_by_field_name("body")?;
    let mut methods = BTreeSet::new();
    for member in children(body) {
        if is_type(member) {
            return Some("it has a nested type");
        }
        let held = matches!(member.kind(), "field_declaration" | "property_declaration");
        if held && modified(member, source, "static") {
            return Some("it has static state, one for each `T`");
        }
        if member.kind() == "method_declaration" {
            let count = member
                .child_by_field_name("parameters")
                .map_or(0, |p| children(p).len());
            if !methods.insert((name_of(member, source), count)) {
                return Some("it has overloads that could differ only by `T`");
            }
        }
    }
    None
}

/// The text of the template as the class for `arg`.
fn written(
    source: &str,
    template: &Template<'_>,
    // `T` by its short name, and as this file has to write it.
    (arg, full): (&str, &str),
    made: &str,
    named: &BTreeMap<&str, String>,
    overridden: &BTreeSet<&str>,
    interfaces: &BTreeSet<&str>,
) -> Result<String, &'static str> {
    let root = template.node;
    let plain = !interfaces.is_empty() && made.contains("Base_");
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        let range = node.byte_range();
        match node.kind() {
            "type_parameter_list" | "type_parameter_constraints_clause" => {
                edits.push((range.start, range.end, String::new()));
                continue;
            }
            "invocation_expression"
                if node
                    .child_by_field_name("function")
                    .is_some_and(|f| text(f, source) == "nameof")
                    && all(node).iter().any(|n| {
                        n.kind() == "identifier" && text(*n, source) == template.param
                    }) =>
            {
                return Err("it asks for the name of `T`");
            }
            "generic_name" => {
                if let Some((head, args)) = parts(node, source)
                    && let Some(class) = named.get(head)
                {
                    if args.len() == 1 && (args[0] == template.param || short(args[0]) == arg) {
                        edits.push((range.start, range.end, class.clone()));
                        continue;
                    }
                    if args.iter().any(|a| {
                        a.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                            .any(|w| w == template.param)
                    }) {
                        return Err("it uses itself over a type built from `T`");
                    }
                }
            }
            // A base goes without the interfaces of the template.
            "base_list" if plain => {
                let kept: Vec<String> = children(node)
                    .into_iter()
                    .filter_map(|base| {
                        let (head, _) = parts(base, source).unwrap_or((text(base, source), vec![]));
                        match named.get(head) {
                            Some(_) if interfaces.contains(head) => None,
                            Some(_) => Some(format!("{head}Base_{arg}")),
                            None => Some(text(base, source).to_owned()),
                        }
                    })
                    .collect();
                let kept = if kept.is_empty() {
                    String::new()
                } else {
                    format!(": {}", kept.join(", "))
                };
                edits.push((range.start, range.end, kept));
                continue;
            }
            // With nothing to override it, `virtual` changes nothing.
            "modifier" if text(node, source) == "virtual" => {
                let name = node
                    .parent()
                    .map(|p| name_of(p, source))
                    .unwrap_or_default();
                if !overridden.contains(name) {
                    edits.push((range.start, range.end, String::new()));
                }
                continue;
            }
            "identifier" => {
                let parent = node.parent();
                let is_name = parent.is_some_and(|p| {
                    p.child_by_field_name("name")
                        .is_some_and(|n| n.id() == node.id())
                });
                let own_name = parent.is_some_and(|p| {
                    is_name && (p.id() == root.id() || p.kind() == "constructor_declaration")
                });
                if own_name {
                    edits.push((range.start, range.end, made.to_owned()));
                } else if text(node, source) == template.param {
                    // `x.T` or a variable of that name is another thing.
                    let another = is_name
                        && parent.is_some_and(|p| {
                            matches!(
                                p.kind(),
                                "member_access_expression"
                                    | "variable_declarator"
                                    | "member_binding_expression"
                            )
                        });
                    if another {
                        return Err("a member or variable has the name of `T`");
                    }
                    edits.push((range.start, range.end, full.to_owned()));
                }
            }
            _ => {}
        }
        work.extend(children(node));
    }
    edits.sort_by_key(|e| e.0);
    let mut out = String::new();
    let mut at = root.start_byte();
    for (start, end, with) in edits {
        out.push_str(source.get(at..start).unwrap_or_default());
        out.push_str(&with);
        at = end;
    }
    out.push_str(source.get(at..root.end_byte()).unwrap_or_default());
    Ok(out)
}

/// For each template family and `T`: `T` as written, its file and namespace.
type Uses<'t> = BTreeMap<(&'t str, &'t str), Vec<(&'t str, usize, String)>>;

/// The classes to make, and for each file with a template its longer text.
pub(crate) fn expand(project: &Project, here: &[String]) -> (Closed, BTreeMap<String, String>) {
    let mut table = Closed::default();
    let mut texts = BTreeMap::new();
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return (table, texts);
    }
    let sources: Vec<Source<'_>> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".cs") && here.contains(&f.path))
        .filter_map(|f| {
            Some(Source {
                path: &f.path,
                text: &f.text,
                tree: parser.parse(&f.text, None)?,
            })
        })
        .collect();

    let texts_of = |wanted: &dyn Fn(&str) -> bool| -> Vec<(&str, &str)> {
        let files = project.files.iter().filter(|f| wanted(&f.path));
        files.map(|f| (f.path.as_str(), f.text.as_str())).collect()
    };
    let seen = Seen::of(
        &texts_of(&|p| p.ends_with(".cs") && here.contains(&p.to_owned())),
        &texts_of(&|p| p.ends_with(".csproj") || p.ends_with("Directory.Build.props")),
    );
    let mut types = Types {
        by_name: BTreeMap::new(),
    };
    let mut templates: BTreeMap<&str, Vec<Template<'_>>> = BTreeMap::new();
    for (file, source) in sources.iter().enumerate() {
        conv_core::stop::point();
        for node in all(source.tree.root_node()) {
            if !is_type(node) {
                continue;
            }
            let name = name_of(node, source.text);
            let params = type_params(node, source.text);
            if params.is_empty() {
                types.by_name.entry(name).or_default().push((file, node));
                continue;
            }
            let outer = node.parent().is_some_and(|p| {
                is_type(p) || p.kind() == "declaration_list" && p.parent().is_some_and(is_type)
            });
            let kind = matches!(node.kind(), "class_declaration" | "interface_declaration");
            if let [param] = params.as_slice()
                && kind
                && !outer
            {
                templates.entry(name).or_default().push(Template {
                    file,
                    node,
                    name,
                    param,
                });
            }
        }
    }
    // A name two declarations have is not told apart by its use.
    let templates: BTreeMap<&str, Template<'_>> = templates
        .into_iter()
        .filter(|(name, found)| found.len() == 1 && !types.by_name.contains_key(name))
        .filter_map(|(name, mut found)| Some((name, found.pop()?)))
        .collect();

    // Templates over each other stand or fall together.
    let mut family: BTreeMap<&str, &str> = templates.keys().map(|n| (*n, *n)).collect();
    for (name, one) in &templates {
        for (base, _) in generic_bases(one.node, sources[one.file].text) {
            let (Some(a), Some(b)) = (family.get(name).copied(), family.get(base).copied()) else {
                continue;
            };
            for root in family.values_mut() {
                if *root == b {
                    *root = a;
                }
            }
        }
    }
    // A repository: what asks its context for the set of `T`.
    let repository: BTreeSet<&str> = templates
        .values()
        .filter(|t| {
            let asked = format!("Set<{}>()", t.param);
            // Ardalis: the package's base class asks the context for the set.
            let packaged = generic_bases(t.node, sources[t.file].text)
                .iter()
                .any(|(base, args)| *base == "RepositoryBase" && args == &[t.param]);
            packaged
                || all(t.node).iter().any(|n| {
                    n.kind() == "invocation_expression"
                        && text(*n, sources[t.file].text)
                            .split_whitespace()
                            .collect::<String>()
                            .ends_with(&asked)
                })
        })
        .filter_map(|t| family.get(t.name).copied())
        .collect();
    let taken = |name: &str| {
        family
            .get(name)
            .is_some_and(|root| repository.contains(root))
    };

    // Each use with a class of the project as `T`.
    let mut wanted: BTreeSet<(&str, &str)> = BTreeSet::new();
    // Where each was written: `T` as written, its file and namespace.
    let mut uses: Uses<'_> = BTreeMap::new();
    for (file, source) in sources.iter().enumerate() {
        for node in all(source.tree.root_node()) {
            if let Some((head, args)) = parts(node, source.text)
                && taken(head)
                && let [arg] = args.as_slice()
                && !arg.contains(['<', '?', '['])
                && let Some((arg, _)) = types.by_name.get_key_value(short(arg))
                && let Some(root) = family.get(head)
            {
                wanted.insert((root, arg));
                uses.entry((root, arg)).or_default().push((
                    args[0],
                    file,
                    namespace_of(node, source.text),
                ));
            }
        }
    }
    // And what a template asks of another over its own `T`.
    let mut work: Vec<(&str, &str)> = wanted.iter().copied().collect();
    while let Some((root, arg)) = work.pop() {
        for (name, one) in &templates {
            if family.get(name) != Some(&root) {
                continue;
            }
            let source = sources[one.file].text;
            for node in all(one.node) {
                if let Some((head, args)) = parts(node, source)
                    && args == [one.param]
                    && taken(head)
                    && let Some(other) = family.get(head)
                    && wanted.insert((other, arg))
                {
                    let from = uses.get(&(root, arg)).cloned().unwrap_or_default();
                    uses.insert((other, arg), from);
                    work.push((other, arg));
                }
            }
        }
    }

    let overridden: BTreeSet<&str> = sources
        .iter()
        .flat_map(|s| {
            all(s.tree.root_node())
                .into_iter()
                .filter(|n| modified(*n, s.text, "override"))
                .map(|n| name_of(n, s.text))
        })
        .collect();
    let interfaces: BTreeSet<&str> = templates
        .values()
        .filter(|t| t.node.kind() == "interface_declaration")
        .map(|t| t.name)
        .collect();
    // The template classes a class of the project derives from, and with what.
    let derived: BTreeSet<(&str, &str)> = sources
        .iter()
        .flat_map(|s| {
            all(s.tree.root_node())
                .into_iter()
                .filter(|n| is_type(*n) && type_params(*n, s.text).is_empty())
                .filter(|n| n.kind() == "class_declaration")
                .flat_map(|n| generic_bases(n, s.text))
        })
        .filter_map(|(head, args)| {
            let [arg] = args.as_slice() else { return None };
            (!interfaces.contains(head)).then_some((head, short(arg)))
        })
        .collect();
    let mut added: BTreeMap<usize, String> = BTreeMap::new();
    for (root, arg) in wanted {
        conv_core::stop::point();
        let members: Vec<&Template<'_>> = templates
            .values()
            .filter(|t| family.get(t.name) == Some(&root))
            .collect();
        // Every name of this `T`, of this family and those it asks.
        let named: BTreeMap<&str, String> = templates
            .keys()
            .filter(|n| taken(n))
            .map(|n| (*n, format!("{n}_{arg}")))
            .collect();
        // The one type that every use means as `T` (`names.rs`), with the
        // text that means it where the template stands.
        let declared = types.by_name.get(arg).map_or(&[][..], Vec::as_slice);
        let meant = |written: &str, file: usize, space: &str| -> Option<String> {
            let source = &sources[file];
            let mut imports = super::names::usings(source.text);
            imports.extend(seen.globals(source.path).iter().cloned());
            let imports: Vec<&str> = imports.iter().map(String::as_str).collect();
            let short = written.rsplit('.').next().unwrap_or(written);
            let found: Vec<(String, &str)> = types
                .by_name
                .get(short)
                .into_iter()
                .flatten()
                .map(|(file, node)| {
                    let source = &sources[*file];
                    (namespace_of(*node, source.text), source.path)
                })
                .collect();
            let mut full: Vec<String> =
                seen.meant(written, source.path, space, &imports, &|asked| {
                    let found = if asked == short { &found[..] } else { &[] };
                    found
                        .iter()
                        .map(|(namespace, file)| {
                            let d = Decl {
                                namespace,
                                name: short,
                                file,
                            };
                            (d, d.full())
                        })
                        .collect()
                })?;
            full.sort();
            full.dedup();
            (full.len() == 1).then(|| full.remove(0))
        };
        let spaces: BTreeSet<String> = declared
            .iter()
            .map(|(file, node)| namespace_of(*node, sources[*file].text))
            .collect();
        let chosen: Option<String> = if spaces.len() > 1 {
            let all: BTreeSet<Option<String>> = uses
                .get(&(root, arg))
                .into_iter()
                .flatten()
                .map(|(written, file, space)| meant(written, *file, space))
                .collect();
            match all.into_iter().collect::<Vec<_>>().as_slice() {
                [Some(full)] => full
                    .strip_suffix(arg)
                    .map(|space| space.trim_end_matches('.').to_owned()),
                _ => None,
            }
        } else {
            spaces.first().cloned()
        };
        let why = if chosen.is_none() {
            Some(format!("two types are named `{arg}`"))
        } else if let Some(name) = named
            .values()
            .find(|n| types.by_name.contains_key(n.as_str()))
        {
            Some(format!("the project already has a type `{name}`"))
        } else {
            types.changes(&sources, arg, chosen.as_deref(), 0)
        };
        // Written in full where the template's own file would not mean it.
        let qualified = |t: &Template<'_>| -> String {
            let space = chosen.clone().unwrap_or_default();
            if spaces.len() < 2 || space.is_empty() {
                return arg.to_owned();
            }
            let full = format!("{space}.{arg}");
            let here = namespace_of(t.node, sources[t.file].text);
            if meant(arg, t.file, &here).as_ref() == Some(&full) {
                arg.to_owned()
            } else {
                full
            }
        };
        let needs_base = |t: &Template<'_>| derived.contains(&(t.name, arg));
        let made: Result<Vec<(usize, String)>, String> = why.map_or_else(
            || {
                members
                    .iter()
                    .map(|t| (*t, named[t.name].clone()))
                    .chain(
                        members
                            .iter()
                            .filter(|t| needs_base(t))
                            .map(|t| (*t, format!("{}Base_{arg}", t.name))),
                    )
                    .map(|(t, name)| {
                        let source = sources[t.file].text;
                        if let Some(why) = unfit(t.node, source) {
                            return Err(why.to_owned());
                        }
                        let class = written(
                            source,
                            t,
                            (arg, &qualified(t)),
                            &name,
                            &named,
                            &overridden,
                            &interfaces,
                        )
                        .map_err(str::to_owned)?;
                        Ok((
                            t.file,
                            match block_namespace(t.node, source) {
                                Some(space) => format!("namespace {space}\n{{\n{class}\n}}\n"),
                                None => format!("{class}\n"),
                            },
                        ))
                    })
                    .collect()
            },
            Err,
        );
        match made {
            Ok(classes) => {
                for (file, class) in classes {
                    let out = added.entry(file).or_default();
                    out.push('\n');
                    out.push_str(&class);
                }
                for t in members.iter().filter(|t| needs_base(t)) {
                    table.bases.push((
                        t.name.to_owned(),
                        arg.to_owned(),
                        format!("{}Base_{arg}", t.name),
                    ));
                }
                for t in members {
                    table
                        .made
                        .push((t.name.to_owned(), arg.to_owned(), named[t.name].clone()));
                }
            }
            Err(why) => {
                for t in members {
                    table.refused.push((
                        t.name.to_owned(),
                        arg.to_owned(),
                        format!("`{}<{arg}>` is not converted: {why}", t.name),
                    ));
                }
            }
        }
    }
    for (file, more) in added {
        let source = &sources[file];
        texts.insert(source.path.to_owned(), format!("{}\n{more}", source.text));
    }
    let written: Vec<(&str, &str)> = sources.iter().map(|s| (s.path, s.text)).collect();
    table.notes = super::specifications::desugar(&written, &mut texts, &table.made);
    (table, texts)
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::*;

    fn of(text: &str) -> (Closed, BTreeMap<String, String>) {
        let file = SourceFile::new("R.cs", text);
        let project = Project {
            root: Default::default(),
            files: vec![file],
            skipped: Vec::new(),
        };
        expand(&project, &["R.cs".to_owned()])
    }

    const REPOSITORY: &str = "namespace S;
public class Item { public int Id { get; set; } }
public interface IRepository<T> where T : class { Task<List<T>> ListAsync(); }
public class Repository<T>(Ctx context) : IRepository<T> where T : class
{
    public virtual Task<List<T>> ListAsync() => context.Set<T>().ToListAsync();
}
public class Uses(IRepository<Item> items) { }
public class Items(Ctx context) : Repository<Item>(context) { }
";

    #[test]
    fn a_class_is_made_for_each_used_type() {
        let (table, texts) = of(REPOSITORY);
        assert_eq!(table.name("IRepository<Item>"), Some("IRepository_Item"));
        assert_eq!(table.name("S.Repository< Item >"), Some("Repository_Item"));
        assert_eq!(table.name("Repository<Item>"), Some("Repository_Item"));
        assert_eq!(
            table.base("Repository<Item>(context)"),
            Some("RepositoryBase_Item")
        );
        let text = &texts["R.cs"];
        assert!(text.starts_with(REPOSITORY));
        assert!(text.contains("class Repository_Item(Ctx context) : IRepository_Item"));
        assert!(text.contains("Task<List<Item>> ListAsync() => context.Set<Item>()"));
        assert!(text.contains("class RepositoryBase_Item(Ctx context)"));
        assert!(!text.contains("RepositoryBase_Item(Ctx context) :"));
    }

    #[test]
    fn what_would_change_meaning_is_refused_with_its_reason() {
        for (from, to, why) in [
            (
                "{\n    public virtual",
                "{\n    static int seen;\n    public virtual",
                "static state",
            ),
            (
                "{\n    public virtual",
                "{\n    string N() => nameof(T);\n    public virtual",
                "name of `T`",
            ),
            ("class Item {", "record Item {", "not a plain class"),
            (
                "public int Id { get; set; }",
                "public new int Id { get; set; }",
                "means something else",
            ),
        ] {
            let (table, texts) = of(&REPOSITORY.replace(from, to));
            assert!(texts.is_empty(), "{why}");
            let said = table.why_not("Repository<Item>").unwrap_or_default();
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    fn solution(files: &[(&str, &str)]) -> (Closed, BTreeMap<String, String>) {
        let project = Project {
            root: Default::default(),
            files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
            skipped: Vec::new(),
        };
        let here: Vec<String> = files.iter().map(|(p, _)| (*p).to_owned()).collect();
        expand(&project, &here)
    }

    /// Row 3039: two types of one name, told apart as the compiler does.
    #[test]
    fn two_types_of_one_name_are_told_apart() {
        let core = "namespace Core; public class Item { public int Id { get; set; } }";
        let other = "namespace Other; public class Item { public static int Seen; }";
        let repository = REPOSITORY.replace("namespace S;", "namespace S;\n");
        let repository =
            repository.replace("public class Item { public int Id { get; set; } }\n", "");
        let uses = "namespace S;\npublic class Uses(IRepository<Item> items) { }\n";
        let repository = repository.replace("public class Uses(IRepository<Item> items) { }\n", "");
        let repository = repository.replace(
            "public class Items(Ctx context) : Repository<Item>(context) { }\n",
            "",
        );
        let core_csproj = ("Core/Core.csproj", "<Project />");
        let app = |extra: &str| {
            format!(
                "<Project><ItemGroup><ProjectReference Include=\"..\\Core\\Core.csproj\" />{extra}</ItemGroup></Project>"
            )
        };
        let made = |using: &str, references: &str, global: &str| {
            let uses = format!("{using}{uses}");
            let app = app(references);
            let (table, texts) = solution(&[
                core_csproj,
                ("Other/Other.csproj", "<Project />"),
                ("App/App.csproj", &app),
                ("Core/Item.cs", core),
                ("Other/Item.cs", other),
                ("App/R.cs", &repository),
                ("App/Uses.cs", &uses),
                ("App/Globals.cs", global),
            ]);
            let text = texts.get("App/R.cs").cloned().unwrap_or_default();
            (table.why_not("Repository<Item>").map(str::to_owned), text)
        };
        let core_set = "context.Set<Core.Item>()";
        // Another project, not referenced: its `using` names nothing.
        let (why, text) = made("using Core;\nusing Other;\n", "", "");
        assert!(why.is_none() && text.contains(core_set), "{why:?} {text}");
        let reference = "<ProjectReference Include=\"..\\Other\\Other.csproj\" />";
        let (why, text) = made("using Item = Core.Item;\nusing Other;\n", reference, "");
        assert!(why.is_none() && text.contains(core_set), "{why:?} {text}");
        // The template's file sees the global one too, so the short name does.
        let (why, text) = made("", reference, "global using Core;\n");
        let short = "context.Set<Item>()";
        assert!(why.is_none() && text.contains(short), "{why:?} {text}");
        let (why, text) = made("using Core;\nusing Other;\n", reference, "");
        assert!(why.unwrap_or_default().contains("two types are named"));
        assert!(text.is_empty(), "{text}");
    }

    #[test]
    fn a_type_that_cannot_be_proven_makes_nothing() {
        let text = REPOSITORY.replace("<Item>", "<Elsewhere>");
        assert_eq!(of(&text).0, Closed::default());
    }
}
