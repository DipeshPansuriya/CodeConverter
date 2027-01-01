//! Function bodies by exact rules. A construct is converted only when Rust
//! does the same as Python for every input of its declared types; anything
//! else refuses the whole function, with the reason.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::index::{Index, Value, arguments, bare, children};
use super::rustgen::database::{self, Database, Shape};
use super::rustgen::models::{Models, Ty, is_call_to, number, string_literal};
use crate::rustgen::ident;

/// A converted function.
#[derive(Clone)]
pub(super) struct Translated {
    pub params: Vec<(String, Ty)>,
    pub returns: Ty,
    pub body: String,
    /// `async def`: called with `await` only.
    pub asynchronous: bool,
    /// Takes the request's database connection as its first parameter.
    pub session: bool,
}

type Scoped = BTreeMap<String, Ty>;

pub(super) struct Rules<'r, 'm, 'a> {
    pub models: &'r Models<'m, 'a>,
    /// The Rust module of each function of the project.
    pub paths: &'r BTreeMap<usize, String>,
    pub done: BTreeMap<usize, Result<Translated, String>>,
    /// The handler of the exceptions is one that is reproduced.
    pub http_errors: bool,
    pub database: &'r Database,
}

/// What an expression is: `None` is written as `None` and has no type yet.
struct Expr {
    code: String,
    ty: Option<Ty>,
}

fn typed(code: impl Into<String>, ty: Ty) -> Expr {
    Expr {
        code: code.into(),
        ty: Some(ty),
    }
}

/// `value` where a value of `want` stands.
fn as_type(value: Expr, want: &Ty) -> Result<String, String> {
    match (&value.ty, want) {
        (Some(ty), want) if ty == want => Ok(value.code),
        (None, Ty::Optional(_)) => Ok("None".into()),
        (Some(ty), Ty::Optional(of)) if **of == *ty => Ok(format!("Some({})", value.code)),
        _ => Err("a value of another type than the one declared".into()),
    }
}

/// The status of `201` or `HTTP_201_CREATED`.
pub(super) fn status_code(written: &str) -> Option<u16> {
    let last = written.rsplit('.').next()?;
    let digits = last
        .strip_prefix("HTTP_")
        .map_or(last, |rest| rest.split('_').next().unwrap_or(""));
    digits.parse().ok().filter(|n| (100..600).contains(n))
}

fn same_type(all: &[Expr]) -> Option<Ty> {
    let first = all.first()?.ty.clone()?;
    all.iter()
        .all(|e| e.ty.as_ref() == Some(&first))
        .then_some(first)
}

struct Body<'t> {
    function: usize,
    scope: usize,
    names: Scoped,
    returns: Option<Ty>,
    seen: &'t mut BTreeSet<usize>,
    /// The repository of a method, and its `self`.
    class: Option<(usize, &'t str)>,
    /// Parameters that are repositories handed in by a dependency.
    repos: BTreeMap<String, usize>,
    /// Names that hold what a query gave.
    rows: BTreeMap<String, Shape>,
    session: bool,
}

impl<'m, 'a> Rules<'_, 'm, 'a> {
    pub fn function(&mut self, f: usize) -> Result<Translated, String> {
        let mut seen = BTreeSet::new();
        self.translate(f, &mut seen)
    }

    fn translate(&mut self, f: usize, seen: &mut BTreeSet<usize>) -> Result<Translated, String> {
        if let Some(done) = self.done.get(&f) {
            return done.clone();
        }
        if !seen.insert(f) {
            return Err("it calls itself".into());
        }
        let made = self.read(f, seen);
        seen.remove(&f);
        self.done.insert(f, made.clone());
        made
    }

    fn read(&mut self, f: usize, seen: &mut BTreeSet<usize>) -> Result<Translated, String> {
        let index: &'m Index<'a> = self.models.index;
        let function = &index.functions[f];
        let mut class = None;
        let mut given = &function.parameters[..];
        if let Some(of) = function.class {
            let repository = database::repository(index, of, 0).is_some()
                && function.asynchronous
                && function.decorators.is_empty();
            let Some((me, rest)) = given.split_first().filter(|_| repository) else {
                return Err("methods are converted only for repositories".into());
            };
            class = Some((of, me.name));
            given = rest;
        }
        let mut repos = BTreeMap::new();
        let mut names = Scoped::new();
        let mut params = Vec::new();
        for p in given {
            if function.asynchronous
                && function.class.is_none()
                && let Some(of) = database::provided(index, function.outer, p.default)
            {
                repos.insert(p.name.to_owned(), of);
                continue;
            }
            let annotation = p.annotation.ok_or("a parameter without a type")?;
            let ty = self.declared(function.outer, annotation)?;
            names.insert(p.name.to_owned(), ty.clone());
            params.push((p.name.to_owned(), ty));
        }
        let returns = match function.returns {
            Some(node) if bare(node).kind() != "none" => Some(self.declared(function.outer, node)?),
            _ => None,
        };
        let mut body = Body {
            function: f,
            scope: function.scope,
            names,
            returns,
            seen,
            session: class.is_some() || !repos.is_empty(),
            class,
            repos,
            rows: BTreeMap::new(),
        };
        let statements = children(function.body);
        let (code, ends) = self.block(&mut body, &statements, "    ")?;
        if !ends {
            return Err("a path ends without `return`, so it returns None".into());
        }
        let returns = body.returns.ok_or("what it returns is not certain")?;
        Ok(Translated {
            params,
            returns,
            body: code,
            asynchronous: function.asynchronous,
            session: body.session,
        })
    }

    /// An annotation as a type a function can hold.
    fn declared(&mut self, scope: usize, node: Node<'a>) -> Result<Ty, String> {
        let index: &'m Index<'a> = self.models.index;
        let written: String = index.source(scope, node).chars().take(60).collect();
        let mut probe = Models::new_empty(index, self.models.two);
        let ty = probe.ty(scope, node, &[])?;
        // The models were all read at the start: the same class, the same type.
        let known = self.models.written(&ty) && self.models.unsure(&ty, false).is_none();
        known
            .then_some(ty)
            .ok_or_else(|| format!("the type {written} is not certain"))
    }

    fn block(
        &mut self,
        body: &mut Body<'_>,
        statements: &[Node<'a>],
        pad: &str,
    ) -> Result<(String, bool), String> {
        let index: &'m Index<'a> = self.models.index;
        let mut out = String::new();
        let mut ends = false;
        for (at, statement) in statements.iter().enumerate() {
            let statement = *statement;
            if ends {
                return Err("code after `return` or `raise`".into());
            }
            match statement.kind() {
                "pass_statement" => {}
                "expression_statement" => {
                    let inner = children(statement);
                    let [inner] = inner[..] else {
                        return Err("a statement that is not converted".into());
                    };
                    match inner.kind() {
                        "string" if at == 0 => {}
                        "assignment" => out.push_str(&self.assign(body, inner, pad)?),
                        _ => return Err("a statement whose effect is not converted".into()),
                    }
                }
                "return_statement" => {
                    let Some(value) = children(statement).first().copied() else {
                        return Err("`return` without a value".into());
                    };
                    if let Some(want) = body.returns.clone() {
                        let code = self.expr_as(body, value, &want)?;
                        out.push_str(&format!("{pad}return Ok({code});\n"));
                        ends = true;
                        continue;
                    }
                    let value = self.expr(body, value)?;
                    let want = match (&body.returns, &value.ty) {
                        (Some(want), _) => want.clone(),
                        (None, Some(ty)) => ty.clone(),
                        (None, None) => return Err("it returns None".into()),
                    };
                    let code = as_type(value, &want)?;
                    body.returns = Some(want);
                    out.push_str(&format!("{pad}return Ok({code});\n"));
                    ends = true;
                }
                "raise_statement" => {
                    out.push_str(&self.raise(body, statement, pad)?);
                    ends = true;
                }
                "if_statement" => {
                    let (code, done) = self.branch(body, statement, pad)?;
                    out.push_str(&code);
                    ends = done;
                }
                other => {
                    let line = statement.start_position().row + 1;
                    let _ = index;
                    return Err(format!("`{other}` on line {line} is not converted"));
                }
            }
        }
        Ok((out, ends))
    }

    fn assign(&mut self, body: &mut Body<'_>, node: Node<'a>, pad: &str) -> Result<String, String> {
        let index: &'m Index<'a> = self.models.index;
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return Err("an assignment without a value".into());
        };
        if left.kind() != "identifier" || node.child_by_field_name("type").is_some() {
            return Err("an assignment that is not to a plain name".into());
        }
        let name = index.source(body.scope, left).to_owned();
        if let Some((shape, code)) = self.queried(body, right)? {
            if body.names.contains_key(&name) || body.rows.contains_key(&name) {
                return Err(format!("{name} is set twice"));
            }
            body.rows.insert(name.clone(), shape);
            return Ok(format!("{pad}let {} = {code};\n", ident(&name)));
        }
        if body.rows.contains_key(&name) {
            return Err(format!("{name} changes its type"));
        }
        let value = self.expr(body, right)?;
        let ty = value.ty.clone().ok_or("a name set to None")?;
        if body.names.get(&name).is_some_and(|held| *held != ty) {
            return Err(format!("{name} changes its type"));
        }
        let new = body.names.insert(name.clone(), ty).is_none();
        let word = if new { "let mut " } else { "" };
        Ok(format!("{pad}{word}{} = {};\n", ident(&name), value.code))
    }

    fn branch(
        &mut self,
        body: &mut Body<'_>,
        node: Node<'a>,
        pad: &str,
    ) -> Result<(String, bool), String> {
        let mut arms = vec![(
            node.child_by_field_name("condition"),
            node.child_by_field_name("consequence"),
        )];
        let mut last = None;
        for clause in node.children_by_field_name("alternative", &mut node.walk()) {
            if clause.kind() == "elif_clause" {
                arms.push((
                    clause.child_by_field_name("condition"),
                    clause.child_by_field_name("consequence"),
                ));
            } else {
                last = clause.child_by_field_name("body");
            }
        }
        let inner = format!("{pad}    ");
        let (mut out, mut all_end) = (String::new(), true);
        for (i, (condition, consequence)) in arms.into_iter().enumerate() {
            let (Some(condition), Some(consequence)) = (condition, consequence) else {
                return Err("an `if` that could not be read".into());
            };
            let condition = self.condition(body, condition)?;
            let (before, rows) = (body.names.clone(), body.rows.clone());
            let (code, ends) = self.block(body, &children(consequence), &inner)?;
            // A name first set in a branch is not visible after it in Rust.
            (body.names, body.rows) = (before, rows);
            all_end &= ends;
            let word = if i == 0 { "if" } else { " else if" };
            out.push_str(&format!(
                "{}{word} {condition} {{\n{code}{pad}}}",
                if i == 0 { pad } else { "" }
            ));
        }
        match last {
            Some(block) => {
                let (before, rows) = (body.names.clone(), body.rows.clone());
                let (code, ends) = self.block(body, &children(block), &inner)?;
                (body.names, body.rows) = (before, rows);
                all_end &= ends;
                out.push_str(&format!(" else {{\n{code}{pad}}}"));
            }
            None => all_end = false,
        }
        out.push('\n');
        Ok((out, all_end))
    }

    /// Only a `bool` stands as a condition: the truth of other values differs.
    fn condition(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Result<String, String> {
        // A record has at least one column, so a row is true and None is not.
        let index: &'m Index<'a> = self.models.index;
        let plain = bare(node);
        let (negated, of) = match plain.child_by_field_name("argument") {
            Some(of) if plain.kind() == "not_operator" => ("!", bare(of)),
            _ => ("", plain),
        };
        let written = index.source(body.scope, of);
        if of.kind() == "identifier" && body.rows.get(written) == Some(&Shape::One) {
            return Ok(format!("{negated}{}.is_some()", ident(written)));
        }
        let value = self.expr(body, node)?;
        match value.ty {
            Some(Ty::Bool) => Ok(value.code),
            _ => Err("the truth of a value that is no bool is not converted".into()),
        }
    }

    fn raise(&mut self, body: &mut Body<'_>, node: Node<'a>, pad: &str) -> Result<String, String> {
        let index: &'m Index<'a> = self.models.index;
        let refused = || "a `raise` that is not converted".to_owned();
        let parts = children(node);
        let [call] = parts[..] else {
            return Err(refused());
        };
        if !is_call_to(index, body.scope, call, "HTTPException") {
            return Err(refused());
        }
        let function = call.child_by_field_name("function").ok_or_else(refused)?;
        let installed = matches!(index.eval(body.scope, function, 1),
            Value::External(d) | Value::Made(d)
                if d.starts_with("fastapi") || d.starts_with("starlette"));
        if !installed {
            return Err(refused());
        }
        if !self.http_errors {
            return Err("the handler of HTTPException is not converted".into());
        }
        let module = index.scopes[body.scope].module;
        let (plain, named) = arguments(call, index.text(module));
        if named.keys().any(|k| !["status_code", "detail"].contains(k)) || plain.len() > 2 {
            return Err(refused());
        }
        let status = plain
            .first()
            .or_else(|| named.get("status_code"))
            .and_then(|n| status_code(index.source(body.scope, *n)))
            .ok_or_else(refused)?;
        let detail = plain
            .get(1)
            .or_else(|| named.get("detail"))
            .ok_or_else(refused)?;
        let detail = self.expr(body, *detail)?;
        if !matches!(detail.ty, Some(Ty::Str)) {
            return Err(refused());
        }
        Ok(format!(
            "{pad}return Err(crate::conv_py::Stop(crate::conv_routes::http_error({status}, {})));\n",
            detail.code
        ))
    }

    fn expr(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Result<Expr, String> {
        let index: &'m Index<'a> = self.models.index;
        let node = if node.kind() == "parenthesized_expression" {
            bare(node)
        } else {
            node
        };
        let text = index.source(body.scope, node);
        let shown: String = text.chars().take(40).collect();
        let refused = || format!("`{}` is not converted", shown.replace('\n', " "));
        match node.kind() {
            "await" => {
                let call = *children(node).first().ok_or_else(refused)?;
                self.call(body, call, true)
            }
            "string" => {
                let value = string_literal(text).ok_or_else(refused)?;
                Ok(typed(format!("String::from({value:?})"), Ty::Str))
            }
            "integer" => {
                let value = number(text).ok_or_else(refused)?;
                Ok(typed(format!("{value}i64"), Ty::Int))
            }
            "true" => Ok(typed("true", Ty::Bool)),
            "false" => Ok(typed("false", Ty::Bool)),
            "none" => Ok(Expr {
                code: "None".into(),
                ty: None,
            }),
            "identifier" => match body.names.get(text) {
                Some(Ty::Param(_)) => Err(refused()),
                Some(ty) => Ok(typed(format!("{}.clone()", ident(text)), ty.clone())),
                None => self.constant(body, node).ok_or_else(refused),
            },
            "attribute" => self.attribute(body, node).ok_or_else(refused),
            "not_operator" => {
                let of = node.child_by_field_name("argument").ok_or_else(refused)?;
                let of = self.condition(body, of)?;
                Ok(typed(format!("!({of})"), Ty::Bool))
            }
            "boolean_operator" => {
                let left = node.child_by_field_name("left").ok_or_else(refused)?;
                let right = node.child_by_field_name("right").ok_or_else(refused)?;
                let op = node.child_by_field_name("operator").ok_or_else(refused)?;
                let op = match index.source(body.scope, op) {
                    "and" => "&&",
                    _ => "||",
                };
                let left = self.condition(body, left)?;
                let right = self.condition(body, right)?;
                Ok(typed(format!("({left} {op} {right})"), Ty::Bool))
            }
            "list" => {
                let mut items = Vec::new();
                for item in children(node) {
                    items.push(self.expr(body, item)?);
                }
                let of = same_type(&items).ok_or_else(refused)?;
                let items: Vec<String> = items.into_iter().map(|e| e.code).collect();
                Ok(typed(
                    format!("vec![{}]", items.join(", ")),
                    Ty::List(Box::new(of)),
                ))
            }
            // One type of value: the order of the keys means nothing in JSON.
            "dictionary" => {
                let (mut keys, mut values) = (BTreeSet::new(), Vec::new());
                let mut pairs = Vec::new();
                for pair in children(node) {
                    let key = pair.child_by_field_name("key").ok_or_else(refused)?;
                    let key = string_literal(index.source(body.scope, key)).ok_or_else(refused)?;
                    let value = pair.child_by_field_name("value").ok_or_else(refused)?;
                    let value = self.expr(body, value)?;
                    if !keys.insert(key.clone()) {
                        return Err(refused());
                    }
                    pairs.push(format!("(String::from({key:?}), {})", value.code));
                    values.push(value);
                }
                let of = same_type(&values).ok_or_else(refused)?;
                Ok(typed(
                    format!("std::collections::BTreeMap::from([{}])", pairs.join(", ")),
                    Ty::Dict(Box::new(of)),
                ))
            }
            "comparison_operator" => self.compare(body, node).and_then(|e| e.ok_or_else(refused)),
            "binary_operator" => self.binary(body, node).and_then(|e| e.ok_or_else(refused)),
            "call" => self.call(body, node, false),
            _ => Err(refused()),
        }
    }

    fn constant(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Option<Expr> {
        let index: &'m Index<'a> = self.models.index;
        let (at, value) = index.constant(body.scope, node)?;
        let ty = match value.kind() {
            "string" => Ty::Str,
            "integer" => Ty::Int,
            "true" | "false" => Ty::Bool,
            _ => return None,
        };
        let code = self.models.literal(at, value, &ty)?;
        Some(typed(code, ty))
    }

    fn attribute(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Option<Expr> {
        let index: &'m Index<'a> = self.models.index;
        let object = node.child_by_field_name("object")?;
        let name = index.source(body.scope, node.child_by_field_name("attribute")?);
        let held = body.names.get(index.source(body.scope, object));
        if let Some(Ty::Model(class, _)) = held {
            let model = self.models.found.get(class)?;
            let field = model.fields.iter().find(|f| f.name == name)?;
            let plain =
                !matches!(field.ty, Ty::Param(_)) && model.params.is_empty() && !model.utc_z;
            let code = format!(
                "{}.{}.clone()",
                ident(index.source(body.scope, object)),
                ident(name)
            );
            return plain.then(|| typed(code, field.ty.clone()));
        }
        self.constant(body, node)
    }

    fn compare(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Result<Option<Expr>, String> {
        let index: &'m Index<'a> = self.models.index;
        let parts = children(node);
        let [left, right] = parts[..] else {
            return Ok(None);
        };
        let between = &index.source(body.scope, node)
            [left.end_byte() - node.start_byte()..right.start_byte() - node.start_byte()];
        let op = between.split_whitespace().collect::<Vec<_>>().join(" ");
        let left = self.expr(body, left)?;
        let right = self.expr(body, right)?;
        let code = match (op.as_str(), &left.ty, &right.ty) {
            ("is", Some(Ty::Optional(_)), None) => format!("{}.is_none()", left.code),
            ("is not", Some(Ty::Optional(_)), None) => format!("{}.is_some()", left.code),
            ("==" | "!=", Some(a), Some(b))
                if a == b && matches!(a, Ty::Str | Ty::Int | Ty::Bool) =>
            {
                format!("({} {op} {})", left.code, right.code)
            }
            ("<" | "<=" | ">" | ">=", Some(Ty::Int), Some(Ty::Int))
            | ("<" | "<=" | ">" | ">=", Some(Ty::Str), Some(Ty::Str)) => {
                format!("({} {op} {})", left.code, right.code)
            }
            ("in" | "not in", Some(Ty::Str), Some(Ty::Str)) => {
                let not = if op == "in" { "" } else { "!" };
                format!("{not}({}).contains(({}).as_str())", right.code, left.code)
            }
            _ => return Ok(None),
        };
        Ok(Some(typed(code, Ty::Bool)))
    }

    /// Python integers have no limit: past `i64` the request is answered 501.
    fn binary(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Result<Option<Expr>, String> {
        let index: &'m Index<'a> = self.models.index;
        let (Some(left), Some(right), Some(op)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
            node.child_by_field_name("operator"),
        ) else {
            return Ok(None);
        };
        let op = index.source(body.scope, op);
        let divisor = number(index.source(body.scope, right))
            .and_then(|n| n.parse::<i64>().ok())
            .is_some_and(|n| n > 0);
        let left = self.expr(body, left)?;
        let right = self.expr(body, right)?;
        let (a, b) = (&left.code, &right.code);
        let checked = |method: &str| {
            format!(
                "({a}).{method}({b}).ok_or_else(|| crate::conv_py::Stop::unsupported(\"a number past 64 bits\"))?"
            )
        };
        let made = match (op, &left.ty, &right.ty) {
            ("+", Some(Ty::Str), Some(Ty::Str)) => {
                typed(format!("format!(\"{{}}{{}}\", {a}, {b})"), Ty::Str)
            }
            ("+", Some(Ty::Int), Some(Ty::Int)) => typed(checked("checked_add"), Ty::Int),
            ("-", Some(Ty::Int), Some(Ty::Int)) => typed(checked("checked_sub"), Ty::Int),
            ("*", Some(Ty::Int), Some(Ty::Int)) => typed(checked("checked_mul"), Ty::Int),
            // Python rounds down and takes the sign of the divisor: the same as
            // the Euclidean forms only for a divisor above zero.
            ("//", Some(Ty::Int), Some(Ty::Int)) if divisor => {
                typed(format!("({a}).div_euclid({b})"), Ty::Int)
            }
            ("%", Some(Ty::Int), Some(Ty::Int)) if divisor => {
                typed(format!("({a}).rem_euclid({b})"), Ty::Int)
            }
            _ => return Ok(None),
        };
        Ok(Some(made))
    }

    fn call(&mut self, body: &mut Body<'_>, node: Node<'a>, awaited: bool) -> Result<Expr, String> {
        let index: &'m Index<'a> = self.models.index;
        let function = node.child_by_field_name("function").ok_or("a call")?;
        let written = index.source(body.scope, function);
        let refused = || format!("the call of {written} is not converted");
        let module = index.scopes[body.scope].module;
        let (plain, named) = arguments(node, index.text(module));
        if plain.iter().any(|p| p.kind().ends_with("splat"))
            || children(node.child_by_field_name("arguments").ok_or_else(refused)?)
                .iter()
                .any(|p| p.kind().ends_with("splat"))
        {
            return Err(refused());
        }
        if let Some((class, method)) = self.repository_of(body, function) {
            let called = index
                .lineage(class)
                .into_iter()
                .find_map(|c| {
                    let c = &index.classes[c];
                    (!c.assigned.contains_key(method))
                        .then(|| c.methods.get(method).copied())
                        .flatten()
                })
                .ok_or_else(refused)?;
            if called == body.function {
                return Err("it calls itself".into());
            }
            let made = self
                .translate(called, body.seen)
                .map_err(|why| format!("it calls {written}: {why}"))?;
            // The parameters of a method are given by name.
            if !awaited || !plain.is_empty() || named.len() != made.params.len() {
                return Err(refused());
            }
            let mut given = vec!["session".to_owned()];
            for (name, ty) in &made.params {
                let value = *named.get(name.as_str()).ok_or_else(refused)?;
                given.push(self.expr_as(body, value, ty)?);
            }
            if given[1..].iter().any(|g| g.contains("(session")) {
                return Err(refused());
            }
            let path = self.paths.get(&called).ok_or_else(refused)?;
            return Ok(typed(
                format!("{path}({}).await?", given.join(", ")),
                made.returns,
            ));
        }
        if function.kind() == "attribute" {
            let object = function.child_by_field_name("object").ok_or_else(refused)?;
            let name = function
                .child_by_field_name("attribute")
                .map(|n| index.source(body.scope, n));
            if let Some(name @ ("startswith" | "endswith")) = name
                && !awaited
                && named.is_empty()
                && let [of] = plain[..]
            {
                let object = self.expr(body, object)?;
                let of = self.expr(body, of)?;
                if object.ty == Some(Ty::Str) && of.ty == Some(Ty::Str) {
                    let method = if name == "startswith" {
                        "starts_with"
                    } else {
                        "ends_with"
                    };
                    let code = format!("({}).{method}(({}).as_str())", object.code, of.code);
                    return Ok(typed(code, Ty::Bool));
                }
                return Err(refused());
            }
        }
        match index.eval(body.scope, function, 1) {
            Value::Class(class) if !awaited && self.models.is_model(class) => {
                if !plain.is_empty() {
                    return Err(refused());
                }
                self.construct(body, class, &named)
            }
            Value::Function(f) => {
                if f == body.function {
                    return Err("it calls itself".into());
                }
                let callee = &index.functions[f];
                if !callee.decorators.is_empty()
                    || callee.outer != index.modules[callee.module].scope
                {
                    return Err(refused());
                }
                let made = self
                    .translate(f, body.seen)
                    .map_err(|why| format!("it calls {written}: {why}"))?;
                // Without `await` an `async def` gives a coroutine, not its value.
                if plain.len() > made.params.len() || awaited != made.asynchronous || made.session {
                    return Err(refused());
                }
                let mut given = Vec::new();
                for (i, (name, ty)) in made.params.iter().enumerate() {
                    let value = plain
                        .get(i)
                        .or_else(|| named.get(name.as_str()))
                        .ok_or_else(refused)?;
                    let value = self.expr(body, *value)?;
                    given.push(as_type(value, ty)?);
                }
                if given.len() != plain.len() + named.len() {
                    return Err(refused());
                }
                let path = self.paths.get(&f).ok_or_else(refused)?;
                Ok(typed(
                    format!(
                        "{path}({}){}?",
                        given.join(", "),
                        if awaited { ".await" } else { "" }
                    ),
                    made.returns,
                ))
            }
            Value::External(d) if !awaited && d == "builtins.len" && named.is_empty() => {
                let [of] = plain[..] else {
                    return Err(refused());
                };
                let of = self.expr(body, of)?;
                match of.ty {
                    Some(Ty::Str) => Ok(typed(
                        format!("(({}).chars().count() as i64)", of.code),
                        Ty::Int,
                    )),
                    Some(Ty::List(_)) => {
                        Ok(typed(format!("(({}).len() as i64)", of.code), Ty::Int))
                    }
                    _ => Err(refused()),
                }
            }
            _ => Err(refused()),
        }
    }

    /// `repo.method` or `self.method`: the repository class and the method.
    fn repository_of(&self, body: &Body<'_>, function: Node<'a>) -> Option<(usize, &'a str)> {
        let index: &'m Index<'a> = self.models.index;
        let object = function.child_by_field_name("object")?;
        let method = index.source(body.scope, function.child_by_field_name("attribute")?);
        let held = index.source(body.scope, object);
        let class = match body.class {
            Some((class, me)) if held == me => class,
            _ => *body.repos.get(held)?,
        };
        Some((class, method))
    }

    /// Whether `object` is the connection a repository keeps.
    fn own_connection(&self, body: &Body<'_>, object: Node<'a>) -> bool {
        let index: &'m Index<'a> = self.models.index;
        let Some((class, me)) = body.class else {
            return false;
        };
        let written = index.source(body.scope, object);
        let Some(name) = written.strip_prefix(me).and_then(|w| w.strip_prefix('.')) else {
            return false;
        };
        let lineage = index.lineage(class);
        let keeps = |kept: &str| {
            lineage.iter().any(|c| {
                index.classes[*c].methods.get("__init__").is_some_and(|f| {
                    let init = &index.functions[*f];
                    let text = index.source(init.scope, init.body);
                    let [me, conn] = &init.parameters[..] else {
                        return false;
                    };
                    let line = format!("{}.{kept} = {}", me.name, conn.name);
                    text.lines().any(|l| l.trim() == line)
                })
            })
        };
        if keeps(name) {
            return true;
        }
        // `@property def connection(self): return self._conn`
        lineage
            .iter()
            .find_map(|c| index.classes[*c].methods.get(name))
            .is_some_and(|f| {
                let of = &index.functions[*f];
                let decorated: Vec<&str> = of
                    .decorators
                    .iter()
                    .map(|d| index.source(of.outer, *d).trim_start_matches('@'))
                    .collect();
                let [own] = &of.parameters[..] else {
                    return false;
                };
                let body = index.source(of.scope, of.body).trim();
                decorated == ["property"]
                    && body
                        .strip_prefix(&format!("return {}.", own.name))
                        .is_some_and(keeps)
            })
    }

    /// `await queries.name(connection, ...)` or `await connection.fetch(...)`:
    /// the shape of what it gives and the Rust that gives it.
    fn queried(
        &mut self,
        body: &mut Body<'_>,
        node: Node<'a>,
    ) -> Result<Option<(Shape, String)>, String> {
        let index: &'m Index<'a> = self.models.index;
        let mut node = node;
        while node.kind() == "parenthesized_expression" {
            let Some(inner) = children(node).first().copied() else {
                return Ok(None);
            };
            node = inner;
        }
        if node.kind() != "await" {
            return Ok(None);
        }
        let Some(call) = children(node)
            .first()
            .copied()
            .filter(|c| c.kind() == "call")
        else {
            return Ok(None);
        };
        let Some(function) = call.child_by_field_name("function") else {
            return Ok(None);
        };
        let (Some(object), Some(method)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return Ok(None);
        };
        let method = index.source(body.scope, method);
        let module = index.scopes[body.scope].module;
        let (plain, named) = arguments(call, index.text(module));
        let loaded = matches!(index.eval(body.scope, object, 1),
            Value::Made(d) | Value::External(d) if d == "aiosql.from_path");
        let (shape, sql, values) = if loaded {
            let database = self.database;
            let query = database.query(method)?;
            let given = match plain[..] {
                [connection] if self.own_connection(body, connection) => {
                    named.len() == query.params.len()
                }
                _ => false,
            };
            if !given {
                return Err(format!("the query {method} is not given what it names"));
            }
            let mut values = Vec::new();
            for name in &query.params {
                let value = named
                    .get(name.as_str())
                    .ok_or_else(|| format!("the query {method} needs {name}"))?;
                values.push(*value);
            }
            (query.shape, query.sql.clone(), values)
        } else if self.own_connection(body, object) {
            let shape = match method {
                "fetch" => Shape::Many,
                "fetchrow" => Shape::One,
                "fetchval" => Shape::Value,
                _ => {
                    return Err(format!(
                        "`{method}` on the connection is not converted: only reads are"
                    ));
                }
            };
            let Some((first, rest)) = plain.split_first().filter(|_| named.is_empty()) else {
                return Err("a statement that is not converted".into());
            };
            let written = index.source(body.scope, *first);
            let sql = (first.kind() == "string"
                && children(*first).iter().all(|c| c.kind() != "interpolation"))
            .then(|| string_literal(written))
            .flatten()
            .ok_or("SQL that is not one literal text")?;
            database::read_only(&sql)?;
            let highest = sql
                .split('$')
                .skip(1)
                .filter_map(|p| {
                    let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
                    digits.parse::<usize>().ok()
                })
                .max()
                .unwrap_or(0);
            if highest != rest.len() {
                return Err("the statement is not given what it names".into());
            }
            (shape, sql, rest.to_vec())
        } else {
            return Ok(None);
        };
        if !body.session || body.class.is_none() {
            return Err("a query outside a repository".into());
        }
        let mut bound = Vec::new();
        for value in values {
            let value = self.expr(body, value)?;
            let code = value.code;
            bound.push(match value.ty {
                Some(Ty::Str) => format!("crate::conv_db::Val::Text(Some({code}))"),
                Some(Ty::Int) => format!("crate::conv_db::Val::Long(Some({code}))"),
                Some(Ty::Bool) => format!("crate::conv_db::Val::Bool(Some({code}))"),
                Some(Ty::Optional(of)) if *of == Ty::Str => {
                    format!("crate::conv_db::Val::Text({code})")
                }
                Some(Ty::Optional(of)) if *of == Ty::Int => {
                    format!("crate::conv_db::Val::Long({code})")
                }
                _ => return Err("a value of a type that is not bound".into()),
            });
        }
        if bound.iter().any(|b| b.contains("(session")) {
            return Err("a query inside the values of a query".into());
        }
        let rows = format!(
            "session.fetch({sql:?}, &[{}]).await.map_err(crate::py_db::failed)?",
            bound.join(", ")
        );
        let code = match shape {
            Shape::Many => rows,
            Shape::One | Shape::Value => format!("{rows}.into_iter().next()"),
        };
        Ok(Some((shape, code)))
    }

    /// The row a subscript reads, as `&Row`.
    fn row(&mut self, body: &mut Body<'_>, node: Node<'a>) -> Result<Option<String>, String> {
        let index: &'m Index<'a> = self.models.index;
        if node.kind() == "identifier" {
            let written = index.source(body.scope, node);
            return Ok(match body.rows.get(written) {
                Some(Shape::One) => Some(format!("crate::py_db::some(&{})?", ident(written))),
                _ => None,
            });
        }
        if node.kind() == "parenthesized_expression"
            && let Some((Shape::One, code)) = self.queried(body, node)?
        {
            return Ok(Some(format!("crate::py_db::some(&({code}))?")));
        }
        Ok(None)
    }

    /// An expression where a value of `want` stands: a column of a row takes
    /// that type.
    fn expr_as(
        &mut self,
        body: &mut Body<'_>,
        node: Node<'a>,
        want: &Ty,
    ) -> Result<String, String> {
        let index: &'m Index<'a> = self.models.index;
        let read = matches!(
            match want {
                Ty::Optional(of) => &**of,
                other => other,
            },
            Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::DateTime
        );
        let rust = || self.models.rust(want, false);
        if node.kind() == "subscript" {
            let parts = children(node);
            let [base, key] = parts[..] else {
                return Err("a subscript that is not converted".into());
            };
            let row = match body.rows.get(index.source(body.scope, base)) {
                Some(Shape::Many) if base.kind() == "identifier" => None,
                _ => self.row(body, base)?,
            };
            let item = index.source(body.scope, base);
            let row = row.or_else(|| {
                (body.rows.get(item) == Some(&Shape::Value) && body.names.contains_key(item))
                    .then(|| ident(item))
            });
            let Some(row) = row else {
                return Err("a subscript of something that is no row".into());
            };
            if !read {
                return Err("a column read as a type that is not converted".into());
            }
            let written = index.source(body.scope, key);
            return match key.kind() {
                "string" => {
                    let name = string_literal(written).ok_or("a column name")?;
                    Ok(format!(
                        "crate::py_db::named::<{}>({row}, {name:?})?",
                        rust()
                    ))
                }
                "integer" => {
                    let at: usize = written.parse().map_err(|_| "a column number")?;
                    Ok(format!("crate::py_db::at::<{}>({row}, {at})?", rust()))
                }
                _ => Err("a column that is not named for certain".into()),
            };
        }
        if node.kind() == "list_comprehension" {
            let Ty::List(of) = want else {
                return Err("a value of another type than the one declared".into());
            };
            let parts = children(node);
            let [element, each] = parts[..] else {
                return Err("a comprehension with conditions or more loops".into());
            };
            let (Some(name), Some(over)) = (
                each.child_by_field_name("left"),
                each.child_by_field_name("right"),
            ) else {
                return Err("a comprehension that is not converted".into());
            };
            let name = index.source(body.scope, name).to_owned();
            if body.names.contains_key(&name) || body.rows.contains_key(&name) {
                return Err("a comprehension that hides a name".into());
            }
            let rows = match body.rows.get(index.source(body.scope, over)) {
                Some(Shape::Many) => format!("&{}", ident(index.source(body.scope, over))),
                _ => match self.queried(body, over)? {
                    Some((Shape::Many, code)) => format!("&({code})"),
                    _ => return Err("a loop over something that is no list of rows".into()),
                },
            };
            // Marked as a row: `Value` with a name in `names` is only this.
            body.rows.insert(name.clone(), Shape::Value);
            body.names.insert(name.clone(), Ty::Param("row".into()));
            let made = self.expr_as(body, element, of);
            body.rows.remove(&name);
            body.names.remove(&name);
            return Ok(format!(
                "{{\n        let mut made = Vec::new();\n        for {} in {rows} {{\n            made.push({});\n        }}\n        made\n    }}",
                ident(&name),
                made?
            ));
        }
        let held = index.source(body.scope, node);
        // A name given by a `$` query or `fetchval`.
        if node.kind() == "identifier"
            && read
            && body.rows.get(held) == Some(&Shape::Value)
            && !body.names.contains_key(held)
        {
            return Ok(format!(
                "crate::py_db::value::<{}>(&{})?",
                rust(),
                ident(held)
            ));
        }
        if let Some((shape, code)) = self.queried(body, node)? {
            if shape != Shape::Value || !read {
                return Err("rows stand where a value is declared".into());
            }
            return Ok(format!("crate::py_db::value::<{}>(&({code}))?", rust()));
        }
        let value = self.expr(body, node)?;
        as_type(value, want)
    }

    /// A model made from named arguments, as pydantic would keep them: the
    /// values have the declared types, so nothing is changed or refused.
    fn construct(
        &mut self,
        body: &mut Body<'_>,
        class: usize,
        named: &BTreeMap<&'a str, Node<'a>>,
    ) -> Result<Expr, String> {
        let models = self.models;
        let model = models
            .found
            .get(&class)
            .ok_or("a model that was not read")?;
        let name = &model.name;
        if let Some(why) = &model.unsure_out {
            return Err(format!("{name} cannot be made: {why}"));
        }
        if !model.params.is_empty() || model.fields.iter().any(|f| !f.limits.is_empty()) {
            return Err(format!("{name} checks its values when it is made"));
        }
        let mut used = 0;
        let mut out = format!("crate::py_models::{name} {{ ");
        for field in &model.fields {
            let by_alias = named.get(field.alias.as_str());
            let given = by_alias.or_else(|| {
                (model.by_name || field.alias == field.name)
                    .then(|| named.get(field.name.as_str()))
                    .flatten()
            });
            let value = match (given, &field.default) {
                (Some(node), _) => {
                    used += 1;
                    let written = models.rust(&field.ty, false);
                    if model.utc_z && written.contains("DateTime") {
                        return Err(format!("{name} writes its times in its own way"));
                    }
                    self.expr_as(body, *node, &field.ty)?
                }
                (None, Some(default)) => default.clone(),
                (None, None) => return Err(format!("{name} is made without {}", field.name)),
            };
            out.push_str(&format!("{}: {value}, ", ident(&field.name)));
        }
        if used != named.len() {
            return Err(format!("{name} is made with a name it does not have"));
        }
        out.push('}');
        Ok(typed(out, Ty::Model(class, Vec::new())))
    }
}
