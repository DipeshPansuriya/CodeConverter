//! The login dependencies of a FastAPI project. Every function of the chain is
//! compared token for token with one shape; only the names it uses are free, and
//! each of those is resolved. A function that differs in anything (another
//! statement, argument or option) is not read, and the address stays closed.
//! What the shapes say is run by `py_login.rs` in the order FastAPI runs it.

use std::collections::BTreeMap;

use conv_core::model::Project;
use tree_sitter::Node;

use crate::python::index::{Index, Value, arguments, bare, children};
use crate::python::rules::status_code;

use super::database::{self, Database};
use super::models::string_literal;

/// Off until the security review of this reading passed.
pub(super) const PYTHON_LOGIN_REVIEWED: bool = false;

pub(super) const RUNTIME: &str = include_str!("py_login.rs");

/// What `py_login.rs` needs beside what a database project has.
pub(super) const DEPENDENCIES: [&str; 3] = [
    "base64 = \"=0.23.1\"\n",
    "hmac = \"=0.13.0\"\n",
    "sha2 = \"=0.11.3\"\n",
];

pub(super) fn reviewed() -> bool {
    PYTHON_LOGIN_REVIEWED || cfg!(test)
}

type Read<T> = Result<T, String>;
type Holes<'a> = BTreeMap<String, Node<'a>>;
type Refusal = (u16, String);

fn no<T>(why: &str) -> Read<T> {
    Err(why.to_owned())
}

// ----- shapes -----

fn significant(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|c| {
            // Comments, docstrings and a trailing comma change nothing.
            c.kind() != "comment"
                && c.kind() != ","
                && !(c.kind() == "expression_statement"
                    && c.named_child_count() == 1
                    && c.named_child(0).is_some_and(|s| s.kind() == "string"))
        })
        .collect()
}

/// Holes that stand for a local name: a plain name, each its own.
const LOCALS: [&str; 17] = [
    "H_token",
    "H_name",
    "H_row",
    "H_word",
    "H_key",
    "H_self",
    "H_request",
    "H_env",
    "H_class",
    "H_copy",
    "H_expire",
    "H_content",
    "H_delta",
    "H_user",
    "H_repo",
    "H_settings",
    "H_flag",
];

fn same<'a>(
    pattern: Node<'_>,
    shape: &str,
    node: Node<'a>,
    source: &str,
    holes: &mut Holes<'a>,
) -> bool {
    let written = &shape[pattern.byte_range()];
    // `H_x;` as a statement stands for its expression.
    if written.starts_with("H_") && !written.contains(|c: char| !(c.is_alphanumeric() || c == '_'))
    {
        let node = bare(node);
        let text = &source[node.byte_range()];
        return match holes.get(written) {
            Some(before) => &source[before.byte_range()] == text,
            None => {
                let local = LOCALS.contains(&written);
                let taken = local
                    && holes.iter().any(|(hole, other)| {
                        LOCALS.contains(&hole.as_str()) && &source[other.byte_range()] == text
                    });
                if taken || (local && node.kind() != "identifier") {
                    return false;
                }
                holes.insert(written.to_owned(), node);
                true
            }
        };
    }
    if pattern.kind() != node.kind() {
        return false;
    }
    if pattern.kind() == "string" {
        return string_literal(written)
            .is_some_and(|a| string_literal(&source[node.byte_range()]) == Some(a));
    }
    let (a, b) = (significant(pattern), significant(node));
    if a.is_empty() && b.is_empty() {
        return written == &source[node.byte_range()];
    }
    a.len() == b.len()
        && a.into_iter()
            .zip(b)
            .all(|(a, b)| same(a, shape, b, source, holes))
}

/// The holes of `shape` when `body` is it.
fn shaped<'a>(shape: &str, body: Node<'a>, source: &str) -> Option<Holes<'a>> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .ok()?;
    // Inside a function, so that `return` and `await` stand.
    let written = format!(
        "async def f():\n{}",
        shape
            .lines()
            .map(|l| format!("    {l}\n"))
            .collect::<String>()
    );
    let tree = parser.parse(&written, None)?;
    let pattern = tree
        .root_node()
        .named_child(0)?
        .child_by_field_name("body")?;
    if tree.root_node().has_error() {
        return None;
    }
    let mut holes = Holes::new();
    same(pattern, &written, body, source, &mut holes).then_some(holes)
}

// ----- the reader -----

/// The text a name stands for, written here or as a constant that nothing
/// changes.
fn text_of<'a>(index: &Index<'a>, scope: usize, node: Node<'a>) -> Option<String> {
    let (at, node) = match bare(node).kind() {
        "string" => (scope, bare(node)),
        _ => index.constant(scope, node)?,
    };
    if node.kind() != "string" || children(node).iter().any(|c| c.kind() == "interpolation") {
        return None;
    }
    string_literal(index.source(at, node))
}

struct Reader<'r, 'a> {
    index: &'r Index<'a>,
    database: &'r Database,
}

/// A function of the chain, its body read as a shape.
struct Step<'r, 'a> {
    reader: &'r Reader<'r, 'a>,
    f: usize,
    holes: Holes<'a>,
}

impl<'a> Step<'_, 'a> {
    fn hole(&self, name: &str) -> Read<Node<'a>> {
        self.holes
            .get(name)
            .copied()
            .ok_or_else(|| format!("{name} is not read"))
    }

    fn text(&self, name: &str) -> Read<&'a str> {
        let index = self.reader.index;
        Ok(index.source(index.functions[self.f].scope, self.hole(name)?))
    }

    fn value(&self, name: &str) -> Read<Value> {
        let index = self.reader.index;
        Ok(index.eval(index.functions[self.f].scope, self.hole(name)?, 1))
    }

    fn external(&self, name: &str, allowed: &[&str]) -> Read<()> {
        match self.value(name)? {
            Value::External(d) | Value::Made(d) if allowed.contains(&d.as_str()) => Ok(()),
            _ => Err(format!("{} is not {}", self.text(name)?, allowed[0])),
        }
    }

    /// The holes are the parameters of the function, in this order.
    fn parameters(&self, names: &[&str]) -> Read<()> {
        let parameters = &self.reader.index.functions[self.f].parameters;
        let written: Read<Vec<&str>> = names.iter().map(|n| self.text(n)).collect();
        let written = written?;
        if parameters.iter().map(|p| p.name).collect::<Vec<_>>() != written {
            return no("its parameters are not the ones it passes on");
        }
        Ok(())
    }

    fn string(&self, name: &str) -> Read<String> {
        let index = self.reader.index;
        match text_of(index, index.functions[self.f].scope, self.hole(name)?) {
            Some(text) => Ok(text),
            None => Err(format!("{} is no known text", self.text(name)?)),
        }
    }

    fn refusal(&self, status: &str, detail: &str) -> Read<Refusal> {
        let code = match status_code(self.text(status)?) {
            Some(code) => code,
            None => return no("a status code is not known"),
        };
        Ok((code, self.string(detail)?))
    }
}

/// What one login dependency does.
pub(super) struct Login {
    pub settings: Settings,
    header: String,
    missing: Refusal,
    malformed: Refusal,
    other_prefix: Refusal,
    bad_token: Refusal,
    no_user: Refusal,
    claim: String,
    query: String,
    /// The class made from the row.
    pub model: usize,
    pub required: bool,
}

#[derive(PartialEq, Debug)]
pub(super) struct Source {
    pub when: String,
    pub secret: String,
    pub prefix: String,
    pub prefix_default: Option<String>,
}

#[derive(PartialEq, Debug)]
pub(super) struct Settings {
    pub function: usize,
    pub selector: Option<(String, String)>,
    pub sources: Vec<Source>,
    /// The attribute names of the two values.
    secret_field: String,
    prefix_field: String,
}

struct Scheme {
    header: String,
    auto_error: bool,
    missing: Refusal,
}

impl<'r, 'a> Reader<'r, 'a> {
    fn step(&'r self, f: usize, shape: &str) -> Read<Step<'r, 'a>> {
        let function = &self.index.functions[f];
        let source = self.index.text(function.module);
        let holes = shaped(shape, function.body, source)
            .ok_or_else(|| format!("{} is not a form that is read", function.name))?;
        Ok(Step {
            reader: self,
            f,
            holes,
        })
    }

    /// A function of the project without a decorator.
    fn function(&self, scope: usize, node: Node<'a>) -> Read<usize> {
        match self.index.eval(scope, node, 1) {
            Value::Function(f) if self.index.functions[f].decorators.is_empty() => Ok(f),
            _ => Err(format!(
                "{} is no plain function of the project",
                self.index.source(scope, node)
            )),
        }
    }

    /// The argument of `Depends(x)` or `Security(x)` without any other.
    fn injected(&self, scope: usize, default: Option<Node<'a>>, marks: &[&str]) -> Read<Node<'a>> {
        let default = default.map(bare).filter(|d| d.kind() == "call");
        let Some(call) = default else {
            return no("a parameter is no dependency");
        };
        let called = call.child_by_field_name("function");
        let known = called.is_some_and(|f| {
            matches!(self.index.eval(scope, f, 1), Value::External(d) | Value::Made(d)
                if marks.iter().any(|m| d == format!("fastapi.{m}")
                    || d == format!("fastapi.param_functions.{m}")))
        });
        let (plain, named) = arguments(call, self.index.text(self.index.scopes[scope].module));
        match (&plain[..], known && named.is_empty()) {
            ([one], true) => Ok(*one),
            _ => no("a dependency is not read"),
        }
    }

    /// `factory(...)` where the factory is `return a if flag else b` with a
    /// keyword-only flag that has a default.
    fn chosen(&self, scope: usize, node: Node<'a>) -> Read<usize> {
        let node = bare(node);
        if node.kind() != "call" {
            return self.function(scope, node);
        }
        let called = node
            .child_by_field_name("function")
            .ok_or("a dependency is not read")?;
        let factory = self.function(scope, called)?;
        let step = self.step(factory, "return H_a if H_flag else H_b")?;
        let function = &self.index.functions[factory];
        let [flag] = &function.parameters[..] else {
            return no("the factory has other parameters");
        };
        let head = function
            .body
            .parent()
            .and_then(|d| d.child_by_field_name("parameters"))
            .map_or("", |p| self.index.source(function.outer, p));
        if flag.name != step.text("H_flag")? || !head.replace([' ', '\n'], "").starts_with("(*,") {
            return no("the factory flag is not read");
        }
        let truth = |node: Option<Node<'a>>| match node.map(|n| n.kind()) {
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            _ => no("the flag is no literal"),
        };
        let (plain, named) = arguments(node, self.index.text(self.index.scopes[scope].module));
        if !plain.is_empty() || named.keys().any(|k| *k != flag.name) {
            return no("the factory call is not read");
        }
        let set = match named.get(flag.name) {
            Some(given) => truth(Some(*given))?,
            None => truth(flag.default)?,
        };
        let chosen = step.hole(if set { "H_a" } else { "H_b" })?;
        self.function(function.scope, chosen)
    }

    // ----- settings -----

    /// A class that is `pydantic.BaseSettings` through project classes only,
    /// none of which runs code of its own.
    fn settings_lineage(&self, class: usize) -> Read<Vec<usize>> {
        let lineage = self.index.lineage(class);
        let mut base = false;
        for c in &lineage {
            let class = &self.index.classes[*c];
            if class.bases.len() != 1 {
                return no("a settings class has several bases");
            }
            match self.index.eval(class.outer, class.bases[0], 1) {
                Value::Class(_) => {}
                Value::External(d) if d == "pydantic.BaseSettings" => base = true,
                _ => return no("a settings class has a base that is not read"),
            }
            for f in class.methods.values() {
                let function = &self.index.functions[*f];
                let decorated: Vec<&str> = function
                    .decorators
                    .iter()
                    .map(|d| self.index.source(function.outer, *d))
                    .collect();
                if function.name.starts_with("__")
                    || function.name == "settings_customise_sources"
                    || decorated.iter().any(|d| *d != "property")
                {
                    return no("a settings class runs code of its own");
                }
            }
        }
        if !base {
            return no("the settings are no pydantic BaseSettings");
        }
        Ok(lineage)
    }

    /// `env_prefix` of the nearest `Config` that writes it.
    fn prefix_of(&self, lineage: &[usize]) -> Read<String> {
        let mut prefix = None;
        for c in lineage {
            let class = &self.index.classes[*c];
            let source = self.index.text(class.module);
            for node in children(class.body) {
                if node.kind() != "class_definition" {
                    continue;
                }
                let body = node
                    .child_by_field_name("body")
                    .ok_or("a Config is not read")?;
                for line in children(body) {
                    if line.kind() == "comment" || line.kind() == "pass_statement" {
                        continue;
                    }
                    let text = source[line.byte_range()].replace(' ', "");
                    let Some((key, value)) = text.split_once('=') else {
                        return no("a Config is not read");
                    };
                    match key {
                        "env_file" | "env_file_encoding" | "validate_assignment" => {}
                        "case_sensitive" if value == "False" => {}
                        "env_prefix" => {
                            let value = string_literal(value).ok_or("a prefix is not literal")?;
                            prefix.get_or_insert(value);
                        }
                        _ => return Err(format!("the settings Config sets {key}")),
                    }
                }
            }
        }
        Ok(prefix.unwrap_or_default())
    }

    /// Annotation and default of a field, from the nearest class that has it.
    fn field(&self, lineage: &[usize], name: &str) -> Read<(usize, Node<'a>, Option<Node<'a>>)> {
        for c in lineage {
            let class = &self.index.classes[*c];
            if let Some((_, annotation, value)) = class.fields.iter().find(|f| f.0 == name) {
                let annotation = annotation.ok_or("a setting has no type")?;
                return Ok((class.outer, annotation, *value));
            }
        }
        Err(format!("there is no setting {name}"))
    }

    /// The values the two attributes have under one settings class.
    fn source(&self, class: usize, when: String, secret: &str, prefix: &str) -> Read<Source> {
        let lineage = self.settings_lineage(class)?;
        let env = self.prefix_of(&lineage)?;
        let (scope, annotation, _) = self.field(&lineage, secret)?;
        if !matches!(self.index.eval(scope, annotation, 1), Value::External(d) if d == "pydantic.SecretStr")
        {
            return no("the key of the tokens is no SecretStr");
        }
        let (scope, annotation, value) = self.field(&lineage, prefix)?;
        if self.index.source(scope, annotation) != "str" {
            return no("the token prefix is no str");
        }
        let prefix_default = match value {
            Some(v) => {
                Some(string_literal(self.index.source(scope, v)).ok_or("a default is no literal")?)
            }
            None => None,
        };
        // A default of the key is never taken over: the environment must hold it.
        Ok(Source {
            when,
            secret: format!("{env}{secret}").to_uppercase(),
            prefix: format!("{env}{prefix}").to_uppercase(),
            prefix_default,
        })
    }

    /// The cached function that gives the settings.
    fn settings(&self, f: usize, secret: &str, prefix: &str) -> Read<Settings> {
        let function = &self.index.functions[f];
        let cached = match &function.decorators[..] {
            [d] => matches!(
                self.index.eval(function.outer, bare_call(*d), 1),
                Value::External(d) | Value::Made(d) if d == "functools.lru_cache"
            ),
            _ => false,
        };
        if !cached || !function.parameters.is_empty() || function.asynchronous {
            return no("the settings function is not a plain cached function");
        }
        let made = |selector, sources| Settings {
            function: f,
            selector,
            sources,
            secret_field: secret.to_owned(),
            prefix_field: prefix.to_owned(),
        };
        if let Ok(step) = self.step(f, "return H_class()") {
            let Value::Class(class) = step.value("H_class")? else {
                return no("the settings class is not known");
            };
            let source = self.source(class, String::new(), secret, prefix)?;
            return Ok(made(None, vec![source]));
        }
        let step = self.step(
            f,
            "H_env = H_base().H_field\nH_class = H_map[H_env]\nreturn H_class()",
        )?;
        let Value::Class(base) = step.value("H_base")? else {
            return no("the selector class is not known");
        };
        let lineage = self.settings_lineage(base)?;
        let env = self.prefix_of(&lineage)?;
        let field = step.text("H_field")?;
        let (scope, annotation, default) = self.field(&lineage, field)?;
        let Value::Class(choices) = self.index.eval(scope, annotation, 1) else {
            return no("the selector is no enum");
        };
        let class = &self.index.classes[choices];
        let [base] = class.bases[..] else {
            return no("the selector is no enum");
        };
        if !matches!(self.index.eval(class.outer, base, 1), Value::External(d) if d == "enum.Enum")
            || !class.methods.is_empty()
        {
            return no("the selector is no plain enum");
        }
        let mut values = BTreeMap::new();
        for (name, _, value) in &class.fields {
            let value = value
                .and_then(|v| string_literal(self.index.source(class.outer, v)))
                .ok_or("an enum value is no text")?;
            values.insert(*name, value);
        }
        let member = |scope: usize, node: Node<'a>| -> Read<String> {
            let text = self.index.source(scope, node);
            let (class, name) = text.rsplit_once('.').ok_or("a member is not read")?;
            let object = bare(node).child_by_field_name("object");
            let is = object.is_some_and(|o| self.index.eval(scope, o, 1) == Value::Class(choices));
            values
                .get(name)
                .filter(|_| is && !class.is_empty())
                .cloned()
                .ok_or_else(|| "a member is not read".to_owned())
        };
        let default = member(scope, default.ok_or("the selector has no default")?)?;
        let (at, map) = self
            .index
            .constant(function.scope, step.hole("H_map")?)
            .ok_or("the table of settings classes may change")?;
        let name = step.text("H_map")?;
        let touched = self.index.modules.iter().any(|m| {
            let packed = m.file.text.replace(' ', "");
            [".update(", ".pop(", ".setdefault(", ".clear()"]
                .iter()
                .any(|w| packed.contains(&format!("{name}{w}")))
                || packed
                    .lines()
                    .any(|l| l.contains(&format!("{name}[")) && l.contains("]="))
        });
        if map.kind() != "dictionary" || touched {
            return no("the table of settings classes is not read");
        }
        let mut sources = Vec::new();
        for pair in children(map) {
            if pair.kind() == "comment" {
                continue;
            }
            let (Some(key), Some(value)) = (
                pair.child_by_field_name("key"),
                pair.child_by_field_name("value"),
            ) else {
                return no("the table of settings classes is not read");
            };
            let Value::Class(class) = self.index.eval(at, value, 1) else {
                return no("a settings class is not known");
            };
            sources.push(self.source(class, member(at, key)?, secret, prefix)?);
        }
        let selector = (format!("{env}{field}").to_uppercase(), default);
        Ok(made(Some(selector), sources))
    }

    // ----- the header -----

    /// `APIKeyHeader(name=..., auto_error=...)` or a class of it that only
    /// changes the text of the refusal.
    fn scheme(&self, scope: usize, node: Node<'a>) -> Read<Scheme> {
        let call = bare(node);
        let called = call
            .child_by_field_name("function")
            .ok_or("the header is not read")?;
        let header_class = |d: &str| {
            d == "fastapi.security.APIKeyHeader" || d == "fastapi.security.api_key.APIKeyHeader"
        };
        let mut missing = (403, "Not authenticated".to_owned());
        match self.index.eval(scope, called, 1) {
            Value::External(d) | Value::Made(d) if header_class(&d) => {}
            Value::Class(c) => {
                let class = &self.index.classes[c];
                let base = match class.bases[..] {
                    [base] => self.index.eval(class.outer, base, 1),
                    _ => Value::Unknown,
                };
                let only_call = class.fields.is_empty()
                    && class.assigned.is_empty()
                    && class.methods.len() == 1;
                if !matches!(&base, Value::External(d) if header_class(d)) || !only_call {
                    return no("the header class does more than change the refusal");
                }
                let f = *class
                    .methods
                    .get("__call__")
                    .ok_or("the header class does not override __call__ alone")?;
                let function = &self.index.functions[f];
                if !function.asynchronous || !function.decorators.is_empty() {
                    return no("the header class is not read");
                }
                let step = self.step(
                    f,
                    "try:\n    return await super().__call__(H_request)\nexcept H_base as H_e:\n    raise H_http(status_code=H_e.status_code, detail=H_detail)",
                )?;
                step.parameters(&["H_self", "H_request"]).or_else(|_| {
                    match &function.parameters[..] {
                        [own, request]
                            if own.name == "self" && request.name == step.text("H_request")? =>
                        {
                            Ok(())
                        }
                        _ => no("the header class takes other parameters"),
                    }
                })?;
                step.external(
                    "H_base",
                    &[
                        "starlette.exceptions.HTTPException",
                        "fastapi.HTTPException",
                        "fastapi.exceptions.HTTPException",
                    ],
                )?;
                http_exception(&step, "H_http")?;
                missing.1 = step.string("H_detail")?;
            }
            _ => return no("the header is not read by APIKeyHeader"),
        }
        let (plain, named) = arguments(call, self.index.text(self.index.scopes[scope].module));
        if !plain.is_empty()
            || named
                .keys()
                .any(|k| !["name", "auto_error", "description", "scheme_name"].contains(k))
        {
            return no("the header is made with other arguments");
        }
        let header = named
            .get("name")
            .and_then(|n| text_of(self.index, scope, *n))
            .filter(|text| {
                !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .ok_or("the header name is no known text")?
            .to_ascii_lowercase();
        let auto_error = match named.get("auto_error").map(|n| n.kind()) {
            None | Some("true") => true,
            Some("false") => false,
            _ => return no("auto_error is no literal"),
        };
        Ok(Scheme {
            header,
            auto_error,
            missing,
        })
    }

    /// The two parameters every header step has: the header and the settings.
    fn header_and_settings(&self, f: usize) -> Read<(Scheme, Node<'a>)> {
        let function = &self.index.functions[f];
        let [key, settings] = &function.parameters[..] else {
            return no("the header step takes other inputs");
        };
        let key = self.injected(function.outer, key.default, &["Security", "Depends"])?;
        let scheme = self.scheme(function.outer, key)?;
        let settings = self.injected(function.outer, settings.default, &["Depends"])?;
        Ok((scheme, settings))
    }

    // ----- the token -----

    /// `name(token, key)`: the claim that holds the user's name.
    fn decoding(&self, f: usize) -> Read<String> {
        let step = self.step(
            f,
            "try:\n    return H_model(**H_jwt.decode(H_token, H_key, algorithms=H_algorithms)).H_field\nexcept H_jwterror as H_a:\n    raise H_value(H_first) from H_a\nexcept H_invalid as H_b:\n    raise H_value(H_second) from H_b",
        )?;
        step.parameters(&["H_token", "H_key"])?;
        step.external("H_jwt", &["jwt"])?;
        step.external(
            "H_jwterror",
            &["jwt.PyJWTError", "jwt.exceptions.PyJWTError"],
        )?;
        step.external("H_invalid", &["pydantic.ValidationError"])?;
        step.external("H_value", &["builtins.ValueError"])?;
        let index = self.index;
        let scope = index.functions[f].scope;
        let list = step.hole("H_algorithms")?;
        let names: Vec<Node<'a>> = children(list)
            .into_iter()
            .filter(|c| c.kind() != "comment")
            .collect();
        let only = !names.is_empty()
            && names
                .iter()
                .all(|n| text_of(index, scope, *n).as_deref() == Some("HS256"));
        if list.kind() != "list" || !only {
            return no("the algorithm list is not HS256 alone");
        }
        let Value::Class(model) = step.value("H_model")? else {
            return no("the payload model is not known");
        };
        let field = step.text("H_field")?;
        self.plain_model(model, &[(field, "str")])?;
        Ok(field.to_owned())
    }

    /// A pydantic model that reads these fields as written: nothing runs at
    /// the making of it that could change or refuse them.
    fn plain_model(&self, class: usize, fields: &[(&str, &str)]) -> Read<()> {
        let lineage = self.index.lineage(class);
        let mut base = false;
        for c in &lineage {
            let class = &self.index.classes[*c];
            for b in &class.bases {
                match self.index.eval(class.outer, *b, 1) {
                    Value::Class(_) => {}
                    Value::External(d) if d == "pydantic.BaseModel" => base = true,
                    _ => return no("a model has a base that is not read"),
                }
            }
            for f in class.methods.values() {
                let function = &self.index.functions[*f];
                for d in &function.decorators {
                    let text = self.index.source(function.outer, *d);
                    let named = |f: &(&str, &str)| {
                        text.contains(&format!("\"{}\"", f.0))
                            || text.contains(&format!("'{}'", f.0))
                    };
                    if !text.starts_with("validator(")
                        || text.contains('*')
                        || fields.iter().any(named)
                    {
                        return no("a model checks or changes a field of the login");
                    }
                }
                if function.name.starts_with("__") {
                    return no("a model runs code of its own");
                }
            }
            // A Config may rename or change; these keys do neither here.
            let source = self.index.text(class.module);
            for node in children(class.body) {
                if node.kind() != "class_definition" {
                    continue;
                }
                let text = &source[node.byte_range()];
                if [
                    "anystr_",
                    "extra",
                    "fields",
                    "validate_all",
                    "max_anystr",
                    "min_anystr",
                ]
                .iter()
                .any(|w| text.contains(w))
                {
                    return no("a model Config changes what is read");
                }
            }
        }
        if !base {
            return no("a model is no pydantic model");
        }
        for (name, ty) in fields {
            let (scope, annotation, value) = self.field(&lineage, name)?;
            let plain = value.is_none_or(|v| matches!(v.kind(), "string" | "none"));
            if self.index.source(scope, annotation) != *ty || !plain || name.contains('_') {
                return Err(format!("the field {name} is not a plain {ty}"));
            }
        }
        Ok(())
    }

    // ----- the user -----

    /// The repository method: one query, the model of the row, or not found.
    fn loading(&self, method: usize, keyword: &str) -> Read<(String, usize, usize)> {
        let step = self.step(
            method,
            "H_row = await H_queries.H_query(H_self.connection, H_kw=H_name)\nif H_row:\n    return H_model(**H_row)\nraise H_missing(H_message)",
        )?;
        step.parameters(&["H_self", "H_name"])?;
        if step.text("H_kw")? != keyword || step.text("H_name")? != keyword {
            return no("the repository method takes another name");
        }
        match step.value("H_queries")? {
            Value::Made(d) | Value::External(d) if d == "aiosql.from_path" => {}
            _ => return no("the queries are not the aiosql ones"),
        }
        let query = self.database.query(step.text("H_query")?)?;
        if query.shape != database::Shape::One || query.params != [keyword] {
            return no("the query of the user is not one row by one name");
        }
        let (Value::Class(model), Value::Class(missing)) =
            (step.value("H_model")?, step.value("H_missing")?)
        else {
            return no("the user model or the error is not known");
        };
        let error = &self.index.classes[missing];
        let base = match error.bases[..] {
            [b] => self.index.eval(error.outer, b, 1),
            _ => Value::Unknown,
        };
        if !matches!(base, Value::External(d) if d == "builtins.Exception")
            || !error.methods.is_empty()
        {
            return no("the not-found error is not a plain exception");
        }
        Ok((query.sql.clone(), model, missing))
    }

    /// The dependency that loads the user of a token.
    fn required(&self, f: usize) -> Read<Login> {
        let step = self.step(
            f,
            "try:\n    H_name = H_read(H_token, str(H_settings.H_secret.get_secret_value()))\nexcept H_value:\n    raise H_http(status_code=H_s1, detail=H_d1)\ntry:\n    return await H_repo.H_method(H_keyword=H_name)\nexcept H_missing:\n    raise H_http(status_code=H_s2, detail=H_d2)",
        )?;
        step.parameters(&["H_repo", "H_token", "H_settings"])?;
        step.external("H_value", &["builtins.ValueError"])?;
        http_exception(&step, "H_http")?;
        step.external_str()?;
        let function = &self.index.functions[f];
        if !function.asynchronous || !function.decorators.is_empty() {
            return no("the user dependency is not read");
        }
        let [repo, token, settings] = &function.parameters[..] else {
            return no("the user dependency takes other inputs");
        };
        let repository = database::provided(self.index, function.outer, repo.default)
            .ok_or("the repository is not read")?;
        let token = self.injected(function.outer, token.default, &["Depends"])?;
        let header = self.chosen(function.outer, token)?;
        let settings = self.injected(function.outer, settings.default, &["Depends"])?;

        let h = self.step(
            header,
            "try:\n    H_word, H_token = H_key.split(\" \")\nexcept H_value:\n    raise H_http(status_code=H_s1, detail=H_d1)\nif H_word != H_settings.H_prefix:\n    raise H_http(status_code=H_s2, detail=H_d2)\nreturn H_token",
        )?;
        h.parameters(&["H_key", "H_settings"])?;
        h.external("H_value", &["builtins.ValueError"])?;
        http_exception(&h, "H_http")?;
        let (scheme, inner) = self.header_and_settings(header)?;
        if !scheme.auto_error || self.index.functions[header].asynchronous {
            return no("a missing header passes the required login");
        }

        // The settings every step asks for are one function.
        let provider = self.function_cached(function.outer, settings)?;
        let header_scope = self.index.functions[header].outer;
        if self.function_cached(header_scope, inner)? != provider {
            return no("the steps ask for different settings");
        }
        let settings = self.settings(provider, step.text("H_secret")?, h.text("H_prefix")?)?;

        let Value::Function(read) = step.value("H_read")? else {
            return no("the token is not read by a function of the project");
        };
        if !self.index.functions[read].decorators.is_empty() {
            return no("the token reader is decorated");
        }
        let claim = self.decoding(read)?;
        let method = self
            .index
            .method(repository, step.text("H_method")?)
            .filter(|_| {
                !self
                    .index
                    .overridden(repository, step.text("H_method").unwrap_or(""))
            })
            .ok_or("the repository has no such method")?;
        if !self.index.functions[method].decorators.is_empty() {
            return no("the repository method is decorated");
        }
        let (query, model, missing) = self.loading(method, step.text("H_keyword")?)?;
        if step.value("H_missing")? != Value::Class(missing) {
            return no("the not-found error caught is another one");
        }
        Ok(Login {
            settings,
            header: scheme.header,
            missing: scheme.missing,
            malformed: h.refusal("H_s1", "H_d1")?,
            other_prefix: h.refusal("H_s2", "H_d2")?,
            bad_token: step.refusal("H_s1", "H_d1")?,
            no_user: step.refusal("H_s2", "H_d2")?,
            claim,
            query,
            model,
            required: true,
        })
    }

    fn function_cached(&self, scope: usize, node: Node<'a>) -> Read<usize> {
        match self.index.eval(scope, node, 1) {
            Value::Function(f) => Ok(f),
            _ => no("the settings dependency is not a function of the project"),
        }
    }

    /// `if token: return await required(...)`, `return None`.
    fn optional(&self, f: usize) -> Read<Login> {
        let step = self.step(
            f,
            "if H_token:\n    return await H_call(H_repo, H_token, H_settings)\nreturn None",
        )?;
        step.parameters(&["H_repo", "H_token", "H_settings"])?;
        let function = &self.index.functions[f];
        if !function.asynchronous || !function.decorators.is_empty() {
            return no("the optional login is not read");
        }
        let Value::Function(of) = step.value("H_call")? else {
            return no("the optional login calls something else");
        };
        let mut login = self.required(of)?;
        let [repo, token, settings] = &function.parameters[..] else {
            return no("the optional login takes other inputs");
        };
        let repository = database::provided(self.index, function.outer, repo.default);
        let inner = &self.index.functions[of];
        if repository.is_none()
            || repository
                != database::provided(self.index, inner.outer, inner.parameters[0].default)
        {
            return no("the optional login takes another repository");
        }
        let settings = self.injected(function.outer, settings.default, &["Depends"])?;
        if self.function_cached(function.outer, settings)? != login.settings.function {
            return no("the steps ask for different settings");
        }
        let token = self.injected(function.outer, token.default, &["Depends"])?;
        let header = self.chosen(function.outer, token)?;
        let h = self.step(
            header,
            "if H_key:\n    return H_next(H_key, H_settings)\nreturn \"\"",
        )?;
        h.parameters(&["H_key", "H_settings"])?;
        let (scheme, inner_settings) = self.header_and_settings(header)?;
        if self.index.functions[header].asynchronous {
            return no("the optional header step is not read");
        }
        let header_scope = self.index.functions[header].outer;
        if self.function_cached(header_scope, inner_settings)? != login.settings.function {
            return no("the steps ask for different settings");
        }
        // The header it goes on to must be the one of the required login.
        let Value::Function(next) = h.value("H_next")? else {
            return no("the optional header step calls something else");
        };
        let required = &self.index.functions[of];
        let token = self.injected(required.outer, required.parameters[1].default, &["Depends"])?;
        if self.chosen(required.outer, token)? != next
            || scheme.auto_error
            || scheme.header != login.header
            || scheme.missing != login.missing
        {
            return no("optional and required login read different headers");
        }
        login.required = false;
        Ok(login)
    }

    fn login(&self, scope: usize, node: Node<'a>) -> Read<Login> {
        let f = self.chosen(scope, node)?;
        self.optional(f).or_else(|_| self.required(f))
    }
}

impl Step<'_, '_> {
    /// `str(...)` must be the builtin.
    fn external_str(&self) -> Read<()> {
        let index = self.reader.index;
        match index.lookup(index.functions[self.f].scope, "str", 1) {
            Value::External(d) if d == "builtins.str" => Ok(()),
            _ => no("str is not the builtin"),
        }
    }
}

fn bare_call(decorator: Node<'_>) -> Node<'_> {
    let node = bare(decorator);
    match node.child_by_field_name("function") {
        Some(f) if node.kind() == "call" => f,
        _ => node,
    }
}

fn http_exception(step: &Step<'_, '_>, hole: &str) -> Read<()> {
    step.external(
        hole,
        &["fastapi.HTTPException", "fastapi.exceptions.HTTPException"],
    )
}

/// The version a project pins, from its lock or requirements.
fn pinned(project: &Project, package: &str) -> Option<String> {
    let mut found = Vec::new();
    for file in &project.files {
        let name = file.path.rsplit('/').next().unwrap_or("");
        let mut lines = file.text.lines();
        if name == "poetry.lock" {
            while let Some(line) = lines.next() {
                if line.to_ascii_lowercase() == format!("name = \"{package}\"")
                    && let Some(v) = lines.next().and_then(|l| l.strip_prefix("version = "))
                {
                    found.push(v.trim_matches('"').to_owned());
                }
            }
        } else if name.starts_with("requirements") {
            for line in lines {
                if let Some((n, v)) = line.trim().split_once("==")
                    && n.split('[')
                        .next()
                        .unwrap_or(n)
                        .eq_ignore_ascii_case(package)
                {
                    found.push(v.trim().to_owned());
                }
            }
        }
    }
    found.dedup();
    match &found[..] {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// What the dependency `node` checks, or why it is not certain.
pub(super) fn read<'a>(
    project: &Project,
    index: &Index<'a>,
    database: &Database,
    scope: usize,
    node: Node<'a>,
) -> Read<Login> {
    let jwt = pinned(project, "pyjwt").ok_or("PyJWT is not pinned")?;
    let fastapi = pinned(project, "fastapi").ok_or("fastapi is not pinned")?;
    // Later versions answer 401 where these answer 403.
    let old = fastapi
        .strip_prefix("0.")
        .and_then(|v| v.split('.').next()?.parse::<u32>().ok())
        .is_some_and(|minor| minor < 100);
    if !jwt.starts_with("2.") || !old {
        return no("the pinned PyJWT or fastapi version is not one whose rules are known");
    }
    database.address.as_ref().map_err(Clone::clone)?;
    Reader { index, database }.login(scope, node)
}

impl Login {
    /// The constant `LOGIN` of `py_login.rs`.
    pub(super) fn constant(&self) -> String {
        let s = &self.settings;
        let selector = match &s.selector {
            Some((name, default)) => format!("Some(({name:?}, {default:?}))"),
            None => "None".into(),
        };
        let sources: String = s
            .sources
            .iter()
            .map(|s| {
                format!(
                    "Source {{ when: {:?}, secret: {:?}, prefix: {:?}, prefix_default: {:?} }}, ",
                    s.when, s.secret, s.prefix, s.prefix_default
                )
            })
            .collect();
        format!(
            "\npub const LOGIN: Rules = Rules {{\n    selector: {selector},\n    sources: &[{sources}],\n    header: {:?},\n    missing: {:?},\n    malformed: {:?},\n    other_prefix: {:?},\n    bad_token: {:?},\n    no_user: {:?},\n    claim: {:?},\n    query: {:?},\n}};\n",
            self.header,
            (self.missing.0, self.missing.1.as_str()),
            (self.malformed.0, self.malformed.1.as_str()),
            (self.other_prefix.0, self.other_prefix.1.as_str()),
            (self.bad_token.0, self.bad_token.1.as_str()),
            (self.no_user.0, self.no_user.1.as_str()),
            self.claim,
            self.query,
        )
    }
}

/// A handler that answers the user with a new token: the constructed code.
pub(super) struct Answer {
    pub login: Login,
    body: String,
}

impl Answer {
    pub(super) fn code(&self) -> String {
        format!(
            "    let mut session = match crate::py_db::session({{address}}).await {{\n        Ok(session) => session,\n        Err(answer) => return answer,\n    }};\n{}",
            self.body
        )
    }
}

/// `user: User = Depends(login)`, `settings = Depends(get_settings)`, a token
/// from `create(user, key)`, and the response of the user's fields with it.
pub(super) fn current_user<'a>(
    project: &Project,
    index: &Index<'a>,
    database: &Database,
    f: usize,
    model: Option<(usize, Node<'a>)>,
) -> Read<Answer> {
    let function = &index.functions[f];
    let reader = Reader { index, database };
    let [user, settings] = &function.parameters[..] else {
        return no("the handler takes other inputs");
    };
    let node = reader.injected(function.outer, user.default, &["Depends"])?;
    let login = read(project, index, database, function.outer, node)?;
    if !login.required {
        return no("the handler needs a user and the login is optional");
    }
    let node = reader.injected(function.outer, settings.default, &["Depends"])?;
    if reader.function_cached(function.outer, node)? != login.settings.function {
        return no("the handler asks for other settings");
    }
    let source = index.text(function.module);
    let statements: Vec<Node<'a>> = children(function.body)
        .into_iter()
        .filter(|c| c.kind() != "comment")
        .collect();
    let [make, back] = statements[..] else {
        return no("the handler does more than a token and an answer");
    };
    // The answer: `return Response(key=Inner(a=user.a, ..., t=token))`.
    let call_of = |node: Node<'a>| -> Read<(usize, BTreeMap<&'a str, Node<'a>>)> {
        let node = bare(node);
        let called = node
            .child_by_field_name("function")
            .ok_or("the answer is not read")?;
        let Value::Class(class) = index.eval(function.scope, called, 1) else {
            return no("the answer is no model of the project");
        };
        let (plain, named) = arguments(node, source);
        if !plain.is_empty() {
            return no("the answer is not read");
        }
        Ok((class, named))
    };
    let returned = children(back);
    let ("return_statement", [value]) = (back.kind(), &returned[..]) else {
        return no("the handler does not return the answer");
    };
    let (outer, mut outer_args) = call_of(*value)?;
    let (Some((key, inner)), true) = (outer_args.pop_first(), outer_args.is_empty()) else {
        return no("the answer is not one object");
    };
    let (inner, fields) = call_of(inner)?;
    if model.is_some_and(|(scope, m)| index.eval(scope, m, 1) != Value::Class(outer)) {
        return no("it returns another type than its response_model");
    }

    // `token = jwt.create(user, str(settings.secret.get_secret_value()))`.
    let shape = "H_token = H_jwt.H_create(H_user, str(H_settings.H_secret.get_secret_value()))";
    let mut holder = None;
    let text = &source[make.byte_range()];
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .map_err(|e| e.to_string())?;
    if let (Some(tree), Some(pattern)) = (parser.parse(text, None), parser.parse(shape, None)) {
        let mut holes = Holes::new();
        if let (Some(a), Some(b)) = (
            pattern.root_node().named_child(0),
            tree.root_node().named_child(0),
        ) && same(a, shape, b, text, &mut holes)
        {
            let at = |n: &str| holes.get(n).map(|h| &text[h.byte_range()]);
            holder = Some((
                at("H_token"),
                at("H_user"),
                at("H_settings"),
                at("H_secret"),
            ));
        }
    }
    let Some((Some(token), Some(who), Some(config), Some(secret))) = holder else {
        return no("the token is not made in a form that is read");
    };
    if who != user.name || config != settings.name || secret != login.settings.secret_field {
        return no("the token is made for something else");
    }
    // The node of `jwt.create` in the file.
    let create = make
        .named_child(0)
        .and_then(|a| a.child_by_field_name("right"))
        .and_then(|c| c.child_by_field_name("function"))
        .ok_or("the token is not read")?;
    let create = reader.function(function.scope, create)?;
    let (claim, attribute, subject, seconds) = reader.encoding(create)?;
    if claim != login.claim {
        return no("the token made names the user by another claim");
    }

    let (mut wanted, mut reads, mut parts) = (Vec::new(), String::new(), Vec::new());
    let mut all = BTreeMap::new();
    for c in index.lineage(inner) {
        for (name, annotation, _) in &index.classes[c].fields {
            let annotation = annotation.ok_or("a field of the answer has no type")?;
            all.entry(*name)
                .or_insert_with(|| index.source(index.classes[c].outer, annotation));
        }
    }
    if all.keys().ne(fields.keys()) {
        return no("the answer does not give every field");
    }
    // pydantic writes the fields in the order the classes declare them, those
    // of a base first.
    let mut order: Vec<&str> = Vec::new();
    for class in index.lineage(inner).iter().rev() {
        for field in &index.classes[*class].fields {
            if let Some((name, _)) = fields.get_key_value(field.0)
                && !order.contains(name)
            {
                order.push(name);
            }
        }
    }
    if order.len() != fields.len() {
        return no("the order of the answer's fields is not known");
    }
    let mut declared = String::new();
    for (at, name) in order.iter().enumerate() {
        let given = fields[name];
        let ty = all[name];
        wanted.push((*name, ty));
        let written = &source[given.byte_range()];
        if written == token && ty == "str" {
            declared.push_str(&format!(
                "        #[serde(rename = {name:?})]\n        f{at}: String,\n"
            ));
            parts.push(format!("f{at}: token"));
            continue;
        }
        let column = written
            .strip_prefix(&format!("{who}."))
            .filter(|c| c.chars().all(char::is_alphanumeric) && !c.is_empty())
            .ok_or("a field of the answer is not a field of the user")?;
        let rust = match ty {
            "str" => "String",
            "Optional[str]" => "Option<String>",
            _ => return no("a field of the answer is not text"),
        };
        reader.plain_model(login.model, &[(column, ty)])?;
        reads.push_str(&format!(
            "    let v{at}: {rust} = match crate::py_db::named(&row, {column:?}) {{\n        Ok(value) => value,\n        Err(stop) => return stop.0,\n    }};\n"
        ));
        declared.push_str(&format!(
            "        #[serde(rename = {name:?})]\n        f{at}: {rust},\n"
        ));
        parts.push(format!("f{at}: v{at}"));
    }
    reader.plain_model(inner, &wanted)?;
    let wrap = index
        .lineage(outer)
        .iter()
        .find_map(|c| index.classes[*c].fields.iter().find(|f| f.0 == key));
    let typed = wrap
        .and_then(|w| w.1)
        .is_some_and(|a| index.eval(index.classes[outer].outer, a, 1) == Value::Class(inner));
    let fields_of_outer: usize = index
        .lineage(outer)
        .iter()
        .map(|c| index.classes[*c].fields.len())
        .sum();
    if !typed || fields_of_outer != 1 {
        return no("the answer model holds something else");
    }
    reader.plain_model(outer, &[])?;
    reader.plain_model(login.model, &[(attribute.as_str(), "str")])?;
    let body = format!(
        "    let row = match crate::py_login::user(&crate::py_login::LOGIN, &mut session, &request.headers, true).await {{\n        Ok(Some(row)) => row,\n        Ok(None) => return crate::conv_py::closed(\"no user\"),\n        Err(answer) => return answer,\n    }};\n    let name: String = match crate::py_db::named(&row, {attribute:?}) {{\n        Ok(value) => value,\n        Err(stop) => return stop.0,\n    }};\n    let token = crate::py_login::token(&crate::py_login::LOGIN, {claim:?}, &name, {subject:?}, {seconds});\n{reads}    #[derive(serde::Serialize)]\n    struct Inner {{\n{declared}    }}\n    #[derive(serde::Serialize)]\n    struct Outer {{\n        #[serde(rename = {key:?})]\n        inner: Inner,\n    }}\n    reply(200, &Outer {{ inner: Inner {{ {} }} }})",
        parts.join(", ")
    );
    Ok(Answer { login, body })
}

impl<'a> Reader<'_, 'a> {
    /// `create(user, key)`: the claim, the user's attribute in it, the subject
    /// and the life of the token in seconds.
    fn encoding(&self, f: usize) -> Read<(String, String, String, i64)> {
        let outer = self.step(
            f,
            "return H_make(jwt_content=H_model(H_claim=H_user.H_attr).dict(), secret_key=H_key, expires_delta=H_delta(minutes=H_minutes))",
        )?;
        outer.parameters(&["H_user", "H_key"])?;
        outer.external("H_delta", &["datetime.timedelta"])?;
        let make = self.function(self.index.functions[f].scope, outer.hole("H_make")?)?;
        let inner = self.step(
            make,
            "H_copy = H_content.copy()\nH_expire = H_datetime.utcnow() + H_delta\nH_copy.update(H_meta(exp=H_expire, sub=H_subject).dict())\nreturn H_jwt.encode(H_copy, H_key, algorithm=H_algorithm)",
        )?;
        let names: Vec<&str> = self.index.functions[make]
            .parameters
            .iter()
            .map(|p| p.name)
            .collect();
        if names != ["jwt_content", "secret_key", "expires_delta"]
            || inner.text("H_content")? != names[0]
            || inner.text("H_key")? != names[1]
            || inner.text("H_delta")? != names[2]
        {
            return no("the token is not made from what is given");
        }
        inner.external("H_datetime", &["datetime.datetime"])?;
        inner.external("H_jwt", &["jwt"])?;
        if inner.string("H_algorithm")? != "HS256" {
            return no("the token is signed another way");
        }
        let (Value::Class(payload), Value::Class(meta)) =
            (outer.value("H_model")?, inner.value("H_meta")?)
        else {
            return no("a model of the token is not known");
        };
        let claim = outer.text("H_claim")?;
        self.plain_model(payload, &[(claim, "str")])?;
        self.plain_model(meta, &[("exp", "datetime"), ("sub", "str")])?;
        let count = |c: usize| {
            self.index
                .lineage(c)
                .iter()
                .map(|c| self.index.classes[*c].fields.len())
                .sum::<usize>()
        };
        if count(payload) != 1 || count(meta) != 2 || claim == "exp" || claim == "sub" {
            return no("the token holds other claims");
        }
        let scope = self.index.functions[f].scope;
        let (at, minutes) = self
            .index
            .constant(scope, outer.hole("H_minutes")?)
            .unwrap_or((scope, outer.hole("H_minutes")?));
        let minutes = self
            .index
            .source(at, minutes)
            .split('*')
            .try_fold(1_i64, |all, n| all.checked_mul(n.trim().parse().ok()?))
            .filter(|m| (1..=60 * 24 * 366).contains(m))
            .ok_or("the life of the token is not a number")?;
        Ok((
            claim.to_owned(),
            outer.text("H_attr")?.to_owned(),
            inner.string("H_subject")?,
            minutes * 60,
        ))
    }
}
