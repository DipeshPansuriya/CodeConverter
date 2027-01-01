//! A service that reads through the request's own context after the save (row
//! 2920): `ProfileReader.ReadProfile` of RealWorld. The class is read whole from
//! the syntax tree, and only these are taken: reads without tracking; reads with
//! tracking of which only a key of an included collection is asked (the tracker
//! and the database agree on those after a save); calls to what `reader_call`
//! names; `if`, `throw`, `return` and a value set on an object read without
//! tracking. It never writes. Anything else refuses the class.
//!
//! Who is given to the class, and whether all of it was converted, is checked
//! where it is called (`translate/tracker.rs`).

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::SourceFile;
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::query::Table;
use crate::csharp::syntax;

/// A class that only reads.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Reader {
    pub class: String,
    /// The context it reads.
    pub context: String,
    /// (name of what it is given, method called on it).
    pub calls: Vec<(String, String)>,
}

/// Names a project method of its own could be picked for, over the framework's.
const FRAMEWORK: &[&str] = &["Include", "AsNoTracking", "FirstOrDefaultAsync", "Any"];

#[derive(Clone, PartialEq)]
enum Local {
    /// A number or text, from a call.
    Value,
    /// An object nothing tracks.
    Free,
    /// A tracked row of this class, with these collections loaded.
    Tracked(String, BTreeSet<String>),
}

struct Read<'t, 'f> {
    text: &'t str,
    tables: &'f [Table],
    /// What the class is given: name and written type.
    given: BTreeMap<&'t str, &'t str>,
    /// The one of them that is the context.
    context: (&'t str, &'t str),
    locals: BTreeMap<&'t str, Local>,
    calls: BTreeSet<(String, String)>,
}

fn named(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

fn all(node: Node<'_>) -> Vec<Node<'_>> {
    let mut out = vec![node];
    let mut at = 0;
    while at < out.len() {
        out.extend(named(out[at]));
        at += 1;
    }
    out
}

fn said<'t>(text: &'t str, node: Node<'_>) -> &'t str {
    &text[node.byte_range()]
}

/// A capital name: a type or a member of one.
fn capital(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

impl<'t> Read<'t, '_> {
    fn field(&self, node: Node<'t>, name: &str) -> Option<Node<'t>> {
        node.child_by_field_name(name)
    }

    /// `target.name(arguments)`.
    fn call(&self, node: Node<'t>) -> Option<(Node<'t>, &'t str, Vec<Node<'t>>)> {
        (node.kind() == "invocation_expression").then_some(())?;
        let function = self.field(node, "function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let target = self.field(function, "expression")?;
        let name = self.field(function, "name")?;
        (name.kind() == "identifier").then_some(())?;
        let mut arguments = Vec::new();
        for one in named(self.field(node, "arguments")?) {
            let value = named(one);
            let [value] = value[..] else { return None };
            (one.child_count() == 1).then_some(())?;
            arguments.push(value);
        }
        Some((target, said(self.text, name), arguments))
    }

    /// `left.Name` where `left` is a plain name.
    fn member(&self, node: Node<'t>) -> Option<(&'t str, &'t str)> {
        (node.kind() == "member_access_expression").then_some(())?;
        let left = self.field(node, "expression")?;
        (left.kind() == "identifier").then_some(())?;
        Some((
            said(self.text, left),
            said(self.text, self.field(node, "name")?),
        ))
    }

    /// `x => body`.
    fn lambda(&self, node: Node<'t>) -> Option<(&'t str, Node<'t>)> {
        (node.kind() == "lambda_expression" && node.child_count() == 3).then_some(())?;
        let parameters = self.field(node, "parameters")?;
        let name = said(self.text, parameters);
        (parameters.kind() == "implicit_parameter" && !self.locals.contains_key(name))
            .then_some(())?;
        Some((name, self.field(node, "body")?))
    }

    /// A literal, a local that is a value, or a property of an untracked object.
    fn plain(&self, node: Node<'t>) -> Option<()> {
        match node.kind() {
            "string_literal" | "integer_literal" | "boolean_literal" | "null_literal" => Some(()),
            "identifier" => {
                let name = said(self.text, node);
                (self.locals.get(name) == Some(&Local::Value)).then_some(())
            }
            _ => {
                let (left, _) = self.member(node)?;
                (self.locals.get(left) == Some(&Local::Free)
                    // `HttpStatusCode.NotFound`, `Constants.NOT_FOUND`.
                    || (capital(left)
                        && !self.locals.contains_key(left)
                        && !self.given.contains_key(left)))
                .then_some(())
            }
        }
    }

    /// `p.Column == value` of the rows a query reads.
    fn filter(&self, node: Node<'t>) -> Option<()> {
        let (row, body) = self.lambda(node)?;
        (body.kind() == "binary_expression").then_some(())?;
        (said(self.text, self.field(body, "operator")?) == "==").then_some(())?;
        let (left, _) = self.member(self.field(body, "left")?)?;
        (left == row).then_some(())?;
        self.plain(self.field(body, "right")?)
    }

    fn token(&self, node: Node<'t>) -> Option<()> {
        (node.kind() == "identifier" && !self.locals.contains_key(said(self.text, node)))
            .then_some(())
    }

    /// `await context.Set[.AsNoTracking()|.Include(x => x.Many)..].FirstOrDefaultAsync(..)`.
    fn query(&self, node: Node<'t>) -> Option<Local> {
        let (mut at, name, arguments) = self.call(node)?;
        (name == "FirstOrDefaultAsync").then_some(())?;
        match arguments[..] {
            [one] => self.filter(one)?,
            [one, token] => {
                self.filter(one)?;
                self.token(token)?;
            }
            _ => return None,
        }
        let mut included = Vec::new();
        let mut untracked = false;
        while at.kind() == "invocation_expression" {
            let (target, name, arguments) = self.call(at)?;
            match (name, &arguments[..]) {
                ("AsNoTracking", []) => untracked = true,
                ("Include", [one]) => {
                    let (row, body) = self.lambda(*one)?;
                    let (left, property) = self.member(body)?;
                    (left == row).then_some(())?;
                    included.push(property);
                }
                _ => return None,
            }
            at = target;
        }
        let (holder, set) = self.member(at)?;
        (holder == self.context.0).then_some(())?;
        // The class of the set is the one a table of this context has.
        let mut of = self
            .tables
            .iter()
            .filter(|t| t.context == self.context.1 && (t.name == set || t.class == set));
        let table = of.next()?;
        of.next().is_none().then_some(())?;
        if untracked {
            return Some(Local::Free);
        }
        for property in &included {
            table
                .links
                .iter()
                .any(|l| l.many && l.property == *property)
                .then_some(())?;
        }
        Some(Local::Tracked(
            table.class.clone(),
            included.into_iter().map(str::to_owned).collect(),
        ))
    }

    /// `tracked.Many.Any(x => x.Key == value)`.
    fn any(&self, node: Node<'t>) -> Option<()> {
        let (target, name, arguments) = self.call(node)?;
        let [test] = arguments[..] else { return None };
        (name == "Any").then_some(())?;
        let (local, property) = self.member(target)?;
        let Some(Local::Tracked(class, included)) = self.locals.get(local) else {
            return None;
        };
        included.contains(property).then_some(())?;
        let link = self
            .tables
            .iter()
            .find(|t| t.context == self.context.1 && t.class == *class)?
            .links
            .iter()
            .find(|l| l.property == property)?;
        let element = self
            .tables
            .iter()
            .find(|t| t.context == self.context.1 && t.class == link.class)?;
        let (row, body) = self.lambda(test)?;
        (body.kind() == "binary_expression").then_some(())?;
        (said(self.text, self.field(body, "operator")?) == "==").then_some(())?;
        let (left, asked) = self.member(self.field(body, "left")?)?;
        (left == row).then_some(())?;
        // Only a key: the tracker may hold any other value differently.
        element
            .fields
            .iter()
            .any(|f| f.property == asked && element.key.contains(&f.column))
            .then_some(())?;
        self.plain(self.field(body, "right")?)
    }

    fn condition(&self, node: Node<'t>) -> Option<()> {
        match node.kind() {
            "is_pattern_expression" => {
                let value = self.field(node, "expression")?;
                (value.kind() == "identifier" && self.locals.contains_key(said(self.text, value)))
                    .then_some(())?;
                let pattern = said(self.text, self.field(node, "pattern")?);
                matches!(pattern, "null" | "not null").then_some(())
            }
            "binary_expression" => {
                matches!(said(self.text, self.field(node, "operator")?), "==" | "!=")
                    .then_some(())?;
                let value = self.field(node, "left")?;
                (value.kind() == "identifier"
                    && self.locals.contains_key(said(self.text, value))
                    && self.field(node, "right")?.kind() == "null_literal")
                    .then_some(())
            }
            _ => self.any(node),
        }
    }

    /// `new T(..)` of values.
    fn made(&self, node: Node<'t>) -> Option<()> {
        (node.kind() == "object_creation_expression").then_some(())?;
        let parts = named(node);
        let [ty, arguments] = parts[..] else {
            return None;
        };
        (ty.kind() == "identifier" && arguments.kind() == "argument_list").then_some(())?;
        for one in named(arguments) {
            let value = named(one);
            let [value] = value[..] else { return None };
            (one.child_count() == 1).then_some(())?;
            // An untracked object may go into the answer.
            if !(value.kind() == "identifier"
                && self.locals.get(said(self.text, value)) == Some(&Local::Free))
            {
                self.plain(value)?;
            }
        }
        Some(())
    }

    /// What `var x = ..` holds.
    fn value(&mut self, node: Node<'t>) -> Option<Local> {
        if node.kind() == "await_expression" {
            return self.query(node.named_child(0)?);
        }
        // `holder.Method(local..)`.
        let (target, method, arguments) = self.call(node)?;
        (target.kind() == "identifier").then_some(())?;
        let holder = said(self.text, target);
        (self.given.contains_key(holder) && holder != self.context.0).then_some(())?;
        for one in &arguments {
            (one.kind() == "identifier"
                && matches!(
                    self.locals.get(said(self.text, *one)),
                    Some(Local::Free | Local::Value)
                ))
            .then_some(())?;
        }
        self.calls.insert((holder.to_owned(), method.to_owned()));
        // What it gives: an object made for this call, or a value.
        Some(if arguments.is_empty() {
            Local::Value
        } else {
            Local::Free
        })
    }

    fn statement(&mut self, node: Node<'t>) -> Option<()> {
        match node.kind() {
            "comment" => Some(()),
            "block" => named(node).into_iter().try_for_each(|s| self.statement(s)),
            "local_declaration_statement" => {
                let parts = named(node);
                let [declaration] = parts[..] else {
                    return None;
                };
                (declaration.kind() == "variable_declaration"
                    && self.field(declaration, "type")?.kind() == "implicit_type")
                    .then_some(())?;
                let declared = named(declaration);
                let [_, one] = declared[..] else { return None };
                let name = self.field(one, "name")?;
                let value = named(one).into_iter().find(|n| n.id() != name.id())?;
                let held = self.value(value)?;
                let name = said(self.text, name);
                (!self.given.contains_key(name)).then_some(())?;
                self.locals.insert(name, held).is_none().then_some(())
            }
            "if_statement" => {
                self.condition(self.field(node, "condition")?)?;
                self.statement(self.field(node, "consequence")?)?;
                match self.field(node, "alternative") {
                    Some(other) => self.statement(other),
                    None => Some(()),
                }
            }
            "throw_statement" => self.made(node.named_child(0)?),
            "expression_statement" => {
                let set = node.named_child(0)?;
                (set.kind() == "assignment_expression"
                    && said(self.text, self.field(set, "operator")?) == "=")
                    .then_some(())?;
                let (left, _) = self.member(self.field(set, "left")?)?;
                (self.locals.get(left) == Some(&Local::Free)).then_some(())?;
                self.plain(self.field(set, "right")?)
            }
            "return_statement" => {
                let value = node.named_child(0)?;
                if value.kind() == "identifier" {
                    (self.locals.get(said(self.text, value)) == Some(&Local::Free)).then_some(())
                } else {
                    self.made(value)
                }
            }
            _ => None,
        }
    }
}

/// A `[Mapper]` class that holds nothing and writes no method of its own.
fn empty_mapper(text: &str, class: Node<'_>) -> bool {
    let mut marked = false;
    let mut partial = false;
    for part in named(class) {
        match part.kind() {
            "attribute_list" => {
                marked = said(text, part) == "[Mapper]";
                if !marked {
                    return false;
                }
            }
            "modifier" => partial |= said(text, part) == "partial",
            "identifier" => {}
            "declaration_list" => {
                return marked
                    && partial
                    && named(part).into_iter().all(|m| {
                        m.kind() == "method_declaration" && m.child_by_field_name("body").is_none()
                    });
            }
            _ => return false,
        }
    }
    false
}

fn reader(text: &str, class: Node<'_>, tables: &[Table]) -> Option<Reader> {
    let name = said(text, class.child_by_field_name("name")?);
    let mut given = BTreeMap::new();
    let mut methods = Vec::new();
    for part in named(class) {
        match part.kind() {
            "modifier" => {
                matches!(said(text, part), "public" | "internal" | "sealed").then_some(())?
            }
            "identifier" | "base_list" => {}
            "parameter_list" => {
                for one in named(part) {
                    let ty = said(text, one.child_by_field_name("type")?);
                    given.insert(said(text, one.child_by_field_name("name")?), ty);
                }
            }
            "declaration_list" => methods = named(part),
            _ => return None,
        }
    }
    let mut contexts = given
        .iter()
        .filter(|(_, ty)| tables.iter().any(|t| t.context == **ty));
    let context = contexts.next().map(|(n, t)| (*n, *t))?;
    contexts.next().is_none().then_some(())?;
    let mut calls = BTreeSet::new();
    for method in methods {
        (method.kind() == "method_declaration").then_some(())?;
        let mut read = Read {
            text,
            tables,
            given: given.clone(),
            context,
            locals: BTreeMap::new(),
            calls: BTreeSet::new(),
        };
        for part in named(method) {
            match part.kind() {
                "modifier" => {
                    matches!(said(text, part), "public" | "private" | "async").then_some(())?
                }
                "attribute_list" | "explicit_interface_specifier" | "type_parameter_list" => {
                    return None;
                }
                _ => {}
            }
        }
        for one in named(method.child_by_field_name("parameters")?) {
            let ty = said(text, one.child_by_field_name("type")?);
            let parameter = said(text, one.child_by_field_name("name")?);
            (!given.contains_key(parameter)).then_some(())?;
            match ty.trim_end_matches('?') {
                "int" | "long" | "string" => {
                    read.locals.insert(parameter, Local::Value);
                }
                "CancellationToken" => {}
                _ => return None,
            }
        }
        let body = method.child_by_field_name("body")?;
        (body.kind() == "block").then_some(())?;
        read.statement(body)?;
        calls.extend(read.calls);
    }
    Some(Reader {
        class: name.to_owned(),
        context: context.1.to_owned(),
        calls: calls.into_iter().collect(),
    })
}

/// The classes that only read, and the mappers that hold nothing. Each is
/// declared once.
pub(super) fn readers(sources: &[&SourceFile], tables: &[Table]) -> (Vec<Reader>, Vec<String>) {
    let trees: Vec<_> = sources
        .iter()
        .filter_map(|f| Some((f.text.as_str(), syntax::parse(&f.text)?)))
        .collect();
    let nothing = (Vec::new(), Vec::new());
    if trees.len() != sources.len() {
        return nothing;
    }
    let mut classes: BTreeMap<&str, Vec<(&str, Node<'_>)>> = BTreeMap::new();
    for (text, tree) in &trees {
        let text = *text;
        // A C# 14 block can add a member anywhere.
        let block = text.match_indices("extension").any(|(at, word)| {
            text[at + word.len()..]
                .trim_start()
                .starts_with(['(', '<', '/'])
        });
        if block {
            return nothing;
        }
        for node in all(tree.root_node()) {
            let Some(name) = node.child_by_field_name("name").map(|n| said(text, n)) else {
                continue;
            };
            if node.kind() == "method_declaration"
                && (FRAMEWORK.contains(&name) || name.contains('\\'))
            {
                return nothing;
            }
            if node.kind() == "class_declaration" {
                classes.entry(name).or_default().push((text, node));
            }
        }
    }
    let mut readers = Vec::new();
    let mut mappers = Vec::new();
    for (name, declared) in &classes {
        let [(text, class)] = declared[..] else {
            continue;
        };
        if class.has_error() {
            continue;
        }
        if empty_mapper(text, class) {
            mappers.push((*name).to_owned());
        } else {
            readers.extend(reader(text, class, tables));
        }
    }
    (readers, mappers)
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::super::query::{Field, Link, Table};
    use super::{Reader, readers};

    fn tables() -> Vec<Table> {
        let field = |name: &str| Field {
            property: name.to_owned(),
            column: name.to_owned(),
            ..Field::default()
        };
        let link = |name: &str| Link {
            property: name.to_owned(),
            class: "Follow".to_owned(),
            many: true,
            ..Link::default()
        };
        vec![
            Table {
                context: "Db".to_owned(),
                class: "Person".to_owned(),
                name: "Persons".to_owned(),
                fields: vec![field("PersonId"), field("Username")],
                key: vec!["PersonId".to_owned()],
                links: vec![link("Followers")],
                ..Table::default()
            },
            Table {
                context: "Db".to_owned(),
                class: "Follow".to_owned(),
                name: "Follows".to_owned(),
                fields: vec![field("ObserverId"), field("TargetId"), field("Since")],
                key: vec!["ObserverId".to_owned(), "TargetId".to_owned()],
                ..Table::default()
            },
        ]
    }

    const BODY: &str = r#"var id = current.Id();
        var person = await context.Persons.AsNoTracking().FirstOrDefaultAsync(x => x.Username == username, token);
        if (person is null) { throw new RestException(HttpStatusCode.NotFound, "profile", Constants.NOT_FOUND); }
        var profile = mapper.ToProfile(person);
        if (id != null)
        {
            var me = await context.Persons.Include(x => x.Followers).FirstOrDefaultAsync(x => x.PersonId == id, token);
            if (me is null) { throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND); }
            if (me.Followers.Any(x => x.TargetId == person.PersonId)) { profile.IsFollowed = true; }
        }
        return new Envelope(profile);"#;

    fn read(body: &str) -> Vec<Reader> {
        let file = SourceFile::new(
            "A.cs",
            format!(
                "public class Profiles(Db context, ICurrent current, Mapper mapper) : IProfiles {{ public async Task<Envelope> Read(string username, CancellationToken token) {{ {body} }} }}"
            ),
        );
        readers(&[&file], &tables()).0
    }

    #[test]
    fn a_reader_of_real_world_is_taken() {
        let found = read(BODY);
        assert_eq!(found.len(), 1);
        let call = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            found[0].calls,
            [call("current", "Id"), call("mapper", "ToProfile")]
        );
    }

    #[test]
    fn a_class_that_writes_or_asks_a_tracked_value_is_not() {
        for (from, to) in [
            ("return new", "context.Persons.Remove(person); return new"),
            (
                "return new",
                "await context.SaveChangesAsync(token); return new",
            ),
            ("return new", "context.Add(person); return new"),
            // A column that is no key.
            ("x.TargetId ==", "x.Since =="),
            // A value of the tracked row.
            (
                "return new",
                "var other = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == id, token); return new Envelope(other); return new",
            ),
            (
                "if (me.Followers.Any(x => x.TargetId == person.PersonId))",
                "if (me.Username != null && me.Followers.Any(x => x.TargetId == person.PersonId))",
            ),
            ("{ profile.IsFollowed = true; }", "{ me.Username = \"x\"; }"),
            // The context handed on.
            ("mapper.ToProfile(person)", "mapper.ToProfile(context)"),
            ("current.Id()", "context.Id()"),
        ] {
            let body = BODY.replacen(from, to, 1);
            assert!(body != BODY && read(&body).is_empty(), "{to}");
        }
    }
}
