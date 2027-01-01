//! What a route needs to read the database: the dependencies that only hand
//! over a repository on a pool connection, where the pool's address comes from,
//! and the aiosql query files. Anything not read in full is refused.

use std::collections::BTreeMap;

use conv_core::model::Project;
use tree_sitter::Node;

use crate::python::data::env_prefix;
use crate::python::index::{Index, Value, arguments, bare, children};

use super::access::is_test;

/// The `Db` additions and the glue of a Python project.
pub(super) const RUNTIME: &str = include_str!("py_db.rs");
pub(super) const EXTENSION: &str = include_str!("py_db_ext.rs");

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::python) enum Shape {
    Many,
    One,
    Value,
}

#[derive(Debug)]
pub(in crate::python) struct Query {
    pub shape: Shape,
    pub sql: String,
    /// The names bound to `$1`, `$2`, ...
    pub params: Vec<String>,
}

pub(in crate::python) struct Database {
    /// The environment name of the pool's address.
    pub address: Result<String, String>,
    /// By the Python name of the query.
    queries: Result<BTreeMap<String, Result<Query, String>>, String>,
}

impl Database {
    pub fn read(project: &Project, index: &Index<'_>) -> Self {
        Database {
            address: address(index),
            queries: queries(project, index),
        }
    }

    pub fn query(&self, name: &str) -> Result<&Query, String> {
        let all = self.queries.as_ref().map_err(Clone::clone)?;
        let query = all
            .get(name)
            .ok_or_else(|| format!("there is no query {name}"))?;
        query
            .as_ref()
            .map_err(|why| format!("the query {name}: {why}"))
    }
}

fn packed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const WRITES: &str = "it writes to the database, which is not converted yet";

/// Refuses every statement that is not certainly one plain read. The words are
/// those outside quotes.
pub(in crate::python) fn read_only(sql: &str) -> Result<(), String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in sql.chars().chain([' ']) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c.is_alphanumeric() || c == '_' => word.push(c.to_ascii_lowercase()),
            None => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                match c {
                    '\'' | '"' => quote = Some(c),
                    ';' => return Err("more than one statement".into()),
                    '\\' => return Err("a backslash in the SQL".into()),
                    _ => {}
                }
            }
        }
    }
    if quote.is_some() || sql.contains("--") || sql.contains("/*") || sql.contains('\\') {
        return Err("SQL that is not read for certain".into());
    }
    if !matches!(words.first().map(String::as_str), Some("select" | "with")) {
        return Err(WRITES.into());
    }
    const CHANGING: [&str; 18] = [
        "insert",
        "update",
        "delete",
        "into",
        "for",
        "nextval",
        "setval",
        "truncate",
        "drop",
        "alter",
        "create",
        "merge",
        "copy",
        "call",
        "lock",
        "notify",
        "set_config",
        "grant",
    ];
    if words.iter().any(|w| CHANGING.contains(&w.as_str())) {
        return Err(WRITES.into());
    }
    Ok(())
}

/// `:name` to `$n`, numbered by first appearance, as aiosql does for asyncpg.
fn numbered(sql: &str) -> Result<(String, Vec<String>), String> {
    let chars: Vec<char> = sql.chars().collect();
    let (mut out, mut params) = (String::new(), Vec::<String>::new());
    let (mut at, mut quote) = (0, None);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    while at < chars.len() {
        let c = chars[at];
        if let Some(q) = quote {
            out.push(c);
            quote = (c != q).then_some(q);
        } else if c == '$' {
            return Err("a `$` in the SQL".into());
        } else if c == '\'' || c == '"' {
            quote = Some(c);
            out.push(c);
        } else if c == ':' && chars.get(at + 1) == Some(&':') {
            out.push_str("::");
            at += 1;
        } else if c == ':' {
            let name: String = chars[at + 1..].iter().take_while(|c| word(**c)).collect();
            let after = chars.get(at + 1 + name.len());
            if name.is_empty()
                || name.starts_with(|c: char| c.is_ascii_digit())
                || matches!(after, Some('.' | '-'))
            {
                return Err("a `:` that is not a plain parameter".into());
            }
            let n = params.iter().position(|p| *p == name).unwrap_or_else(|| {
                params.push(name.clone());
                params.len() - 1
            });
            out.push_str(&format!("${}", n + 1));
            at += name.len();
        } else {
            out.push(c);
        }
        at += 1;
    }
    Ok((out, params))
}

/// The name of a `-- name:` line with its operator.
fn head(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix("--")?
        .trim_start()
        .strip_prefix("name")?
        .trim_start()
        .strip_prefix(':')
        .map(str::trim)
}

fn one_query(sign: &str, body: &[&str]) -> Result<Query, String> {
    let shape = match sign {
        "" => Shape::Many,
        "^" => Shape::One,
        "$" => Shape::Value,
        "!" | "<!" | "*!" | "#" => return Err(WRITES.into()),
        _ => return Err(format!("the sign `{sign}` is not known")),
    };
    // The comments before the statement describe it.
    let sql: Vec<&str> = body
        .iter()
        .copied()
        .skip_while(|l| l.trim().is_empty() || l.trim().starts_with("--"))
        .collect();
    if body.iter().any(|l| l.contains("record_class")) {
        return Err("a record class".into());
    }
    let sql = sql.join("\n");
    let sql = sql.trim();
    let sql = sql.strip_suffix(';').unwrap_or(sql).trim_end();
    let (sql, params) = numbered(sql)?;
    read_only(&sql)?;
    Ok(Query { shape, sql, params })
}

/// The queries of one aiosql 6 file into `all`.
pub(in crate::python) fn parse_file(
    text: &str,
    all: &mut BTreeMap<String, Result<Query, String>>,
) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|at| head(lines[*at]).is_some())
        .collect();
    for (i, start) in starts.iter().enumerate() {
        let written = head(lines[*start]).unwrap_or("");
        let end = written
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(written.len());
        let (name, sign) = written.split_at(end);
        if name.is_empty() || !["", "^", "$", "!", "<!", "*!", "#"].contains(&sign) {
            // aiosql refuses the whole set when it loads it.
            return Err(format!("the query line `{written}` is not known"));
        }
        let name = name.replace('-', "_");
        let next = starts.get(i + 1).copied().unwrap_or(lines.len());
        let made = one_query(sign, &lines[start + 1..next]);
        if all.insert(name.clone(), made).is_some() {
            all.insert(name, Err("two queries have this name".into()));
        }
    }
    Ok(())
}

/// The calls of the program outside tests, by scope.
fn calls<'a>(index: &Index<'a>) -> Vec<(usize, Node<'a>)> {
    let mut found = Vec::new();
    let scopes = index
        .modules
        .iter()
        .map(|m| (m.scope, m.root))
        .chain(index.functions.iter().map(|f| (f.scope, f.body)));
    for (scope, root) in scopes {
        if is_test(&index.modules[index.scopes[scope].module].file.path) {
            continue;
        }
        for node in crate::python::index::own(root) {
            if node.kind() == "call" {
                found.push((scope, node));
            }
        }
    }
    found
}

fn external(index: &Index<'_>, scope: usize, call: Node<'_>) -> Option<String> {
    let function = call.child_by_field_name("function")?;
    match index.eval(scope, function, 1) {
        Value::External(d) | Value::Made(d) => Some(d),
        _ => None,
    }
}

fn queries(
    project: &Project,
    index: &Index<'_>,
) -> Result<BTreeMap<String, Result<Query, String>>, String> {
    if index.modules.iter().any(|m| {
        !is_test(&m.file.path)
            && (m.file.text.contains("add_quer") || m.file.text.contains("add_child"))
    }) {
        return Err("queries are added after they are read".into());
    }
    let loads: Vec<_> = calls(index)
        .into_iter()
        .filter(|(scope, call)| {
            external(index, *scope, *call).is_some_and(|d| {
                d.strip_prefix("aiosql.")
                    .is_some_and(|rest| !rest.contains('.'))
            })
        })
        .collect();
    let [(scope, call)] = loads[..] else {
        return Err("the queries are not loaded by exactly one aiosql call".into());
    };
    let module = index.scopes[scope].module;
    let text = index.text(module);
    let (plain, named) = arguments(call, text);
    let written: Vec<String> = plain
        .iter()
        .map(|n| packed(&text[n.byte_range()]))
        .collect();
    let [path, driver] = &written[..] else {
        return Err("the aiosql call is not read".into());
    };
    let folder = path
        .strip_prefix("pathlib.Path(__file__).parent / ")
        .or_else(|| path.strip_prefix("Path(__file__).parent / "))
        .and_then(super::models::string_literal);
    let loader = external(index, scope, call).is_some_and(|d| d == "aiosql.from_path");
    let (Some(folder), true, true) = (
        folder,
        loader && named.is_empty(),
        super::models::string_literal(driver).as_deref() == Some("asyncpg"),
    ) else {
        return Err("the aiosql call is not read".into());
    };
    let here = &index.modules[module].file.path;
    let base = here.rfind('/').map_or("", |at| &here[..=at]);
    let prefix = format!("{base}{folder}/");
    let mut all = BTreeMap::new();
    for file in &project.files {
        if let Some(name) = file.path.strip_prefix(&prefix)
            && name.ends_with(".sql")
            && !name.contains('/')
        {
            parse_file(&file.text, &mut all)?;
        }
    }
    Ok(all)
}

/// `NAME` of each `.state.NAME` getter; every use of `.state` must be the one
/// pool made at the start, its close, or the getter.
fn address(index: &Index<'_>) -> Result<String, String> {
    let other = || "`app.state` is used in another way than for one pool".to_owned();
    let (mut names, mut made) = (Vec::new(), 0);
    for m in index.modules.iter().filter(|m| !is_test(&m.file.path)) {
        for line in m.file.text.lines() {
            let line = packed(line);
            let mut rest = line.as_str();
            while let Some(at) = rest.find(".state") {
                rest = &rest[at + 6..];
                if rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let name: String = rest
                    .strip_prefix('.')
                    .unwrap_or("")
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if name.is_empty() {
                    return Err(other());
                }
                let creates =
                    line.ends_with(&format!(".state.{name} = await asyncpg.create_pool("));
                let closes =
                    line.starts_with("await ") && line.ends_with(&format!(".state.{name}.close()"));
                let gets =
                    line.starts_with("return ") && line.ends_with(&format!(".app.state.{name}"));
                if !(creates || closes || gets) {
                    return Err(other());
                }
                made += usize::from(creates);
                names.push(name);
            }
        }
    }
    names.dedup();
    if made != 1 || names.len() != 1 {
        return Err(other());
    }
    let pools: Vec<_> = calls(index)
        .into_iter()
        .filter(|(scope, call)| {
            external(index, *scope, *call).as_deref() == Some("asyncpg.create_pool")
        })
        .collect();
    let [(scope, call)] = pools[..] else {
        return Err("there is not exactly one pool".into());
    };
    let unread = || "how the pool is made is not read in full".to_owned();
    let text = index.text(index.scopes[scope].module);
    let (plain, named) = arguments(call, text);
    // `init=` and `setup=` run statements on the connections.
    if named.keys().any(|k| !["min_size", "max_size"].contains(k)) || plain.len() != 1 {
        return Err(unread());
    }
    let written = packed(&text[plain[0].byte_range()]);
    let (holder, field) = written
        .strip_prefix("str(")
        .and_then(|w| w.strip_suffix(')'))
        .and_then(|w| w.split_once('.'))
        .ok_or_else(unread)?;
    let function = index
        .functions
        .iter()
        .find(|f| f.scope == scope)
        .ok_or_else(unread)?;
    let annotation = function
        .parameters
        .iter()
        .find(|p| p.name == holder)
        .and_then(|p| p.annotation)
        .ok_or_else(unread)?;
    let Value::Class(class) = index.eval(function.outer, bare(annotation), 1) else {
        return Err(unread());
    };
    // The class and every class made from it read the same name.
    let prefix = env_prefix(index, class);
    let mut declared = false;
    for other in 0..index.classes.len() {
        let lineage = index.lineage(other);
        if !lineage.contains(&class) && !index.lineage(class).contains(&other) {
            continue;
        }
        if lineage.contains(&class) && env_prefix(index, other) != prefix {
            return Err("the settings classes read the address from different names".into());
        }
        for (name, _, value) in &index.classes[other].fields {
            if *name == field {
                if value.is_some() {
                    return Err("the address has a value or a name of its own in the code".into());
                }
                declared = true;
            }
        }
    }
    if !declared {
        return Err(unread());
    }
    Ok(format!("{prefix}{field}").to_ascii_uppercase())
}

/// The environment names and defaults of the settings that stand in paths: the
/// original serves another address when one is set. None where a path may
/// change in a way that is not read.
pub(super) fn path_settings(index: &Index<'_>) -> Option<Vec<(String, String)>> {
    let mut found = Vec::new();
    for (scope, call) in calls(index).into_iter() {
        let module = index.scopes[scope].module;
        let (plain, named) = arguments(call, index.text(module));
        let written = [
            named.get("prefix"),
            named.get("path"),
            plain.first().filter(|n| n.kind() != "identifier"),
        ];
        for node in written.into_iter().flatten() {
            let Some((default, true)) = index.string(scope, *node, 1) else {
                continue;
            };
            let node = bare(*node);
            (node.kind() == "attribute").then_some(())?;
            let object = node.child_by_field_name("object")?;
            let field = index.source(scope, node.child_by_field_name("attribute")?);
            let Value::Instance(class, _) = index.eval(scope, object, 1) else {
                return None;
            };
            let prefix = env_prefix(index, class);
            let same = (0..index.classes.len())
                .filter(|c| index.lineage(*c).contains(&class))
                .all(|c| env_prefix(index, c) == prefix);
            let renamed = index.lineage(class).iter().any(|c| {
                let fields = &index.classes[*c].fields;
                fields.iter().any(|f| {
                    f.0 == field
                        && f.2.is_some_and(|v| {
                            index
                                .source(index.classes[*c].outer, v)
                                .starts_with("Field(")
                        })
                })
            });
            if !same || renamed {
                return None;
            }
            found.push((format!("{prefix}{field}").to_ascii_uppercase(), default));
        }
    }
    found.sort();
    found.dedup();
    Some(found)
}

/// `Depends(x)` of FastAPI with nothing else: `x`.
fn depends<'a>(index: &Index<'a>, scope: usize, node: Option<Node<'a>>) -> Option<Node<'a>> {
    let call = bare(node?);
    (call.kind() == "call").then_some(())?;
    external(index, scope, call).filter(|d| d.starts_with("fastapi.") && d.ends_with("Depends"))?;
    let (plain, named) = arguments(call, index.text(index.scopes[scope].module));
    let [only] = plain[..] else { return None };
    named.is_empty().then_some(only)
}

/// An undecorated function at the top of its module, with one parameter.
fn step<'a>(index: &Index<'a>, scope: usize, node: Node<'a>) -> Option<usize> {
    let Value::Function(f) = index.eval(scope, node, 1) else {
        return None;
    };
    let function = &index.functions[f];
    let top = function.outer == index.modules[function.module].scope;
    (top && function.decorators.is_empty() && function.parameters.len() == 1).then_some(f)
}

/// The pool from `app.state`, then one connection of it.
fn connection<'a>(index: &Index<'a>, scope: usize, node: Node<'a>) -> Option<()> {
    let taken = &index.functions[step(index, scope, node)?];
    let parameter = &taken.parameters[0];
    let pool = depends(index, taken.outer, parameter.default)?;
    let getter = &index.functions[step(index, taken.outer, pool)?];
    let request = &getter.parameters[0];
    let annotation = index.source(getter.outer, request.annotation?);
    let body = packed(index.source(getter.scope, getter.body));
    let state = body.strip_prefix(&format!("return {}.app.state.", request.name))?;
    let plain = state.chars().all(|c| c.is_alphanumeric() || c == '_');
    if !plain || !annotation.ends_with("Request") || getter.asynchronous {
        return None;
    }
    let body = packed(index.source(taken.scope, taken.body));
    let name = body
        .strip_prefix(&format!("async with {}.acquire() as ", parameter.name))?
        .split_once(':')?
        .0;
    let whole = format!(
        "async with {}.acquire() as {name}: yield {name}",
        parameter.name
    );
    (taken.asynchronous && body == whole).then_some(())
}

/// The statements of a body without its docstring.
fn statements(body: Node<'_>) -> Vec<Node<'_>> {
    let mut all = children(body);
    let docstring = all.first().is_some_and(|s| {
        s.kind() == "expression_statement" && children(*s).iter().all(|c| c.kind() == "string")
    });
    if docstring {
        all.remove(0);
    }
    all
}

/// A class whose making only keeps the connection, in itself and in the other
/// repositories it makes.
pub(in crate::python) fn repository(index: &Index<'_>, class: usize, depth: usize) -> Option<()> {
    if depth > 4 {
        return None;
    }
    for at in index.lineage(class) {
        let c = &index.classes[at];
        let decorated = c
            .body
            .parent()
            .and_then(|d| d.parent())
            .is_some_and(|d| d.kind() == "decorated_definition");
        let based = c.bases.len() <= 1
            && c.bases
                .iter()
                .all(|b| matches!(index.eval(c.outer, *b, 1), Value::Class(_)));
        let hooks = [
            "__getattr__",
            "__getattribute__",
            "__new__",
            "__init_subclass__",
            "__setattr__",
        ];
        if decorated
            || !based
            || !c.fields.is_empty()
            || hooks.iter().any(|h| c.methods.contains_key(h))
        {
            return None;
        }
        let Some(init) = c.methods.get("__init__") else {
            continue;
        };
        let init = &index.functions[*init];
        let [me, conn] = &init.parameters[..] else {
            return None;
        };
        if !init.decorators.is_empty() {
            return None;
        }
        for statement in statements(init.body) {
            let written = packed(index.source(init.scope, statement));
            if written == format!("super().__init__({})", conn.name) && !c.bases.is_empty() {
                continue;
            }
            let (to, value) = written.split_once(" = ")?;
            to.strip_prefix(&format!("{}.", me.name))?;
            if value == conn.name {
                continue;
            }
            let call = bare(children(statement).first()?.child_by_field_name("right")?);
            let function = call.child_by_field_name("function")?;
            let Value::Class(made) = index.eval(init.scope, function, 1) else {
                return None;
            };
            if value != format!("{}({})", index.source(init.scope, function), conn.name) {
                return None;
            }
            repository(index, made, depth + 1)?;
        }
    }
    Some(())
}

/// The repository class of `Depends(get_repository(Class))`, when every step of
/// the chain is read in full. Such a chain asks for no login.
pub(in crate::python) fn provided<'a>(
    index: &Index<'a>,
    scope: usize,
    default: Option<Node<'a>>,
) -> Option<usize> {
    let call = bare(depends(index, scope, default)?);
    (call.kind() == "call").then_some(())?;
    let (plain, named) = arguments(call, index.text(index.scopes[scope].module));
    let ([class], true) = (&plain[..], named.is_empty()) else {
        return None;
    };
    let Value::Class(class) = index.eval(scope, *class, 1) else {
        return None;
    };
    let factory = &index.functions[step(index, scope, call.child_by_field_name("function")?)?];
    let [inner, back] = statements(factory.body)[..] else {
        return None;
    };
    (inner.kind() == "function_definition" && !factory.asynchronous).then_some(())?;
    let inner = index
        .functions
        .iter()
        .find(|f| f.outer == factory.scope && Some(f.body) == inner.child_by_field_name("body"))?;
    let [conn] = &inner.parameters[..] else {
        return None;
    };
    let made = format!("return {}({})", factory.parameters[0].name, conn.name);
    let returned = format!("return {}", inner.name);
    if packed(index.source(factory.scope, back)) != returned
        || packed(index.source(inner.scope, inner.body)) != made
        || inner.asynchronous
        || !inner.decorators.is_empty()
    {
        return None;
    }
    connection(
        index,
        inner.outer,
        depends(index, inner.outer, conn.default)?,
    )?;
    repository(index, class, 0)?;
    Some(class)
}
