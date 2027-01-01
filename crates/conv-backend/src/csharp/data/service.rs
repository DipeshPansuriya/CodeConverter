//! Which classes a saving body may call (rows 2920, 2934). The class is read
//! whole from the syntax tree and everything in it is on a short list: claims
//! of `HttpContext.User`, string and number work, and its own methods, read the
//! same way. Anything else refuses the class.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::SourceFile;
use tree_sitter::Node;

use crate::csharp::syntax;

/// What a value of an accepted body is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Accessor,
    Context,
    Principal,
    Claim,
    Identity,
    Str,
    Num,
    Bool,
    Null,
}

enum Seg<'t> {
    Name(&'t str),
    Call(Vec<Node<'t>>),
    Index(Node<'t>),
}

/// Framework names a body may say. A project declaration of one refuses all.
const ROOTS: &[&str] = &[
    "IHttpContextAccessor",
    "StringComparison",
    "NumberStyles",
    "CultureInfo",
    "ClaimTypes",
    "System",
];

struct Method<'t> {
    text: &'t str,
    /// Names held of the `IHttpContextAccessor`.
    holders: BTreeSet<&'t str>,
    /// The other methods of the class: name and number of parameters.
    own: BTreeSet<(&'t str, usize)>,
    locals: BTreeMap<&'t str, Kind>,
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

impl<'t> Method<'t> {
    fn chain(&self, node: Node<'t>, out: &mut Vec<Seg<'t>>) -> Option<()> {
        match node.kind() {
            "identifier" | "predefined_type" => out.push(Seg::Name(said(self.text, node))),
            "member_access_expression" => {
                self.chain(node.child_by_field_name("expression")?, out)?;
                self.chain(node.child_by_field_name("name")?, out)?;
            }
            "conditional_access_expression" => {
                for part in named(node) {
                    self.chain(part, out)?;
                }
            }
            "member_binding_expression" => {
                self.chain(node.child_by_field_name("name")?, out)?;
            }
            "invocation_expression" => {
                self.chain(node.child_by_field_name("function")?, out)?;
                out.push(Seg::Call(named(node.child_by_field_name("arguments")?)));
            }
            "element_access_expression" => {
                self.chain(node.child_by_field_name("expression")?, out)?;
                let index = named(node.child_by_field_name("subscript")?);
                let [one] = index[..] else { return None };
                out.push(Seg::Index(one.named_child(0)?));
            }
            _ => return None,
        }
        Some(())
    }

    /// An argument with no name and no `ref`; `out` only for a new local.
    fn argument(&mut self, node: Node<'t>) -> Option<Kind> {
        let parts = named(node);
        let [value] = parts[..] else { return None };
        (node.child_count() == 1).then_some(())?;
        self.value(value)
    }

    fn declared_out(&mut self, node: Node<'t>) -> Option<()> {
        let parts = named(node);
        let [value] = parts[..] else { return None };
        (value.kind() == "declaration_expression").then_some(())?;
        (node.child(0)?.kind() == "out").then_some(())?;
        let name = said(self.text, value.child_by_field_name("name")?);
        (!self.holders.contains(name)).then_some(())?;
        self.locals.insert(name, Kind::Num);
        Some(())
    }

    /// `StringComparison.X`, `NumberStyles.X`, `CultureInfo.InvariantCulture`,
    /// with `System..` before it or not.
    fn constant(&self, node: Node<'t>, class: &str) -> Option<()> {
        let parts = named(node);
        let [value] = parts[..] else { return None };
        let mut chain = Vec::new();
        self.chain(value, &mut chain)?;
        let names: Option<Vec<&str>> = chain
            .iter()
            .map(|s| match s {
                Seg::Name(n) => Some(*n),
                _ => None,
            })
            .collect();
        let names = names?;
        let at = names.iter().position(|n| *n == class)?;
        let before: &[&str] = match class {
            "StringComparison" => &["System"],
            _ => &["System", "Globalization"],
        };
        (at == 0 || names[..at] == *before).then_some(())?;
        (names.len() == at + 2 && (class != "CultureInfo" || names[at + 1] == "InvariantCulture"))
            .then_some(())
    }

    fn text_argument(&mut self, node: Node<'t>) -> Option<()> {
        (self.argument(node)? == Kind::Str).then_some(())
    }

    /// The kind of a chain: each step is one the list names.
    fn follow(&mut self, chain: &[Seg<'t>]) -> Option<Kind> {
        let (first, mut rest) = chain.split_first()?;
        let Seg::Name(first) = first else { return None };
        let mut kind = if self.holders.contains(first) {
            Kind::Accessor
        } else if let Some(kind) = self.locals.get(first) {
            *kind
        } else if let [
            Seg::Name("NameIdentifier" | "Name" | "Email" | "Role"),
            after @ ..,
        ] = rest
            && *first == "ClaimTypes"
        {
            rest = after;
            Kind::Str
        } else if let [Seg::Name(method), Seg::Call(arguments), after @ ..] = rest
            && matches!(*first, "int" | "string" | "long")
        {
            rest = after;
            match (*first, *method, arguments.as_slice()) {
                ("string", "IsNullOrEmpty" | "IsNullOrWhiteSpace", [one]) => {
                    self.text_argument(*one)?;
                    Kind::Bool
                }
                ("int" | "long", "TryParse", [value, out]) => {
                    self.text_argument(*value)?;
                    self.declared_out(*out)?;
                    Kind::Bool
                }
                ("int" | "long", "TryParse", [value, style, culture, out]) => {
                    self.text_argument(*value)?;
                    self.constant(*style, "NumberStyles")?;
                    self.constant(*culture, "CultureInfo")?;
                    self.declared_out(*out)?;
                    Kind::Bool
                }
                ("int" | "long", "Parse", [value]) => {
                    self.text_argument(*value)?;
                    Kind::Num
                }
                _ => return None,
            }
        } else if let [Seg::Call(arguments), after @ ..] = rest
            && self.own.contains(&(*first, arguments.len()))
        {
            rest = after;
            for one in arguments {
                self.argument(*one)?;
            }
            // Read as its own method; its value is one of these.
            Kind::Num
        } else {
            return None;
        };
        while let Some((step, after)) = rest.split_first() {
            rest = after;
            kind = match (kind, step) {
                (Kind::Accessor, Seg::Name("HttpContext")) => Kind::Context,
                (Kind::Context, Seg::Name("User")) => Kind::Principal,
                (Kind::Principal, Seg::Name("Identity")) => Kind::Identity,
                (Kind::Identity, Seg::Name("Name")) | (Kind::Claim, Seg::Name("Value")) => {
                    Kind::Str
                }
                (Kind::Str, Seg::Name("Length")) => Kind::Num,
                (Kind::Str, Seg::Index(at)) => {
                    let parts = if at.kind() == "range_expression" {
                        named(*at)
                    } else {
                        vec![*at]
                    };
                    for part in parts {
                        (self.value(part)? == Kind::Num).then_some(())?;
                    }
                    Kind::Str
                }
                // Instance methods of the framework with these arguments: no
                // extension method can be chosen over them.
                (Kind::Principal, Seg::Name(name @ ("FindFirst" | "StartsWith")))
                | (Kind::Str, Seg::Name(name @ ("FindFirst" | "StartsWith"))) => {
                    let Some((Seg::Call(arguments), after)) = rest.split_first() else {
                        return None;
                    };
                    rest = after;
                    match (kind, *name, arguments.as_slice()) {
                        (Kind::Principal, "FindFirst", [one]) => {
                            self.text_argument(*one)?;
                            Kind::Claim
                        }
                        (Kind::Str, "StartsWith", [one]) => {
                            self.text_argument(*one)?;
                            Kind::Bool
                        }
                        (Kind::Str, "StartsWith", [one, how]) => {
                            self.text_argument(*one)?;
                            self.constant(*how, "StringComparison")?;
                            Kind::Bool
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            };
        }
        Some(kind)
    }

    fn value(&mut self, node: Node<'t>) -> Option<Kind> {
        match node.kind() {
            "string_literal" | "verbatim_string_literal" | "raw_string_literal" => Some(Kind::Str),
            "integer_literal" => Some(Kind::Num),
            "boolean_literal" => Some(Kind::Bool),
            "null_literal" => Some(Kind::Null),
            "parenthesized_expression" => self.value(node.named_child(0)?),
            "binary_expression" => {
                let left = self.value(node.child_by_field_name("left")?)?;
                let right = self.value(node.child_by_field_name("right")?)?;
                Some(
                    match said(self.text, node.child_by_field_name("operator")?) {
                        "??" => {
                            if left == Kind::Null {
                                right
                            } else {
                                left
                            }
                        }
                        "+" | "-" | "*" | "/" | "%" => left,
                        _ => Kind::Bool,
                    },
                )
            }
            "prefix_unary_expression" => {
                matches!(node.child(0)?.kind(), "!" | "-").then_some(())?;
                self.value(node.named_child(0)?)
            }
            "conditional_expression" => {
                self.value(node.child_by_field_name("condition")?)?;
                let first = self.value(node.child_by_field_name("consequence")?)?;
                let second = self.value(node.child_by_field_name("alternative")?)?;
                Some(if first == Kind::Null { second } else { first })
            }
            "is_pattern_expression" => {
                self.value(node.child_by_field_name("expression")?)?;
                // `null` and `not null`, no other pattern.
                all(node.child_by_field_name("pattern")?)
                    .iter()
                    .all(|p| {
                        matches!(
                            p.kind(),
                            "constant_pattern" | "negated_pattern" | "null_literal"
                        )
                    })
                    .then_some(Kind::Bool)
            }
            _ => {
                let mut chain = Vec::new();
                self.chain(node, &mut chain)?;
                self.follow(&chain)
            }
        }
    }

    fn statement(&mut self, node: Node<'t>) -> Option<()> {
        match node.kind() {
            "comment" => Some(()),
            "block" => named(node).into_iter().try_for_each(|s| self.statement(s)),
            "return_statement" => match node.named_child(0) {
                Some(value) => self.value(value).map(|_| ()),
                None => Some(()),
            },
            "if_statement" => {
                self.value(node.child_by_field_name("condition")?)?;
                self.statement(node.child_by_field_name("consequence")?)?;
                match node.child_by_field_name("alternative") {
                    Some(other) => self.statement(other),
                    None => Some(()),
                }
            }
            "local_declaration_statement" => {
                let parts = named(node);
                let [declaration] = parts[..] else {
                    return None;
                };
                (declaration.kind() == "variable_declaration").then_some(())?;
                // A written type could convert the value by a project's operator.
                let ty = declaration.child_by_field_name("type")?;
                matches!(ty.kind(), "implicit_type" | "predefined_type").then_some(())?;
                for one in named(declaration).into_iter().skip(1) {
                    let name = one.child_by_field_name("name")?;
                    let value = named(one).into_iter().find(|n| n.id() != name.id())?;
                    let kind = self.value(value)?;
                    let name = said(self.text, name);
                    (!self.holders.contains(name)).then_some(())?;
                    self.locals.insert(name, kind);
                }
                Some(())
            }
            _ => None,
        }
    }
}

/// The type written for a parameter or a field is the accessor.
fn is_accessor(text: &str, ty: Node<'_>) -> bool {
    matches!(
        said(text, ty).trim_end_matches('?'),
        "IHttpContextAccessor" | "Microsoft.AspNetCore.Http.IHttpContextAccessor"
    )
}

/// Whether the interface declares methods and nothing that runs.
fn bare_interface(node: Node<'_>) -> bool {
    node.child_by_field_name("body").is_none_or(|body| {
        named(body)
            .into_iter()
            .all(|m| m.kind() == "method_declaration" && m.child_by_field_name("body").is_none())
    })
}

fn readable<'t>(text: &'t str, class: Node<'t>, interfaces: &BTreeMap<String, bool>) -> Option<()> {
    let name = class.child_by_field_name("name")?;
    let mut holders = BTreeSet::new();
    let mut methods = Vec::new();
    let mut members = Vec::new();
    for part in named(class) {
        match part.kind() {
            "modifier" => {
                matches!(said(text, part), "public" | "internal" | "sealed").then_some(())?
            }
            "identifier" => (part.id() == name.id()).then_some(())?,
            "parameter_list" => {
                for one in named(part) {
                    is_accessor(text, one.child_by_field_name("type")?).then_some(())?;
                    holders.insert(said(text, one.child_by_field_name("name")?));
                }
            }
            // Only interfaces that run nothing: no base class.
            "base_list" => {
                for base in named(part) {
                    (interfaces.get(&syntax::bare(said(text, base))) == Some(&true))
                        .then_some(())?;
                }
            }
            "declaration_list" => members = named(part),
            _ => return None,
        }
    }
    for member in &members {
        match member.kind() {
            "method_declaration" => methods.push(*member),
            "field_declaration" => {
                let declaration = named(*member)
                    .into_iter()
                    .find(|n| n.kind() == "variable_declaration")?;
                is_accessor(text, declaration.child_by_field_name("type")?).then_some(())?;
                for one in named(declaration).into_iter().skip(1) {
                    // No value of its own.
                    (named(one).len() == 1).then_some(())?;
                    holders.insert(said(text, one.child_by_field_name("name")?));
                }
            }
            "constructor_declaration" => {}
            _ => return None,
        }
    }
    // A constructor only keeps the accessor it was given.
    for member in members
        .iter()
        .filter(|m| m.kind() == "constructor_declaration")
    {
        let mut given = BTreeSet::new();
        for one in named(member.child_by_field_name("parameters")?) {
            is_accessor(text, one.child_by_field_name("type")?).then_some(())?;
            given.insert(said(text, one.child_by_field_name("name")?));
        }
        let body = member.child_by_field_name("body")?;
        for part in named(*member) {
            matches!(part.kind(), "modifier" | "identifier" | "parameter_list")
                .then_some(())
                .or_else(|| (part.id() == body.id()).then_some(()))?;
        }
        for statement in named(body) {
            let assigned = statement
                .named_child(0)
                .filter(|n| n.kind() == "assignment_expression")?;
            let left = said(text, assigned.child_by_field_name("left")?);
            let left = left.strip_prefix("this.").unwrap_or(left);
            let right = said(text, assigned.child_by_field_name("right")?);
            (holders.contains(left) && given.contains(right)).then_some(())?;
        }
    }
    let own: Option<BTreeSet<(&str, usize)>> = methods
        .iter()
        .map(|m| {
            Some((
                said(text, m.child_by_field_name("name")?),
                named(m.child_by_field_name("parameters")?).len(),
            ))
        })
        .collect();
    let own = own?;
    for method in methods {
        let mut read = Method {
            text,
            holders: holders.clone(),
            own: own.clone(),
            locals: BTreeMap::new(),
        };
        for part in named(method) {
            match part.kind() {
                "modifier" => {
                    matches!(said(text, part), "public" | "internal" | "private").then_some(())?
                }
                "attribute_list" | "explicit_interface_specifier" | "type_parameter_list" => {
                    return None;
                }
                _ => {}
            }
        }
        for one in named(method.child_by_field_name("parameters")?) {
            let ty = said(text, one.child_by_field_name("type")?);
            let kind = match ty.trim_end_matches('?') {
                "int" | "long" => Kind::Num,
                "string" => Kind::Str,
                _ => return None,
            };
            read.locals
                .insert(said(text, one.child_by_field_name("name")?), kind);
        }
        let body = method.child_by_field_name("body")?;
        if body.kind() == "arrow_expression_clause" {
            read.value(body.named_child(0)?)?;
        } else {
            read.statement(body)?;
        }
    }
    Some(())
}

/// The names of the classes a saving body may call: declared once, and every
/// line of them is read. What the class is given is checked where it is called
/// (`translate/tracker.rs`).
pub(super) fn apart(sources: &[&SourceFile]) -> Vec<String> {
    let trees: Vec<_> = sources
        .iter()
        .filter_map(|f| Some((f.text.as_str(), syntax::parse(&f.text)?)))
        .collect();
    // A name written to hide it may not even parse as one.
    if trees.len() != sources.len() || sources.iter().any(|f| syntax::disguised(&f.text)) {
        return Vec::new();
    }
    let mut classes: BTreeMap<String, Vec<(&str, Node<'_>)>> = BTreeMap::new();
    let mut interfaces: BTreeMap<String, bool> = BTreeMap::new();
    // A base written with one of these names may be a class.
    let mut not_interfaces: BTreeSet<String> = BTreeSet::new();
    for (text, tree) in &trees {
        let text = *text;
        for node in all(tree.root_node()) {
            // As C# reads it: no `@`, none of the characters it drops.
            let Some(name) = node
                .child_by_field_name("name")
                .map(|n| syntax::bare(said(text, n)))
            else {
                continue;
            };
            let declared = node.kind().ends_with("_declaration")
                && !node.kind().starts_with("namespace")
                && !node.kind().starts_with("file_scoped")
                && !matches!(
                    node.kind(),
                    "method_declaration" | "constructor_declaration" | "variable_declaration"
                );
            // A project name that would be read for a framework one.
            if (declared || node.kind() == "using_directive")
                && (ROOTS.contains(&name.as_str()) || name.contains('\\'))
            {
                return Vec::new();
            }
            match node.kind() {
                "class_declaration" => {
                    not_interfaces.insert(name.clone());
                    classes.entry(name).or_default().push((text, node));
                }
                "record_declaration" | "struct_declaration" | "using_directive" => {
                    not_interfaces.insert(name);
                }
                "interface_declaration" => {
                    let bare = bare_interface(node);
                    let one = interfaces.entry(name).or_insert(bare);
                    *one &= bare;
                }
                _ => {}
            }
        }
    }
    interfaces.retain(|name, _| !not_interfaces.contains(name));
    classes
        .iter()
        .filter(|(_, declared)| {
            let [(text, class)] = declared[..] else {
                return false;
            };
            !class.has_error() && readable(text, class, &interfaces).is_some()
        })
        .map(|(name, _)| name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::apart;

    const BODY: &str = r#"var subject = http.HttpContext?.User.FindFirst("sub")?.Value;
        return subject is not null && subject.StartsWith("user:", System.StringComparison.Ordinal)
            && int.TryParse(subject[5..], NumberStyles.None, CultureInfo.InvariantCulture, out var id) && id > 0 ? id : null;"#;

    fn accepted(source: &str) -> bool {
        let file = SourceFile::new(
            "A.cs",
            format!("public interface ICurrent {{ int? Id(); }}\n{source}"),
        );
        apart(&[&file]).iter().any(|c| c == "Current")
    }

    /// Row 2969, L4: a name is what C# reads, and a base that any class has
    /// is not an interface.
    #[test]
    fn a_hidden_name_or_base_class_is_refused() {
        let service = class(HEAD, "", BODY);
        assert!(accepted(&service));
        for extra in [
            "public class @CultureInfo { }",
            "public class Culture\u{200b}Info { }",
            "using @CultureInfo = App.Other;",
            "namespace Far { public class ICurrent { } }",
            "namespace Far { public class @ICurrent { } }",
            "namespace Far { public record ICurrent; }",
            "using ICurrent = App.Base;",
        ] {
            let source = match extra.starts_with("using") {
                true => format!("{extra}\n{service}"),
                false => format!("{service}\n{extra}"),
            };
            let file = SourceFile::new("A.cs", source);
            let interface = SourceFile::new("I.cs", "public interface ICurrent { int? Id(); }");
            let found = apart(&[&file, &interface]);
            assert!(!found.iter().any(|c| c == "Current"), "{extra}");
        }
    }

    fn class(head: &str, members: &str, body: &str) -> String {
        format!("public class Current{head} {{ {members} public int? Id() {{ {body} }} }}")
    }

    const HEAD: &str = "(IHttpContextAccessor http) : ICurrent";

    #[test]
    fn the_accessor_of_real_world_is_read() {
        assert!(accepted(&class(HEAD, "", BODY)));
        let field = "private readonly IHttpContextAccessor http; public Current(IHttpContextAccessor a) { http = a; }";
        assert!(accepted(&class(" : ICurrent", field, BODY)));
        let own = "private int? Read() { return int.Parse(http.HttpContext.User.Identity.Name); }";
        assert!(accepted(&class(HEAD, own, "return Read();")));
    }

    /// The cases of the security review (M2).
    #[test]
    fn anything_not_on_the_list_refuses_the_class() {
        for body in [
            r#"System.IO.File.AppendAllText("x", "y"); return 1;"#,
            r#"var c = new Microsoft.Data.Sqlite.SqliteConnection("x"); c.Open(); return 1;"#,
            r#"var c = new System.Net.Http.HttpClient(); return 1;"#,
            r#"http.HttpContext.Items["x"] = 1; return 1;"#,
            r#"var s = http.HttpContext.Request\u0053ervices; return 1;"#,
            "Func <int> f = () => 1; return f();",
            "http.HttpContext.Response.Headers.Append(\"a\", \"b\"); return 1;",
            "var x = http.HttpContext?.User.Claims.Count(); return 1;",
        ] {
            assert!(!accepted(&class(HEAD, "", body)), "{body}");
        }
        for members in [
            "static\n int count;",
            "private int count;",
            "public int Size => Grow();",
        ] {
            assert!(!accepted(&class(HEAD, members, BODY)), "{members}");
        }
        // A base class that may hold the context, and code in an interface.
        let base = class("(IHttpContextAccessor http) : Holder, ICurrent", "", BODY);
        assert!(!accepted(&format!("public class Holder {{ }}\n{base}")));
        let default = class("(IHttpContextAccessor http) : IRuns", "", BODY);
        assert!(!accepted(&format!(
            "public interface IRuns {{ void Run() {{ }} }}\n{default}"
        )));
        // An extension method, however it is written, is not on the list.
        for extension in [
            "public static class E { public static int Go(this\n string s) => 1; }",
            "public static class E { public static int Go(/**/this string s) => 1; }",
            "public static class E { public static int Go([NotNull] this string s) => 1; }",
            "public static class E { extension/**/(string s) { public int Go() => 1; } }",
        ] {
            let called = class(
                HEAD,
                "",
                "var s = http.HttpContext.User.Identity.Name; return s.Go();",
            );
            assert!(!accepted(&format!("{extension}\n{called}")), "{extension}");
        }
    }

    #[test]
    fn a_project_name_read_for_a_framework_one_refuses_all() {
        let said = class(HEAD, "", BODY);
        assert!(!accepted(&format!(
            "public class CultureInfo {{ }}\n{said}"
        )));
    }
}
