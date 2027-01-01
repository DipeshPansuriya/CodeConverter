//! The route mappings of minimal APIs (rule book 2.13), read by following the
//! route builder from the start-up code through the project's own helpers,
//! groups and endpoint classes. `analyze` and the converter both read this.
//!
//! Nothing is run. A path is given only where the source says all of it; the
//! rest is listed with the part that is not known. A check belongs to the group
//! or chain it is written on, and to nothing else.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::endpoints_fast::{self, Declared};
use conv_core::graph::Guard;
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser, Tree};

use conv_core::model::Project;

use super::detect;
use super::syntax::string_value;

/// Helpers followed one inside the other, and nodes read in all.
const DEPTH: usize = 24;
const STEPS: usize = 2_000_000;
/// Nodes inside one another that are followed, so that the stack holds.
const NESTING: usize = 150;

/// Types whose values routes are mapped on.
const BUILDERS: &[&str] = &[
    "WebApplication",
    "IEndpointRouteBuilder",
    "RouteGroupBuilder",
    "IApplicationBuilder",
];
const VERBS: &[(&str, &str)] = &[
    ("MapGet", "GET"),
    ("MapPost", "POST"),
    ("MapPut", "PUT"),
    ("MapDelete", "DELETE"),
    ("MapPatch", "PATCH"),
    ("Map", "ANY"),
    ("MapMethods", "ANY"),
];
const CONTROLLERS: &[&str] = &[
    "MapControllers",
    "MapControllerRoute",
    "MapDefaultControllerRoute",
    "MapAreaControllerRoute",
];
/// Middleware that answers URLs of its own.
const SERVING: &[&str] = &[
    "UseHealthChecks",
    "UseSwagger",
    "UseSwaggerUI",
    "UseFileServer",
    "UseStaticFiles",
];
/// Calls on a group or a mapping that cannot restrict who may call.
const HARMLESS: &[&str] = &[
    "WithName",
    "WithTags",
    "WithSummary",
    "WithDescription",
    "WithDisplayName",
    "WithGroupName",
    "WithOrder",
    "WithOpenApi",
    "Produces",
    "ProducesProblem",
    "ProducesValidationProblem",
    "Accepts",
    "ExcludeFromDescription",
    "DisableAntiforgery",
    "CacheOutput",
];

/// What was read.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Mapped {
    pub(super) routes: Vec<Mapping>,
    pub(super) framework: Vec<Framework>,
    /// Checks put on the controller routes where they are mapped.
    pub(super) controllers: Vec<Guard>,
    /// A `RequireAuthorization` stands where the reading did not get to.
    pub(super) unfollowed: bool,
}

/// One route of one mapping.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Mapping {
    pub(super) verb: String,
    /// What is not known of it is `{?}`.
    pub(super) path: String,
    /// Group prefixes, outermost first, then the pattern. Empty if not known.
    pub(super) templates: Vec<String>,
    /// The part of the path that is not known.
    pub(super) unknown: Option<String>,
    pub(super) handler: String,
    /// File and start byte of the handler method.
    pub(super) handler_at: Option<(String, usize)>,
    /// The handler is written in the mapping itself.
    pub(super) lambda: bool,
    pub(super) file: String,
    pub(super) line: u32,
    /// The bytes of the mapping call.
    pub(super) call: (usize, usize),
    /// Behind `#if` or `if`: it may not be there.
    pub(super) conditional: bool,
    pub(super) guards: Vec<Guard>,
    /// `AllowAnonymous` on it, its handler or a group around it.
    #[serde(default)]
    pub(super) anonymous: bool,
    /// An endpoint class of FastEndpoints of the exact shape (rule 2.15b), with
    /// the properties its request binds.
    #[serde(default)]
    pub(super) fast: Option<Vec<String>>,
}

/// Routes the framework or a library adds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Framework {
    pub(super) what: String,
    /// Where they are added: a prefix or a path.
    pub(super) path: String,
    pub(super) file: String,
    pub(super) line: u32,
    /// The prefixes of the group as route templates, where all are known.
    #[serde(default)]
    pub(super) prefix: Option<Vec<String>>,
}

/// A string as far as it is known: text, or what stands in its place.
#[derive(Clone, Debug)]
enum Piece {
    Text(String),
    Hole(String),
}

type Text = Vec<Piece>;

#[derive(Clone, Debug)]
struct Handler {
    label: String,
    at: Option<(String, usize)>,
    lambda: bool,
    guards: Vec<Guard>,
    anonymous: bool,
}

#[derive(Clone, Debug, Default)]
enum Value {
    Group(usize),
    /// The result of one or more mappings: indexes of `pending`.
    Endpoint(Vec<usize>),
    /// What `MapControllers` returns.
    Controllers,
    Str(Text),
    Handler(Handler),
    /// A class found by reflection, or an object of it.
    Class(usize),
    /// Every class below this interface or base.
    Found(String),
    /// `type.GetMethod(name)`.
    Method(usize, String),
    List(Vec<Value>),
    #[default]
    Unknown,
}

#[derive(Default)]
struct Group {
    parent: Option<usize>,
    segment: Option<Text>,
    guards: Vec<Guard>,
    anonymous: bool,
}

struct Pending {
    group: usize,
    verb: &'static str,
    pattern: Text,
    handler: Handler,
    file: usize,
    line: u32,
    call: (usize, usize),
    conditional: bool,
    guards: Vec<Guard>,
    anonymous: bool,
}

struct Source<'s> {
    path: &'s str,
    /// The text with every `#` line blanked, so that all branches are read.
    text: String,
    /// Bytes between `#if` and `#endif`.
    optional: Vec<(usize, usize)>,
}

#[derive(Clone)]
struct Param {
    name: String,
    ty: String,
    default: Option<String>,
    this: bool,
}

#[derive(Clone, Copy)]
struct Method<'t> {
    node: Node<'t>,
    file: usize,
    class: usize,
}

struct Class<'t> {
    name: String,
    bases: Vec<String>,
    abstract_: bool,
    interface: bool,
    methods: Vec<Method<'t>>,
    /// String properties: the expression that gives the value.
    properties: BTreeMap<String, Option<Node<'t>>>,
    file: usize,
}

struct Reader<'t> {
    sources: &'t [Source<'t>],
    classes: Vec<Class<'t>>,
    by_name: HashMap<String, Vec<Method<'t>>>,
    groups: Vec<Group>,
    pending: Vec<Pending>,
    framework: BTreeMap<(usize, usize, String), Framework>,
    controllers: Vec<Guard>,
    /// Groups that controllers are mapped on.
    served: Vec<usize>,
    /// Mapping and authorisation calls that were read.
    visited: BTreeSet<(usize, usize)>,
    /// Methods being read, by file and start byte.
    stack: Vec<(usize, usize)>,
    steps: usize,
    nesting: usize,
    returned: Option<Value>,
}

/// Where in the code the reading is.
#[derive(Clone, Default)]
struct Frame {
    file: usize,
    class: usize,
    env: HashMap<String, Value>,
    conditional: bool,
    /// The parameters of the method being read, and where it was called.
    params: BTreeSet<String>,
    called_from: Option<Site>,
}

/// File, start and end byte, and line of a call.
type Site = (usize, usize, usize, u32);

/// Arguments of a call, with the name where one is written.
type Passed<'t> = Vec<(Option<&'t str>, Value)>;

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk()).collect()
}

fn all<'t>(root: Node<'t>) -> Vec<Node<'t>> {
    let mut found = Vec::new();
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        found.push(node);
        work.extend(children(node).into_iter().rev());
    }
    found
}

/// `#` lines as spaces, and the bytes that a build may leave out.
pub(super) fn unconditional(text: &str) -> (String, Vec<(usize, usize)>) {
    let mut out = String::with_capacity(text.len());
    let (mut open, mut optional) = (Vec::new(), Vec::new());
    for line in text.split_inclusive('\n') {
        let start = out.len();
        let trimmed = line.trim_start_matches(['\u{feff}', ' ', '\t']);
        let Some(directive) = trimmed.strip_prefix('#') else {
            out.push_str(line);
            continue;
        };
        let directive = directive.trim_start();
        if directive.starts_with("if") {
            open.push(start);
        } else if directive.starts_with("endif")
            && let Some(from) = open.pop()
        {
            optional.push((from, start + line.len()));
        }
        for c in line.chars() {
            if c == '\n' || c == '\r' {
                out.push(c);
            } else {
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
            }
        }
    }
    optional.extend(open.into_iter().map(|from| (from, out.len())));
    (out, optional)
}

fn check(name: impl Into<String>, known: bool) -> Guard {
    Guard {
        name: name.into(),
        known,
    }
}

fn last(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name).trim()
}

impl<'t> Reader<'t> {
    fn text(&self, file: usize, node: Node<'_>) -> &'t str {
        let sources: &'t [Source<'t>] = self.sources;
        sources[file].text.get(node.byte_range()).unwrap_or("")
    }

    fn text_of(&self, file: usize) -> &'t str {
        let sources: &'t [Source<'t>] = self.sources;
        &sources[file].text
    }

    fn field(&self, file: usize, node: Node<'_>, name: &str) -> &'t str {
        node.child_by_field_name(name)
            .map_or("", |n| self.text(file, n))
    }

    fn params(&self, method: Method<'t>) -> Vec<Param> {
        let list = method.node.child_by_field_name("parameters");
        list.map(children)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.kind() == "parameter")
            .map(|p| {
                let written = self.text(method.file, p);
                Param {
                    name: self.field(method.file, p, "name").to_owned(),
                    ty: self.field(method.file, p, "type").to_owned(),
                    default: written.split_once('=').map(|(_, d)| d.trim().to_owned()),
                    this: children(p)
                        .iter()
                        .any(|c| c.kind() == "modifier" && self.text(method.file, *c) == "this"),
                }
            })
            .collect()
    }

    fn label(&self, method: Method<'t>) -> String {
        let name = self.field(method.file, method.node, "name");
        match self.classes.get(method.class) {
            Some(class) if !class.name.is_empty() => format!("{}.{name}", class.name),
            _ => name.to_owned(),
        }
    }

    /// `[Authorize]` and `[AllowAnonymous]` on a method or a lambda.
    fn attributes(&self, file: usize, node: Node<'t>) -> (Vec<Guard>, bool) {
        let mut guards = Vec::new();
        let mut anonymous = false;
        for list in children(node)
            .into_iter()
            .filter(|c| c.kind() == "attribute_list")
        {
            for attribute in children(list)
                .into_iter()
                .filter(|c| c.kind() == "attribute")
            {
                let name = last(self.field(file, attribute, "name"));
                match name.strip_suffix("Attribute").unwrap_or(name) {
                    "AllowAnonymous" => anonymous = true,
                    "Authorize" => {
                        let set = self.text(file, attribute).contains('(');
                        guards.push(check("Authorize", !set));
                    }
                    _ => {}
                }
            }
        }
        (guards, anonymous)
    }

    fn method_handler(&self, method: Method<'t>) -> Value {
        let (guards, anonymous) = self.attributes(method.file, method.node);
        Value::Handler(Handler {
            label: self.label(method),
            at: Some((
                self.sources[method.file].path.to_owned(),
                method.node.start_byte(),
            )),
            lambda: false,
            guards,
            anonymous,
        })
    }

    fn named(&self, class: usize, name: &str) -> Option<Method<'t>> {
        let class = self.classes.get(class)?;
        let mut found = class
            .methods
            .iter()
            .filter(|m| self.field(m.file, m.node, "name") == name);
        let first = found.next().copied();
        first.filter(|_| found.next().is_none())
    }

    /// The classes below an interface or base class.
    fn below(&self, base: &str) -> Vec<usize> {
        let mut names = BTreeSet::from([base.to_owned()]);
        let mut found = Vec::new();
        loop {
            let before = names.len() + found.len();
            for (at, class) in self.classes.iter().enumerate() {
                if found.contains(&at) || !class.bases.iter().any(|b| names.contains(b)) {
                    continue;
                }
                names.insert(class.name.clone());
                if !class.interface && !class.abstract_ {
                    found.push(at);
                }
            }
            if names.len() + found.len() == before {
                break;
            }
        }
        found.sort_by_key(|&at| {
            (
                self.sources[self.classes[at].file].path,
                &self.classes[at].name,
            )
        });
        found
    }

    fn group(&mut self, parent: Option<usize>, segment: Option<Text>) -> usize {
        self.groups.push(Group {
            parent,
            segment,
            ..Group::default()
        });
        self.groups.len() - 1
    }

    /// A group whose prefix is not in what was read.
    fn unknown_group(&mut self, why: String) -> usize {
        self.group(None, Some(vec![Piece::Hole(why)]))
    }

    fn conditional(&self, frame: &Frame, node: Node<'_>) -> bool {
        frame.conditional
            || self.sources[frame.file]
                .optional
                .iter()
                .any(|&(from, to)| from <= node.start_byte() && node.start_byte() < to)
    }

    // ---- statements ----

    fn run(&mut self, node: Node<'t>, frame: &mut Frame) {
        self.steps += 1;
        if self.steps > STEPS || self.nesting >= NESTING {
            return;
        }
        self.nesting += 1;
        self.run_node(node, frame);
        self.nesting -= 1;
    }

    fn run_node(&mut self, node: Node<'t>, frame: &mut Frame) {
        match node.kind() {
            "variable_declaration" => {
                for declarator in children(node)
                    .into_iter()
                    .filter(|c| c.kind() == "variable_declarator")
                {
                    let name = declarator.child_by_field_name("name");
                    let value = children(declarator)
                        .into_iter()
                        .rev()
                        .find(|c| Some(*c) != name);
                    let value = value.map_or(Value::Unknown, |v| self.eval(v, frame, 0));
                    if let Some(name) = name {
                        let name = self.text(frame.file, name).to_owned();
                        frame.env.insert(name, value);
                    }
                }
            }
            "if_statement" => {
                let condition = node.child_by_field_name("condition");
                if let Some(condition) = condition {
                    self.eval(condition, frame, 0);
                }
                let before = frame.conditional;
                for child in children(node) {
                    if Some(child) != condition {
                        frame.conditional = true;
                        self.run(child, frame);
                    }
                }
                frame.conditional = before;
            }
            "foreach_statement" => {
                let over = node
                    .child_by_field_name("right")
                    .map_or(Value::Unknown, |r| self.eval(r, frame, 0));
                let name = self.field(frame.file, node, "left").to_owned();
                let Some(body) = node.child_by_field_name("body") else {
                    return;
                };
                match over {
                    Value::Found(base) => {
                        for class in self.below(&base) {
                            frame.env.insert(name.clone(), Value::Class(class));
                            self.run(body, frame);
                        }
                    }
                    Value::List(values) => {
                        for value in values {
                            frame.env.insert(name.clone(), value);
                            self.run(body, frame);
                        }
                    }
                    _ => {
                        frame.env.remove(&name);
                        self.run(body, frame);
                    }
                }
            }
            "return_statement" => {
                let value = node.named_child(0).map(|v| self.eval(v, frame, 0));
                if self.returned.is_none() {
                    self.returned = value;
                }
            }
            // Read when called.
            "local_function_statement" => {}
            "block"
            | "global_statement"
            | "expression_statement"
            | "local_declaration_statement" => {
                for child in children(node) {
                    self.run(child, frame);
                }
            }
            kind if kind.ends_with("_statement") || kind.ends_with("_clause") => {
                for child in children(node) {
                    self.run(child, frame);
                }
            }
            _ => {
                self.eval(node, frame, 0);
            }
        }
    }

    // ---- expressions ----

    fn eval(&mut self, node: Node<'t>, frame: &mut Frame, depth: usize) -> Value {
        self.steps += 1;
        if self.steps > STEPS || self.nesting >= NESTING {
            return Value::Unknown;
        }
        self.nesting += 1;
        let value = self.eval_node(node, frame, depth);
        self.nesting -= 1;
        value
    }

    fn eval_node(&mut self, node: Node<'t>, frame: &mut Frame, depth: usize) -> Value {
        let file = frame.file;
        let written = self.text(file, node);
        if let Some(text) = string_value(node, &self.sources[file].text) {
            return Value::Str(vec![Piece::Text(text)]);
        }
        match node.kind() {
            "identifier" => {
                if let Some(value) = frame.env.get(written) {
                    return value.clone();
                }
                match self.named(frame.class, written) {
                    Some(method) => self.method_handler(method),
                    None => Value::Unknown,
                }
            }
            "member_access_expression" => {
                let subject = node.child_by_field_name("expression");
                let name = self.field(file, node, "name");
                if written == "string.Empty" || written == "String.Empty" {
                    return Value::Str(vec![Piece::Text(String::new())]);
                }
                let subject_text = subject.map_or("", |s| self.text(file, s));
                match subject.map(|s| self.eval(s, frame, depth + 1)) {
                    Some(Value::Class(class)) if name == "Name" => {
                        Value::Str(vec![Piece::Text(self.classes[class].name.clone())])
                    }
                    Some(Value::Unknown) => {
                        let class = self
                            .classes
                            .iter()
                            .position(|c| c.name == last(subject_text));
                        match class.and_then(|c| self.named(c, name)) {
                            Some(method) => self.method_handler(method),
                            None => Value::Unknown,
                        }
                    }
                    _ => Value::Unknown,
                }
            }
            "interpolated_string_expression" => {
                let mut pieces = Vec::new();
                for part in children(node) {
                    match part.kind() {
                        "string_content" | "escape_sequence" => {
                            pieces.push(Piece::Text(self.text(file, part).to_owned()));
                        }
                        "interpolation" => {
                            let inner = children(part)
                                .into_iter()
                                .find(|c| !c.kind().starts_with("interpolation"));
                            let Some(inner) = inner else {
                                continue;
                            };
                            match self.eval(inner, frame, depth + 1) {
                                Value::Str(found) => pieces.extend(found),
                                _ => {
                                    let hole = self.text(file, inner).to_owned();
                                    pieces.push(Piece::Hole(hole));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Value::Str(pieces)
            }
            "binary_expression" => {
                let left = node.child_by_field_name("left");
                let right = node.child_by_field_name("right");
                let operator = self.field(file, node, "operator");
                if operator == "??" {
                    return self.coalesce(left, right, frame, depth);
                }
                let left = left.map_or(Value::Unknown, |l| self.eval(l, frame, depth + 1));
                let right = right.map_or(Value::Unknown, |r| self.eval(r, frame, depth + 1));
                match (operator, left, right) {
                    ("+", Value::Str(mut left), Value::Str(right)) => {
                        left.extend(right);
                        Value::Str(left)
                    }
                    _ => Value::Unknown,
                }
            }
            "as_expression"
            | "cast_expression"
            | "parenthesized_expression"
            | "await_expression"
            | "postfix_unary_expression"
            | "arrow_expression_clause"
            | "expression_element"
            | "collection_element" => {
                let inner = node
                    .child_by_field_name("left")
                    .or_else(|| node.child_by_field_name("value"))
                    .or_else(|| node.named_child(0));
                inner.map_or(Value::Unknown, |i| self.eval(i, frame, depth + 1))
            }
            "assignment_expression" => {
                let right = node.child_by_field_name("right");
                let value = right.map_or(Value::Unknown, |r| self.eval(r, frame, depth + 1));
                let left = node.child_by_field_name("left");
                if let Some(left) = left.filter(|l| l.kind() == "identifier") {
                    let name = self.text(file, left).to_owned();
                    frame.env.insert(name, value.clone());
                }
                value
            }
            "invocation_expression" => self.invocation(node, frame, depth),
            "conditional_access_expression" => {
                for child in children(node) {
                    self.eval(child, frame, depth + 1);
                }
                Value::Unknown
            }
            "lambda_expression" | "anonymous_method_expression" => {
                let (guards, anonymous) = self.attributes(file, node);
                Value::Handler(Handler {
                    label: "a lambda".into(),
                    at: None,
                    lambda: true,
                    guards,
                    anonymous,
                })
            }
            "collection_expression" | "initializer_expression" => {
                let values = children(node)
                    .into_iter()
                    .map(|c| self.eval(c, frame, depth + 1))
                    .collect();
                Value::List(values)
            }
            "array_creation_expression" | "implicit_array_creation_expression" => {
                let inside = children(node)
                    .into_iter()
                    .find(|c| c.kind() == "initializer_expression");
                inside.map_or(Value::Unknown, |i| self.eval(i, frame, depth + 1))
            }
            "declaration_expression" | "type_argument_list" => Value::Unknown,
            _ => {
                for child in children(node) {
                    self.eval(child, frame, depth + 1);
                }
                Value::Unknown
            }
        }
    }

    /// `a ?? b`: known for a static string property read by reflection.
    fn coalesce(
        &mut self,
        left: Option<Node<'t>>,
        right: Option<Node<'t>>,
        frame: &mut Frame,
        depth: usize,
    ) -> Value {
        let file = frame.file;
        let written = left.map_or("", |l| self.text(file, l));
        if let Some((subject, rest)) = written.split_once(".GetProperty(")
            && let Some(&Value::Class(class)) = frame.env.get(subject.trim())
        {
            let name = rest.split(')').next().unwrap_or_default();
            let name = last(name.trim_start_matches("nameof(").trim_matches('"'));
            let own = self.classes[class].properties.get(name).copied();
            return match own {
                // Not declared by the class: the interface's default is null.
                None => right.map_or(Value::Unknown, |r| self.eval(r, frame, depth + 1)),
                Some(value) => {
                    let file = self.classes[class].file;
                    let text = value.and_then(|v| string_value(v, &self.sources[file].text));
                    let null = value.is_some_and(|v| self.text(file, v) == "null");
                    match text {
                        Some(text) => Value::Str(vec![Piece::Text(text)]),
                        None if null => {
                            right.map_or(Value::Unknown, |r| self.eval(r, frame, depth + 1))
                        }
                        None => Value::Str(vec![Piece::Hole(format!(
                            "the property {}.{name}",
                            self.classes[class].name
                        ))]),
                    }
                }
            };
        }
        let left = left.map_or(Value::Unknown, |l| self.eval(l, frame, depth + 1));
        match left {
            Value::Unknown => Value::Unknown,
            known => known,
        }
    }

    fn invocation(&mut self, call: Node<'t>, frame: &mut Frame, depth: usize) -> Value {
        let file = frame.file;
        let Some(function) = call.child_by_field_name("function") else {
            return Value::Unknown;
        };
        let (receiver, name_node) = match function.kind() {
            "member_access_expression" => (
                function.child_by_field_name("expression"),
                function.child_by_field_name("name"),
            ),
            "member_binding_expression" => (None, function.child_by_field_name("name")),
            "identifier" | "generic_name" => (None, Some(function)),
            _ => (Some(function), None),
        };
        let name = name_node.map_or("", |n| last(self.text(file, n)));
        if name == "nameof" && receiver.is_none() {
            let inside = self.text(file, call);
            let inside = inside.trim_start_matches("nameof(").trim_end_matches(')');
            return Value::Str(vec![Piece::Text(last(inside).to_owned())]);
        }
        let subject = receiver.map(|r| self.eval(r, frame, depth + 1));
        let arguments: Vec<(Option<&'t str>, Node<'t>)> = call
            .child_by_field_name("arguments")
            .map(children)
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.kind() == "argument")
            .filter_map(|a| {
                let value = a.named_child(a.named_child_count().saturating_sub(1) as u32)?;
                let named = a.child_by_field_name("name").map(|n| self.text(file, n));
                Some((named, value))
            })
            .collect();
        // A lambda that takes a route builder, as `UseEndpoints` does.
        let takes_endpoints = name == "UseEndpoints";
        let values: Passed<'t> = arguments
            .iter()
            .map(|&(named, node)| (named, self.eval(node, frame, depth + 1)))
            .collect();
        let at = (file, call.start_byte());
        if name == "RequireAuthorization" {
            self.visited.insert(at);
        }

        match &subject {
            Some(Value::Group(_) | Value::Endpoint(_) | Value::Controllers) => {
                let subject = subject.clone().unwrap_or_default();
                if let Some((method, passed)) = self.helper(name, Some(&subject), &values, frame) {
                    self.visited.insert(at);
                    let site = self.site(call, frame);
                    return self.follow(method, passed, frame, Some(site));
                }
                if takes_endpoints
                    && let (Value::Group(group), Some((_, lambda))) = (&subject, arguments.first())
                {
                    self.lambda(*lambda, *group, frame);
                    return subject;
                }
                return self.builder_call(call, name, subject, &values, frame);
            }
            Some(Value::Method(class, method)) if name == "Invoke" => {
                let passed = match values.get(1) {
                    Some((_, Value::List(list))) => list.clone(),
                    _ => Vec::new(),
                };
                return match self.named(*class, method) {
                    Some(method) => {
                        let passed = passed.into_iter().map(|v| (None, v)).collect();
                        self.follow(method, passed, frame, None)
                    }
                    None => Value::Unknown,
                };
            }
            Some(Value::Class(class)) => {
                let class = *class;
                if name == "GetMethod"
                    && let Some((_, Value::Str(pieces))) = values.first()
                    && let [Piece::Text(method)] = &pieces[..]
                {
                    return Value::Method(class, method.clone());
                }
                if let Some(method) = self.named(class, name) {
                    return self.follow(method, values, frame, None);
                }
            }
            _ => {}
        }
        if name == "Build" && values.is_empty() && receiver.is_some() {
            return Value::Group(self.group(None, None));
        }
        if name == "CreateInstance"
            && let Some((_, Value::Class(class))) = values.first()
        {
            return Value::Class(*class);
        }
        // `assembly.GetExportedTypes().Where(.. typeof(IGroup) ..)`.
        if matches!(subject, Some(Value::Found(_))) {
            return subject.unwrap_or_default();
        }
        let written = self.text(file, call);
        if name == "GetServices"
            && let Some(of) = name_node
                .map(|n| self.text(file, n))
                .and_then(|n| n.split_once('<'))
        {
            return Value::Found(last(of.1.trim_end_matches('>')).to_owned());
        }
        if ["GetTypes", "GetExportedTypes", "DefinedTypes"]
            .iter()
            .any(|w| written.contains(w))
            && let Some((_, rest)) = written.split_once("typeof(")
        {
            let base = last(rest.split(')').next().unwrap_or_default());
            if self.classes.iter().any(|c| c.name == base) {
                return Value::Found(base.to_owned());
            }
        }
        // A project method that is given a builder.
        let carries = values
            .iter()
            .any(|(_, v)| matches!(v, Value::Group(_) | Value::Class(_)));
        if let Some((method, passed)) = self.helper(name, subject.as_ref(), &values, frame) {
            let qualifier = receiver.map(|r| last(self.text(file, r)));
            let own = &self.classes[method.class].name;
            let fits = receiver.is_none()
                || qualifier == Some(own.as_str())
                || matches!(subject, Some(Value::Class(_)));
            let extension = self.params(method).first().is_some_and(|p| p.this);
            if carries && (fits || extension) {
                let site = self.site(call, frame);
                return self.follow(method, passed, frame, Some(site));
            }
            return Value::Unknown;
        }
        // A library is given a group: what it adds is not known.
        for (_, value) in &values {
            if let Value::Group(group) = value
                && self.groups[*group].parent.is_some()
            {
                let guard = check(format!("`{name}` is given the group"), false);
                self.groups[*group].guards.push(guard);
            }
        }
        Value::Unknown
    }

    /// The one project method of a name that takes these arguments.
    fn helper(
        &self,
        name: &str,
        subject: Option<&Value>,
        values: &[(Option<&'t str>, Value)],
        frame: &Frame,
    ) -> Option<(Method<'t>, Passed<'t>)> {
        let mut fitting = Vec::new();
        for &method in self.by_name.get(name)? {
            // A helper that calls the framework's method of its own name.
            if self
                .stack
                .contains(&(method.file, method.node.start_byte()))
            {
                continue;
            }
            let params = self.params(method);
            let extension = params.first().is_some_and(|p| p.this);
            let mut passed = values.to_vec();
            if extension && let Some(subject) = subject {
                let class = &self.classes[method.class].name;
                let qualified = matches!(subject, Value::Unknown)
                    && self.classes.iter().any(|c| c.name == *class)
                    && values.len() == params.len();
                if !qualified {
                    passed.insert(0, (None, subject.clone()));
                }
            }
            let required = params.iter().filter(|p| p.default.is_none()).count();
            let shaped = passed.len() >= required
                && passed.len() <= params.len()
                && params.iter().zip(&passed).all(|(p, (_, v))| {
                    let ty = p.ty.trim_end_matches('?');
                    let delegate = ty == "Delegate"
                        || ty == "RequestDelegate"
                        || ty.starts_with("Func<")
                        || ty.starts_with("Action");
                    match v {
                        Value::Str(_) => !delegate && !BUILDERS.contains(&ty),
                        Value::Handler(_) => !matches!(ty, "string" | "String"),
                        Value::Group(_) => !delegate && !matches!(ty, "string" | "String"),
                        _ => true,
                    }
                });
            // A receiver that is not a builder says nothing about a builder's
            // extension.
            let wants_builder = extension
                && params
                    .first()
                    .is_some_and(|p| BUILDERS.contains(&p.ty.as_str()));
            let builder = !wants_builder
                || matches!(
                    passed.first(),
                    Some((_, Value::Group(_) | Value::Endpoint(_)))
                );
            let same_class = method.class == frame.class;
            if shaped && builder {
                fitting.push((same_class, method, passed));
            }
        }
        if fitting.len() > 1 && fitting.iter().filter(|f| f.0).count() == 1 {
            fitting.retain(|f| f.0);
        }
        (fitting.len() == 1).then(|| {
            let (_, method, passed) = fitting.remove(0);
            (method, passed)
        })
    }

    /// Reads a method with the values it is called with.
    fn follow(
        &mut self,
        method: Method<'t>,
        passed: Passed<'t>,
        caller: &Frame,
        site: Option<Site>,
    ) -> Value {
        let key = (method.file, method.node.start_byte());
        if self.stack.len() >= DEPTH || self.stack.contains(&key) {
            return Value::Unknown;
        }
        let mut frame = Frame {
            file: method.file,
            class: method.class,
            env: HashMap::new(),
            conditional: caller.conditional,
            params: BTreeSet::new(),
            called_from: site,
        };
        let params = self.params(method);
        frame.params = params.iter().map(|p| p.name.clone()).collect();
        for (at, param) in params.iter().enumerate() {
            let named = passed.iter().find(|(n, _)| *n == Some(param.name.as_str()));
            let value = named
                .or_else(|| passed.get(at).filter(|(n, _)| n.is_none()))
                .map(|(_, v)| v.clone())
                .or_else(|| {
                    let written = param.default.as_deref()?;
                    let text = match written {
                        "\"\"" => String::new(),
                        other => other.strip_prefix('"')?.strip_suffix('"')?.to_owned(),
                    };
                    Some(Value::Str(vec![Piece::Text(text)]))
                })
                .unwrap_or_default();
            frame.env.insert(param.name.clone(), value);
        }
        let Some(body) = method.node.child_by_field_name("body") else {
            return Value::Unknown;
        };
        self.stack.push(key);
        let before = self.returned.take();
        let result = if body.kind() == "arrow_expression_clause" {
            self.eval(body, &mut frame, 0)
        } else {
            self.run(body, &mut frame);
            self.returned.take().unwrap_or_default()
        };
        self.returned = before;
        self.stack.pop();
        result
    }

    /// Where this call is written; for a helper that only hands on what it is
    /// given, where the helper was called.
    fn site(&self, call: Node<'t>, frame: &Frame) -> Site {
        let arguments = call
            .child_by_field_name("arguments")
            .map(children)
            .unwrap_or_default();
        let hands_on = !arguments.is_empty()
            && arguments
                .iter()
                .all(|a| frame.params.contains(self.text(frame.file, *a)));
        match frame.called_from {
            Some(site) if hands_on => site,
            _ => (
                frame.file,
                call.start_byte(),
                call.end_byte(),
                call.start_position().row as u32 + 1,
            ),
        }
    }

    /// The body of a lambda whose parameter is this route builder.
    fn lambda(&mut self, node: Node<'t>, group: usize, frame: &mut Frame) {
        let parameters = node.child_by_field_name("parameters");
        let name = parameters.map(|p| {
            let written = self.text(frame.file, p);
            last(written.trim_matches(['(', ')'])).to_owned()
        });
        if let (Some(name), Some(body)) = (name, node.child_by_field_name("body")) {
            let mut inner = frame.clone();
            inner.env.insert(name, Value::Group(group));
            self.run(body, &mut inner);
        }
    }

    /// A call on a route builder, a mapping or what `MapControllers` returns
    /// that is not a method of the project.
    fn builder_call(
        &mut self,
        call: Node<'t>,
        name: &str,
        subject: Value,
        values: &[(Option<&'t str>, Value)],
        frame: &mut Frame,
    ) -> Value {
        let file = frame.file;
        let at = (file, call.start_byte());
        let conditional = self.conditional(frame, call);
        let arguments = call
            .child_by_field_name("arguments")
            .map(children)
            .unwrap_or_default();
        let source: &'t str = self.text_of(file);
        let written = |n: usize| {
            arguments
                .get(n)
                .and_then(|a| source.get(a.byte_range()))
                .unwrap_or_default()
                .to_owned()
        };
        let pattern = |n: usize| match values.get(n) {
            Some((_, Value::Str(text))) => text.clone(),
            _ => vec![Piece::Hole(format!("the pattern `{}`", written(n)))],
        };
        let line = call.start_position().row as u32 + 1;
        let (site_file, start, end, site_line) = self.site(call, frame);
        let group = match subject {
            Value::Group(group) => Some(group),
            _ => None,
        };
        if let Some(group) = group {
            if let Some(&(_, verb)) = VERBS.iter().find(|v| v.0 == name) {
                self.visited.insert(at);
                if values.is_empty() {
                    return Value::Unknown;
                }
                let handler = match values.last() {
                    Some((_, Value::Handler(handler))) if values.len() > 1 => handler.clone(),
                    _ => {
                        let label = arguments
                            .len()
                            .checked_sub(1)
                            .map_or_else(String::new, written);
                        Handler {
                            label,
                            at: None,
                            lambda: false,
                            guards: Vec::new(),
                            anonymous: false,
                        }
                    }
                };
                self.pending.push(Pending {
                    group,
                    verb,
                    pattern: pattern(0),
                    handler,
                    file: site_file,
                    line: site_line,
                    call: (start, end),
                    conditional,
                    guards: Vec::new(),
                    anonymous: false,
                });
                return Value::Endpoint(vec![self.pending.len() - 1]);
            }
            if name == "MapGroup" {
                return Value::Group(self.group(Some(group), Some(pattern(0))));
            }
            if CONTROLLERS.contains(&name) {
                self.served.push(group);
                return Value::Controllers;
            }
            let serves = name.starts_with("Map") || SERVING.contains(&name);
            if serves {
                let (mut path, known) = self.render(group);
                let prefix = known.ok().filter(|_| name == "MapIdentityApi");
                if let Some((_, Value::Str(text))) = values.first()
                    && let [Piece::Text(own)] = &text[..]
                {
                    path = join(&[path, own.clone()]);
                }
                self.framework.insert(
                    (file, call.start_byte(), path.clone()),
                    Framework {
                        what: name.to_owned(),
                        path,
                        file: self.sources[file].path.to_owned(),
                        line,
                        prefix,
                    },
                );
                return Value::Endpoint(Vec::new());
            }
        }
        let root = group.is_some_and(|g| self.groups[g].parent.is_none());
        // The start-up pipeline of the application is judged as a whole.
        if root && name != "RequireAuthorization" {
            return Value::Unknown;
        }
        let guard = match name {
            "AllowAnonymous" => None,
            "RequireAuthorization" => {
                let plain = values.is_empty();
                let what = if plain {
                    "RequireAuthorization"
                } else {
                    "RequireAuthorization(with a policy)"
                };
                Some(if conditional {
                    check(format!("{what} (only in some builds or cases)"), false)
                } else {
                    check(what, plain)
                })
            }
            name if HARMLESS.contains(&name) => return subject,
            name => Some(check(format!("`{name}`"), false)),
        };
        // A conditional opening is not counted on.
        let opens = guard.is_none() && !conditional;
        match &subject {
            &Value::Group(group) => {
                self.groups[group].anonymous |= opens;
                self.groups[group].guards.extend(guard);
            }
            Value::Endpoint(found) => {
                for &at in found {
                    self.pending[at].anonymous |= opens;
                    self.pending[at].guards.extend(guard.clone());
                }
            }
            Value::Controllers => self.controllers.extend(guard),
            _ => {}
        }
        subject
    }

    /// The prefix of a group as a path, and its templates if all are known.
    fn render(&self, group: usize) -> (String, Result<Vec<String>, String>) {
        let mut chain = Vec::new();
        let mut at = Some(group);
        while let Some(group) = at {
            if let Some(segment) = &self.groups[group].segment {
                chain.push(segment);
            }
            at = self.groups[group].parent;
        }
        chain.reverse();
        templates(&chain)
    }

    fn finish_route(&self, pending: &Pending) -> Mapping {
        let mut chain = Vec::new();
        let mut checks = pending.guards.clone();
        let mut anonymous = pending.anonymous || pending.handler.anonymous;
        let mut at = Some(pending.group);
        while let Some(group) = at {
            let group = &self.groups[group];
            chain.extend(group.segment.as_ref());
            checks.extend(group.guards.iter().cloned());
            anonymous |= group.anonymous;
            at = group.parent;
        }
        chain.reverse();
        chain.push(&pending.pattern);
        checks.extend(pending.handler.guards.iter().cloned());
        if anonymous {
            checks.retain(|g| g.name.starts_with('`'));
        }
        let mut guards: Vec<Guard> = Vec::new();
        for guard in checks {
            if !guards.contains(&guard) {
                guards.push(guard);
            }
        }
        let (path, templates) = templates(&chain);
        let (templates, unknown) = match templates {
            Ok(found) => (found, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        Mapping {
            fast: None,
            verb: pending.verb.to_owned(),
            path,
            templates,
            unknown,
            handler: pending.handler.label.clone(),
            handler_at: pending.handler.at.clone(),
            lambda: pending.handler.lambda,
            file: self.sources[pending.file].path.to_owned(),
            line: pending.line,
            call: pending.call,
            conditional: pending.conditional,
            guards,
            anonymous,
        }
    }
}

/// `/a/b` of the templates.
fn join(templates: &[String]) -> String {
    let parts: Vec<&str> = templates
        .iter()
        .flat_map(|t| t.split('/'))
        .filter(|p| !p.is_empty())
        .collect();
    format!("/{}", parts.join("/"))
}

fn templates(chain: &[&Text]) -> (String, Result<Vec<String>, String>) {
    let mut holes = Vec::new();
    let written: Vec<String> = chain
        .iter()
        .map(|text| {
            text.iter()
                .map(|piece| match piece {
                    Piece::Text(text) => text.as_str(),
                    Piece::Hole(why) => {
                        holes.push(why.clone());
                        "{?}"
                    }
                })
                .collect()
        })
        .collect();
    let path = join(&written);
    if holes.is_empty() {
        (path, Ok(written))
    } else {
        (path, Err(holes.join(", ")))
    }
}

/// The classes and methods of one file; `""` holds the top-level functions.
fn declare<'t>(reader: &mut Reader<'t>, file: usize, root: Node<'t>) {
    let top = reader.classes.len();
    reader.classes.push(Class {
        name: String::new(),
        bases: Vec::new(),
        abstract_: false,
        interface: false,
        methods: Vec::new(),
        properties: BTreeMap::new(),
        file,
    });
    let mut work = vec![(root, top)];
    while let Some((node, mut class)) = work.pop() {
        match node.kind() {
            "class_declaration"
            | "struct_declaration"
            | "record_declaration"
            | "interface_declaration" => {
                let bases = children(node)
                    .into_iter()
                    .filter(|c| c.kind() == "base_list")
                    .flat_map(children)
                    .map(|b| last(reader.text(file, b)).to_owned())
                    .collect();
                let abstract_ = children(node)
                    .iter()
                    .any(|c| c.kind() == "modifier" && reader.text(file, *c) == "abstract");
                class = reader.classes.len();
                reader.classes.push(Class {
                    name: reader.field(file, node, "name").to_owned(),
                    bases,
                    abstract_,
                    interface: node.kind() == "interface_declaration",
                    methods: Vec::new(),
                    properties: BTreeMap::new(),
                    file,
                });
            }
            "method_declaration" | "local_function_statement" => {
                let method = Method { node, file, class };
                reader.classes[class].methods.push(method);
                let name = reader.field(file, node, "name").to_owned();
                reader.by_name.entry(name).or_default().push(method);
            }
            "property_declaration" => {
                let name = reader.field(file, node, "name").to_owned();
                let value = node
                    .child_by_field_name("value")
                    .and_then(|v| match v.kind() {
                        "arrow_expression_clause" => v.named_child(0),
                        _ => Some(v),
                    });
                reader.classes[class].properties.insert(name, value);
            }
            _ => {}
        }
        work.extend(children(node).into_iter().rev().map(|c| (c, class)));
    }
}

/// Reads the mappings of these C# files, given as path and text.
pub(super) fn read(files: &[(&str, &str)]) -> Mapped {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return Mapped::default();
    }
    let mut sources = Vec::new();
    let mut trees: Vec<Tree> = Vec::new();
    for &(path, text) in files {
        let (text, optional) = unconditional(text);
        if let Some(tree) = parser.parse(&text, None) {
            trees.push(tree);
            sources.push(Source {
                path,
                text,
                optional,
            });
        }
    }
    interpret(&sources, &trees)
}

/// The mappings of the sources of a project, with what a user interface adds.
pub(super) fn of(project: &Project, sources: &[String]) -> Mapped {
    let wanted: BTreeSet<&String> = sources.iter().collect();
    let files: Vec<(&str, &str)> = project
        .files
        .iter()
        .filter(|f| wanted.contains(&f.path))
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    let mut mapped = read(&files);
    mapped.framework.extend(screens(project));
    mapped
}

/// Pages, views and components: counted and named, never converted.
pub(super) fn screens(project: &Project) -> Vec<Framework> {
    let mut found: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
    for file in &project.files {
        let path = file.path.as_str();
        if detect::is_build_output(path) {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let kind = match detect::extension(path).as_str() {
            "razor" if name != "_Imports.razor" => "Blazor components",
            "cshtml"
                if file
                    .text
                    .trim_start_matches('\u{feff}')
                    .trim_start()
                    .starts_with("@page") =>
            {
                "Razor Pages"
            }
            "cshtml" if !name.starts_with('_') => "MVC views",
            _ => continue,
        };
        found.entry(kind).or_insert((0, path)).0 += 1;
    }
    found
        .into_iter()
        .map(|(kind, (count, first))| Framework {
            what: format!("{count} {kind}"),
            path: String::new(),
            file: first.to_owned(),
            line: 1,
            prefix: None,
        })
        .collect()
}

fn interpret<'t>(sources: &'t [Source<'t>], trees: &'t [Tree]) -> Mapped {
    let mut reader = Reader {
        sources,
        classes: Vec::new(),
        by_name: HashMap::new(),
        groups: Vec::new(),
        pending: Vec::new(),
        framework: BTreeMap::new(),
        controllers: Vec::new(),
        served: Vec::new(),
        visited: BTreeSet::new(),
        stack: Vec::new(),
        steps: 0,
        nesting: 0,
        returned: None,
    };
    for (file, tree) in trees.iter().enumerate() {
        declare(&mut reader, file, tree.root_node());
    }
    // The start of the program: top-level statements, `Main` and `Startup`.
    for (file, tree) in trees.iter().enumerate() {
        let statements: Vec<Node<'t>> = children(tree.root_node())
            .into_iter()
            .filter(|n| n.kind() == "global_statement")
            .collect();
        let class = reader
            .classes
            .iter()
            .position(|c| c.file == file && c.name.is_empty())
            .unwrap_or_default();
        let mut frame = Frame {
            file,
            class,
            ..Frame::default()
        };
        for statement in statements {
            reader.run(statement, &mut frame);
        }
    }
    let starts: Vec<Method<'t>> = ["Main", "Configure"]
        .iter()
        .filter_map(|n| reader.by_name.get(*n))
        .flatten()
        .copied()
        .filter(|m| {
            reader.field(m.file, m.node, "name") == "Main"
                || reader.classes[m.class].name == "Startup"
        })
        .collect();
    for method in starts {
        let mut passed = Vec::new();
        for param in reader.params(method) {
            let value = if BUILDERS.contains(&param.ty.as_str()) {
                Value::Group(reader.group(None, None))
            } else {
                Value::Unknown
            };
            passed.push((None, value));
        }
        reader.follow(method, passed, &Frame::default(), None);
    }
    unreached(&mut reader, trees);
    let fast = fast_endpoints(&reader, trees);
    let routes = reader
        .pending
        .iter()
        .map(|p| reader.finish_route(p))
        .chain(fast);
    let mut seen = BTreeSet::new();
    let routes = routes
        .filter(|r| seen.insert((r.file.clone(), r.call, r.verb.clone(), r.path.clone())))
        .collect();
    let unfollowed = trees.iter().enumerate().any(|(file, tree)| {
        all(tree.root_node()).into_iter().any(|node| {
            node.kind() == "invocation_expression"
                && node
                    .child_by_field_name("function")
                    .and_then(|f| f.child_by_field_name("name"))
                    .is_some_and(|n| reader.text(file, n) == "RequireAuthorization")
                && !reader.visited.contains(&(file, node.start_byte()))
        })
    });
    for group in reader.served.clone() {
        let mut at = Some(group);
        while let Some(group) = at {
            let found = reader.groups[group].guards.clone();
            reader.controllers.extend(found);
            at = reader.groups[group].parent;
        }
    }
    Mapped {
        routes,
        framework: reader.framework.into_values().collect(),
        controllers: reader.controllers,
        unfollowed,
    }
}

/// Calls of an endpoint class of FastEndpoints that do not say who may call.
const FAST_HARMLESS: &[&str] = &[
    "Summary",
    "Description",
    "Tags",
    "Validator",
    "DontAutoTag",
    "ResponseCache",
    "Throttle",
    "AllowFileUploads",
    "AllowFormData",
    "DontCatchExceptions",
];
const FAST_BASES: &[&str] = &[
    "Endpoint",
    "EndpointWithoutRequest",
    "EndpointWithMapper",
    "EndpointWithMapping",
];

/// Every class declaration, and the types that a base list gives to a class
/// which is not an endpoint: a validator of a request is one of those.
struct Shapes<'t> {
    declared: BTreeMap<&'t str, Vec<Declared<'t>>>,
    given: BTreeSet<&'t str>,
}

impl<'t> Shapes<'t> {
    fn read(reader: &Reader<'t>, trees: &'t [Tree]) -> Self {
        let mut declared: BTreeMap<&str, Vec<Declared<'t>>> = BTreeMap::new();
        let mut given = BTreeSet::new();
        for (file, tree) in trees.iter().enumerate() {
            let text = reader.text_of(file);
            for node in all(tree.root_node()) {
                let kind = node.kind();
                if kind == "base_list" {
                    let written = reader.text(file, node);
                    let endpoint = written.trim_start_matches(':').trim_start();
                    if !endpoint.starts_with("Endpoint") {
                        let words = written.split_once('<').map_or("", |(_, rest)| rest);
                        given.extend(words.split(|c: char| !(c.is_alphanumeric() || c == '_')));
                    }
                } else if kind.ends_with("_declaration")
                    && let Some(name) = node.child_by_field_name("name")
                    && matches!(
                        kind,
                        "class_declaration" | "record_declaration" | "struct_declaration"
                    )
                {
                    declared
                        .entry(reader.text(file, name))
                        .or_default()
                        .push(Declared { node, text });
                }
            }
        }
        Self { declared, given }
    }

    fn exact(&self, name: &str) -> Option<Vec<String>> {
        let found = |name: &str| self.declared.get(name).cloned().unwrap_or_default();
        let [class] = found(name)[..] else {
            return None;
        };
        endpoints_fast::exact(class, &found, &|asked| self.given.contains(asked))
    }
}

/// The routes of the endpoint classes of FastEndpoints: `Configure` says verb,
/// path and who may call. Every caller must be signed in unless it says not.
fn fast_endpoints<'t>(reader: &Reader<'t>, trees: &'t [Tree]) -> Vec<Mapping> {
    if !reader
        .sources
        .iter()
        .any(|s| s.text.contains("FastEndpoints"))
    {
        return Vec::new();
    }
    // `c.Endpoints.RoutePrefix = "api"` is in front of every one.
    let mut prefix: Option<Piece> = None;
    for (file, tree) in trees.iter().enumerate() {
        for node in all(tree.root_node()) {
            if node.kind() == "assignment_expression"
                && reader
                    .field(file, node, "left")
                    .ends_with("Endpoints.RoutePrefix")
                && let Some(value) = node.child_by_field_name("right")
            {
                prefix = Some(string_value(value, &reader.sources[file].text).map_or_else(
                    || Piece::Hole("the route prefix of FastEndpoints".into()),
                    Piece::Text,
                ));
            }
        }
    }
    let classes: BTreeSet<usize> = FAST_BASES.iter().flat_map(|b| reader.below(b)).collect();
    let shapes = Shapes::read(reader, trees);
    let mut routes = Vec::new();
    for class in classes {
        // The nearest class of the chain that has the method.
        let method = |names: &[&str]| {
            let mut at = Some(class);
            for _ in 0..DEPTH {
                let here = at?;
                if let Some(found) = names.iter().find_map(|n| reader.named(here, n)) {
                    return Some(found);
                }
                at = reader.classes[here].bases.iter().find_map(|base| {
                    reader
                        .classes
                        .iter()
                        .position(|c| c.name == *base && !c.interface)
                });
            }
            None
        };
        let name = &reader.classes[class].name;
        let file = reader.classes[class].file;
        let (mut verbs, mut paths) = (Vec::new(), Vec::new());
        let mut guards = Vec::new();
        let (mut anonymous, mut grouped) = (false, None);
        let mut line = 1;
        let mut call = (0, 0);
        let configure = method(&["Configure"]);
        let calls = configure.map(|m| all(m.node)).unwrap_or_default();
        for node in calls {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some(function) = node.child_by_field_name("function") else {
                continue;
            };
            if !matches!(function.kind(), "identifier" | "generic_name") {
                continue;
            }
            let Some(configure) = configure else { continue };
            let text = reader.text(configure.file, function);
            let arguments: Vec<Node<'t>> = node
                .child_by_field_name("arguments")
                .map(children)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|a| a.named_child(0))
                .collect();
            let written = |a: &Node<'t>| {
                string_value(*a, &reader.sources[configure.file].text).map_or_else(
                    || Piece::Hole(format!("the pattern `{}`", reader.text(configure.file, *a))),
                    Piece::Text,
                )
            };
            let mut mapped_here = false;
            match last(text) {
                verb @ ("Get" | "Post" | "Put" | "Delete" | "Patch" | "Head") => {
                    verbs.push(verb.to_ascii_uppercase());
                    paths.extend(arguments.iter().map(written));
                    mapped_here = true;
                }
                "Verbs" => {
                    verbs.extend(
                        arguments
                            .iter()
                            .map(|a| last(reader.text(configure.file, *a)).to_ascii_uppercase()),
                    );
                }
                "Routes" => {
                    paths.extend(arguments.iter().map(written));
                    mapped_here = true;
                }
                "AllowAnonymous" => anonymous = true,
                found @ ("Roles" | "Policies" | "Permissions" | "Claims" | "AuthSchemes") => {
                    guards.push(check(format!("{found}(..)"), false));
                }
                "Group" => grouped = Some(text.to_owned()),
                found if FAST_HARMLESS.contains(&found) => {}
                found => guards.push(check(format!("`{found}`"), false)),
            }
            if mapped_here {
                line = node.start_position().row as u32 + 1;
                call = (node.start_byte(), node.end_byte());
            }
        }
        if !anonymous {
            guards.insert(0, check("signed in (the default of FastEndpoints)", true));
        }
        let handler = method(&["HandleAsync", "ExecuteAsync", "Handle"]);
        if paths.is_empty() {
            paths.push(Piece::Hole(format!(
                "no path is written in {name}.Configure"
            )));
        }
        if verbs.is_empty() {
            verbs.push("ANY".into());
        }
        let open = super::rules::endpoints_open();
        let fast = shapes.exact(name).filter(|_| open);
        for path in &paths {
            let mut chain: Vec<Text> = prefix.iter().map(|p| vec![p.clone()]).collect();
            if let Some(group) = &grouped {
                chain.push(vec![Piece::Hole(format!("the prefix of {group}"))]);
            }
            chain.push(vec![path.clone()]);
            let (path, found) = templates(&chain.iter().collect::<Vec<_>>());
            for verb in &verbs {
                let (templates, unknown) = match found.clone() {
                    Ok(found) => (found, None),
                    Err(why) => (Vec::new(), Some(why)),
                };
                routes.push(Mapping {
                    fast: fast.clone(),
                    verb: verb.clone(),
                    path: path.clone(),
                    templates,
                    unknown,
                    handler: handler.map_or_else(|| name.clone(), |h| reader.label(h)),
                    handler_at: handler
                        .map(|h| (reader.sources[h.file].path.to_owned(), h.node.start_byte())),
                    lambda: false,
                    file: reader.sources[file].path.to_owned(),
                    line,
                    call,
                    conditional: false,
                    guards: guards.clone(),
                    anonymous: anonymous && open,
                });
            }
        }
    }
    routes
}

/// Mappings that no way from the start of the program leads to: listed, with
/// the prefix not known.
fn unreached<'t>(reader: &mut Reader<'t>, trees: &'t [Tree]) {
    let methods: Vec<Method<'t>> = reader
        .classes
        .iter()
        .flat_map(|c| c.methods.iter().copied())
        .collect();
    for (file, tree) in trees.iter().enumerate() {
        for node in all(tree.root_node()) {
            if node.kind() != "invocation_expression"
                || reader.visited.contains(&(file, node.start_byte()))
            {
                continue;
            }
            let Some(function) = node.child_by_field_name("function") else {
                continue;
            };
            let name = last(reader.field(file, function, "name"));
            if !VERBS.iter().any(|v| v.0 == name && v.0 != "Map") {
                continue;
            }
            let method = methods
                .iter()
                .copied()
                .filter(|m| {
                    m.file == file
                        && m.node.start_byte() <= node.start_byte()
                        && node.end_byte() <= m.node.end_byte()
                })
                .min_by_key(|m| m.node.end_byte() - m.node.start_byte());
            let params = method.map(|m| reader.params(m)).unwrap_or_default();
            let arguments: Vec<&str> = node
                .child_by_field_name("arguments")
                .map(children)
                .unwrap_or_default()
                .into_iter()
                .map(|a| reader.text(file, a))
                .collect();
            // A helper that hands on what it is given maps nothing itself.
            if !arguments.is_empty()
                && arguments
                    .iter()
                    .all(|a| params.iter().any(|p| p.name == *a))
            {
                continue;
            }
            let receiver = reader.field(file, function, "expression");
            let builder = params
                .iter()
                .any(|p| BUILDERS.contains(&p.ty.as_str()) && p.name == receiver);
            let shaped =
                arguments.len() >= 2 && (arguments[0].contains('"') || arguments[1].contains("=>"));
            if !(builder || shaped) {
                continue;
            }
            match method.filter(|_| builder) {
                Some(method) => {
                    let why = format!(
                        "where `{}` is called from was not followed",
                        reader.label(method)
                    );
                    let mut passed = Vec::new();
                    for param in &params {
                        let value = if BUILDERS.contains(&param.ty.as_str()) {
                            Value::Group(reader.unknown_group(why.clone()))
                        } else {
                            Value::Unknown
                        };
                        passed.push((None, value));
                    }
                    reader.follow(method, passed, &Frame::default(), None);
                }
                None => {
                    let why = format!("what `{receiver}` is was not followed");
                    let group = reader.unknown_group(why);
                    let class = method.map_or(0, |m| m.class);
                    let mut frame = Frame {
                        file,
                        class,
                        ..Frame::default()
                    };
                    frame.env.insert(receiver.to_owned(), Value::Group(group));
                    reader.eval(node, &mut frame, 0);
                }
            }
        }
    }
}
