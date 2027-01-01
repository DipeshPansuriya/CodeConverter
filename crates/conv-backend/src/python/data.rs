//! Tables, the statements that touch them, configuration names and packages.
//! Only names are taken from settings and environment files, never a value.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::graph::{Builder, Certainty, EdgeKind, Node, NodeKind};
use conv_core::model::Project;
use tree_sitter::Node as Syntax;

use super::analyze::{line, unknown};
use super::index::{Index, LANGUAGE, Value, arguments, bare, children, own};

const SQL_STARTS: [&str; 5] = ["SELECT", "INSERT", "UPDATE", "DELETE", "WITH"];

/// The tables a statement names, and whether it writes them.
pub(super) fn sql_tables(sql: &str) -> Vec<(String, bool)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut chars = sql.chars().peekable();
    let flush = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                flush(&mut word, &mut words);
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                }
                words.push("'".into());
            }
            '-' if chars.peek() == Some(&'-') => {
                flush(&mut word, &mut words);
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                flush(&mut word, &mut words);
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            c if c.is_alphanumeric() || c == '_' || c == '.' || c == '"' => word.push(c),
            c => {
                flush(&mut word, &mut words);
                if matches!(c, '(' | ')' | ',' | ';') {
                    words.push(c.to_string());
                }
            }
        }
    }
    flush(&mut word, &mut words);
    let is = |at: usize, what: &str| words.get(at).is_some_and(|w| w.eq_ignore_ascii_case(what));
    // Names made by `WITH x AS (` are not tables.
    let made: BTreeSet<String> = (0..words.len())
        .filter(|&i| is(i + 1, "as") && is(i + 2, "("))
        .map(|i| words[i].to_lowercase())
        .collect();
    let mut found = BTreeSet::new();
    // `EXTRACT(x FROM y)` has a FROM of its own: one inside brackets counts
    // only after a SELECT or DELETE in the same brackets.
    let mut brackets = vec![true];
    for i in 0..words.len() {
        let w = words[i].to_ascii_uppercase();
        match w.as_str() {
            "(" => brackets.push(false),
            ")" => {
                if brackets.len() > 1 {
                    brackets.pop();
                }
            }
            "SELECT" | "DELETE" => {
                if let Some(top) = brackets.last_mut() {
                    *top = true;
                }
            }
            _ => {}
        }
        let (at, write) = match w.as_str() {
            "FROM" if i > 0 && is(i - 1, "delete") => (i + 1, true),
            "FROM" if brackets.last() == Some(&true) => (i + 1, false),
            "JOIN" => (i + 1, false),
            "INTO" if i > 0 && (is(i - 1, "insert") || is(i - 1, ")")) => (i + 1, true),
            "UPDATE" if !is(i + 1, "set") && !(i > 0 && is(i - 1, "for")) => (i + 1, true),
            "TABLE" if i > 0 && is(i - 1, "create") => {
                (if is(i + 1, "if") { i + 4 } else { i + 1 }, true)
            }
            _ => continue,
        };
        let Some(name) = words.get(at) else { continue };
        let name = name.replace('"', "");
        let name = name.rsplit('.').next().unwrap_or("").to_owned();
        if name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
            && !made.contains(&name.to_lowercase())
            && !name.eq_ignore_ascii_case("select")
        {
            found.insert((name, write));
        }
    }
    found.into_iter().collect()
}

fn starts_sql(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or("");
    SQL_STARTS.iter().any(|s| first.eq_ignore_ascii_case(s))
}

pub(super) struct Data {
    /// Table of a class.
    classes: BTreeMap<usize, String>,
    /// Tables that are declared somewhere.
    declared: BTreeSet<String>,
    queries: Queries,
}

impl Data {
    /// Declared tables: model classes, `Table(...)`, migrations and SQL files.
    pub fn read(project: &Project, index: &Index<'_>, graph: &mut Builder) -> Self {
        let mut data = Self {
            classes: BTreeMap::new(),
            declared: BTreeSet::new(),
            queries: queries(project),
        };
        for (at, class) in index.classes.iter().enumerate() {
            let own_name = index.lineage(at).into_iter().find_map(|c| {
                let class = &index.classes[c];
                let (_, _, value) = class
                    .fields
                    .iter()
                    .find(|f| f.0 == "__tablename__" || f.0 == "__table__")?;
                index.string(class.outer, (*value)?, 1)
            });
            let Some((name, _)) = own_name.filter(|(n, _)| !n.is_empty()) else {
                continue;
            };
            let module = &index.modules[class.module];
            let table = data.table(graph, &name, Some((&module.file.path, class.line)));
            let entity = graph.node(
                Node::new(
                    format!("e:{}.{}", module.name, class.qualified),
                    NodeKind::Entity,
                    class.name,
                    LANGUAGE,
                )
                .at(&module.file.path, class.line),
            );
            graph.edge(&entity, &table, EdgeKind::MapsTo, Certainty::Exact, None);
            data.classes.insert(at, name);
        }
        for (module, m) in index.modules.iter().enumerate() {
            let mut work = vec![m.root];
            while let Some(node) = work.pop() {
                work.extend(children(node));
                if node.kind() != "call" {
                    continue;
                }
                let Some(callee) = node.child_by_field_name("function") else {
                    continue;
                };
                let written = index.source(m.scope, callee);
                let last = written.rsplit('.').next().unwrap_or("");
                if !matches!(last, "Table" | "create_table") {
                    continue;
                }
                let (plain, _) = arguments(node, index.text(module));
                if let Some((name, _)) = plain.first().and_then(|a| index.string(m.scope, *a, 1)) {
                    data.table(graph, &name, Some((&m.file.path, line(node))));
                }
            }
        }
        for file in &project.files {
            if !file.path.ends_with(".sql") {
                continue;
            }
            let upper = file.text.to_ascii_uppercase();
            if upper.contains("CREATE TABLE") {
                for statement in file.text.split(';') {
                    let creates = statement.to_ascii_uppercase().contains("CREATE TABLE");
                    for (name, _) in sql_tables(statement).into_iter().filter(|_| creates) {
                        data.table(graph, &name, Some((&file.path, 1)));
                    }
                }
            }
        }
        data
    }

    fn table(&mut self, graph: &mut Builder, name: &str, at: Option<(&str, u32)>) -> String {
        self.declared.insert(name.to_owned());
        let mut node = Node::new(format!("table:{name}"), NodeKind::Table, name, LANGUAGE)
            .fact("family", "sql");
        if let Some((path, line)) = at {
            node = node.at(path, line);
        }
        graph.node(node)
    }

    fn access(&self, graph: &mut Builder, from: &str, table: &str, write: bool) {
        let declared = self.declared.contains(table);
        let id = graph.node(
            Node::new(format!("table:{table}"), NodeKind::Table, table, LANGUAGE)
                .fact("family", "sql"),
        );
        let kind = if write {
            EdgeKind::Writes
        } else {
            EdgeKind::Reads
        };
        let (certainty, reason) = if declared {
            (Certainty::Exact, None)
        } else {
            (
                Certainty::Inferred,
                Some("named in SQL; no table of that name is declared"),
            )
        };
        graph.edge(from, &id, kind, certainty, reason);
    }

    fn statements(&self, graph: &mut Builder, from: &str, sql: &str) {
        for (table, write) in sql_tables(sql) {
            self.access(graph, from, &table, write);
        }
    }

    /// The table an expression stands for: a model class, an object of one, a
    /// column of one, or `Table("name")`.
    fn table_of<'a>(
        &self,
        index: &Index<'a>,
        scope: usize,
        node: Syntax<'a>,
        depth: usize,
    ) -> Option<(String, bool)> {
        if depth > 4 {
            return None;
        }
        let node = bare(node);
        match index.eval(scope, node, 1) {
            Value::Class(c) => return self.classes.get(&c).map(|t| (t.clone(), false)),
            Value::Instance(c, _) => return self.classes.get(&c).map(|t| (t.clone(), true)),
            _ => {}
        }
        if let Some((scope, value)) = index.alias(scope, node)
            && value.kind() == "call"
            && value
                .child_by_field_name("function")
                .is_some_and(|f| index.source(scope, f).ends_with("Table"))
        {
            let (plain, _) = arguments(value, index.text(index.scopes[scope].module));
            return Some((index.string(scope, *plain.first()?, 1)?.0, false));
        }
        // `Item.name`, `users.c.id`
        let object = node.child_by_field_name("object")?;
        self.table_of(index, scope, object, depth + 1)
    }

    /// Queries kept in `.sql` files and called by name (`aiosql`).
    fn named_query<'a>(
        &self,
        index: &Index<'a>,
        scope: usize,
        call: Syntax<'a>,
        name: &str,
    ) -> Option<&str> {
        let object = call
            .child_by_field_name("function")?
            .child_by_field_name("object")?;
        let (scope, made) = index.alias(scope, object)?;
        let (plain, _) = arguments(made, index.text(index.scopes[scope].module));
        let written = *plain.first()?;
        let module = &index.modules[index.scopes[scope].module].file.path;
        let mut parts = Vec::new();
        let mut beside = false;
        for node in own(written) {
            if node.kind() == "identifier" && index.source(scope, node) == "__file__" {
                beside = true;
            }
            if node.kind() == "string" {
                parts.push((node.start_byte(), index.string(scope, node, 1)?.0));
            }
        }
        parts.sort();
        let mut folder: Vec<&str> = if beside {
            module.split('/').collect()
        } else {
            Vec::new()
        };
        folder.pop();
        folder.extend(parts.iter().map(|p| p.1.as_str()));
        let folder = folder.join("/");
        let inside = format!("{folder}/");
        self.queries
            .0
            .iter()
            .find(|((file, query), _)| {
                query == name && (*file == folder || file.starts_with(&inside))
            })
            .map(|(_, sql)| sql.as_str())
    }

    /// What one call does to a table.
    pub fn operation<'a>(
        &self,
        index: &Index<'a>,
        from: &str,
        scope: usize,
        call: Syntax<'a>,
        value: &Value,
        graph: &mut Builder,
    ) {
        let module = index.scopes[scope].module;
        let at = (index.modules[module].file.path.as_str(), line(call));
        let Some(callee) = call.child_by_field_name("function") else {
            return;
        };
        let name = callee.child_by_field_name("attribute").unwrap_or(callee);
        let name = index.source(scope, name);
        let dotted = match value {
            Value::External(d) | Value::Made(d) => d.as_str(),
            _ => "",
        };
        let (plain, _) = arguments(call, index.text(module));
        let first = plain.first().copied();
        // A function of the SQL toolkit, not a method of one of its objects.
        let toolkit = (dotted.starts_with("sqlalchemy.") || dotted.starts_with("sqlmodel."))
            && !dotted
                .split('.')
                .any(|p| p.starts_with(|c: char| c.is_uppercase()));
        // `aiosql.from_path.name`; `aiosql.from_path` alone loads the files.
        if dotted.starts_with("aiosql.from_") && dotted.split('.').count() > 2 {
            match self.named_query(index, scope, call, name) {
                Some(sql) => self.statements(graph, from, sql),
                None => unknown(graph, Some(from), name, "no SQL of this name was read", at),
            }
            return;
        }
        if matches!(
            name,
            "from_" | "join" | "into" | "update" | "outerjoin" | "left_join"
        ) && let Some((table, _)) = first.and_then(|a| self.table_of(index, scope, a, 0))
        {
            self.access(graph, from, &table, matches!(name, "into" | "update"));
            return;
        }
        if toolkit && matches!(name, "select" | "insert" | "update" | "delete") {
            for part in &plain {
                if let Some((table, _)) = self.table_of(index, scope, *part, 0) {
                    self.access(graph, from, &table, name != "select");
                }
            }
            return;
        }
        if callee.kind() == "attribute" {
            let found = first.and_then(|a| self.table_of(index, scope, a, 0));
            match (name, found) {
                ("query" | "get" | "exec", Some((table, false))) => {
                    self.access(graph, from, &table, false);
                    if name == "query" && changes(index, scope, call) {
                        self.access(graph, from, &table, true);
                    }
                    return;
                }
                ("add" | "delete" | "merge" | "refresh", Some((table, true))) => {
                    self.access(graph, from, &table, name != "refresh");
                    return;
                }
                _ => {}
            }
        }
        if matches!(
            name,
            "text"
                | "execute"
                | "fetch"
                | "fetchrow"
                | "fetchval"
                | "executemany"
                | "exec_driver_sql"
        ) && let Some(first) = first
        {
            let written = bare(first);
            let fixed = index.string(scope, written, 1);
            match fixed {
                Some((sql, _)) if starts_sql(&sql) => self.statements(graph, from, &sql),
                None if matches!(
                    written.kind(),
                    "string" | "binary_operator" | "concatenated_string"
                ) || written.kind() == "call"
                    && index.source(scope, written).contains(".format(") =>
                {
                    let body = index.source(scope, written);
                    let body = body.trim_start_matches(['f', 'F', 'r', 'R', '"', '\'', ' ', '\n']);
                    if starts_sql(body) {
                        unknown(graph, Some(from), name, "SQL built at run time", at);
                    }
                }
                _ => {}
            }
        }
    }

    /// `os.getenv("X")`, `os.environ["X"]` and `config("X")`: the name only.
    pub fn environment<'a>(
        &self,
        index: &Index<'a>,
        scope: usize,
        node: Syntax<'a>,
        from: Option<&str>,
        graph: &mut Builder,
    ) {
        let text = index.text(index.scopes[scope].module);
        let written = match node.kind() {
            "subscript" => node
                .child_by_field_name("value")
                .filter(
                    |v| matches!(index.eval(scope, *v, 1), Value::External(d) if d == "os.environ"),
                )
                .and_then(|_| node.child_by_field_name("subscript")),
            "call" => node
                .child_by_field_name("function")
                .filter(|f| match index.eval(scope, *f, 1) {
                    Value::External(d) => d == "os.getenv" || d == "os.environ.get",
                    Value::Made(d) => d.starts_with("starlette.") && d.ends_with("Config"),
                    _ => false,
                })
                .and_then(|_| arguments(node, text).0.first().copied()),
            _ => None,
        };
        let Some((key, _)) = written.and_then(|w| index.string(scope, w, 1)) else {
            return;
        };
        let id = config_key(graph, &key);
        if let Some(from) = from {
            graph.edge(from, &id, EdgeKind::Uses, Certainty::Exact, None);
        }
    }

    /// Settings classes, `.env` examples, packages and the database engine.
    pub fn finish(&self, project: &Project, index: &Index<'_>, graph: &mut Builder) {
        for (at, class) in index.classes.iter().enumerate() {
            if !index.inherits(at, &["BaseSettings"]) {
                continue;
            }
            let prefix = env_prefix(index, at);
            for (name, annotation, _) in &class.fields {
                if annotation.is_none() || *name == "model_config" {
                    continue;
                }
                let id = config_key(graph, &format!("{prefix}{name}").to_ascii_uppercase());
                let module = &index.modules[class.module];
                let from = format!("t:{}.{}", module.name, class.qualified);
                graph.edge(&from, &id, EdgeKind::Uses, Certainty::Exact, None);
            }
        }
        for file in &project.files {
            let name = file.path.rsplit('/').next().unwrap_or("");
            if !name.starts_with(".env") && !name.ends_with(".env") {
                continue;
            }
            for found in file.text.lines() {
                let found = found.trim().trim_start_matches("export ");
                if let Some((key, _)) = found.split_once('=')
                    && !key.is_empty()
                    && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    config_key(graph, key);
                }
            }
        }
        let packages = packages(project);
        let engines: BTreeSet<&str> = packages
            .keys()
            .filter_map(|p| match p.as_str() {
                "asyncpg" | "psycopg" | "psycopg2" | "psycopg2-binary" => Some("postgresql"),
                "aiosqlite" => Some("sqlite"),
                "pymysql" | "aiomysql" | "asyncmy" | "mysqlclient" => Some("mysql"),
                "pyodbc" | "aioodbc" | "pymssql" => Some("sqlserver"),
                "pymongo" | "motor" => Some("mongodb"),
                _ => None,
            })
            .collect();
        if let [engine] = engines.iter().copied().collect::<Vec<_>>().as_slice() {
            for table in &self.declared {
                if let Some(node) = graph.get_mut(&format!("table:{table}")) {
                    node.facts.insert("store".into(), (*engine).to_owned());
                }
            }
        }
        for (name, (version, file)) in packages {
            let mut node =
                Node::new(format!("pkg:{name}"), NodeKind::Package, &name, LANGUAGE).at(&file, 1);
            if !version.is_empty() {
                node = node.fact("version", version);
            }
            graph.node(node);
        }
    }
}

/// `query(X)...delete()` or `.update()`.
fn changes<'a>(index: &Index<'a>, scope: usize, mut call: Syntax<'a>) -> bool {
    while let Some(parent) = call.parent() {
        match parent.kind() {
            "attribute" => {
                let name = parent.child_by_field_name("attribute");
                if name.is_some_and(|n| matches!(index.source(scope, n), "delete" | "update")) {
                    return true;
                }
            }
            "call" => {}
            _ => return false,
        }
        call = parent;
    }
    false
}

fn config_key(graph: &mut Builder, key: &str) -> String {
    graph.node(Node::new(
        format!("cfg:{key}"),
        NodeKind::ConfigKey,
        key,
        LANGUAGE,
    ))
}

/// `env_prefix` of `model_config = ...(env_prefix="X_")` or `class Config`.
pub(super) fn env_prefix(index: &Index<'_>, class: usize) -> String {
    for c in index.lineage(class) {
        let class = &index.classes[c];
        let text = index.text(class.module);
        let mut work = vec![class.body];
        while let Some(node) = work.pop() {
            work.extend(children(node));
            let (name, value) = match node.kind() {
                "keyword_argument" => ("name", "value"),
                "assignment" => ("left", "right"),
                _ => continue,
            };
            if let (Some(name), Some(value)) = (
                node.child_by_field_name(name),
                node.child_by_field_name(value),
            ) && text.get(name.byte_range()) == Some("env_prefix")
                && let Some((prefix, _)) = index.string(class.outer, value, 1)
            {
                return prefix;
            }
        }
    }
    String::new()
}

/// The named queries of the `.sql` files: (file, name) to SQL.
pub(super) struct Queries(BTreeMap<(String, String), String>);

/// Package name as PyPI compares it, from the start of a requirement.
fn requirement(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(text.len());
    let name = text[..end].to_ascii_lowercase().replace('_', "-");
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    let rest = text[end..].split(';').next().unwrap_or("");
    let version = rest
        .split_once("==")
        .map_or("", |(_, v)| v.split([',', ' ', '"']).next().unwrap_or(""));
    Some((name, version.to_owned()))
}

/// Direct packages from `requirements*.txt`, `pyproject.toml` and `Pipfile`,
/// with the locked version; all of `poetry.lock` if nothing else names any.
fn packages(project: &Project) -> BTreeMap<String, (String, String)> {
    let mut direct: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut locked: BTreeMap<String, (String, String)> = BTreeMap::new();
    for file in &project.files {
        let name = file.path.rsplit('/').next().unwrap_or("");
        let mut add = |found: Option<(String, String)>| {
            if let Some((package, version)) = found {
                direct
                    .entry(package)
                    .or_insert_with(|| (version, file.path.clone()));
            }
        };
        if name.starts_with("requirements") && name.ends_with(".txt") {
            for line in file.text.lines() {
                add(requirement(line.split(" #").next().unwrap_or("")));
            }
        } else if name == "pyproject.toml" || name == "Pipfile" {
            let (mut section, mut list) = ("", false);
            for line in file.text.lines().map(str::trim) {
                if list {
                    list = !line.starts_with(']');
                    add(requirement(line.trim_start_matches(['"', '\''])));
                } else if line.starts_with('[') {
                    section = line.trim_matches(['[', ']']);
                } else if section == "project" && line.starts_with("dependencies") {
                    list = !line.ends_with(']');
                    for part in line.split(['"', '\'']).skip(1).step_by(2) {
                        add(requirement(part));
                    }
                } else if (section == "tool.poetry.dependencies"
                    || section == "packages"
                    || section.starts_with("tool.poetry.group.")
                        && section.ends_with(".dependencies")
                        && !section.contains("dev")
                        && !section.contains("test"))
                    && let Some((package, _)) = line.split_once('=')
                {
                    add(requirement(package.trim().trim_matches('"')).filter(|p| p.0 != "python"));
                }
            }
        } else if name == "poetry.lock" || name == "uv.lock" {
            let mut package = String::new();
            for line in file.text.lines() {
                if let Some(found) = line.strip_prefix("name = ") {
                    package = found
                        .trim_matches('"')
                        .to_ascii_lowercase()
                        .replace('_', "-");
                } else if let Some(version) = line.strip_prefix("version = ")
                    && !package.is_empty()
                {
                    let version = version.trim_matches('"').to_owned();
                    locked.insert(std::mem::take(&mut package), (version, file.path.clone()));
                }
            }
        }
    }
    if direct.is_empty() {
        return locked;
    }
    for (name, found) in &mut direct {
        if let Some((version, _)) = locked.get(name) {
            found.0.clone_from(version);
        }
    }
    direct
}

/// `-- name: get-user^` blocks of every `.sql` file.
pub(super) fn queries(project: &Project) -> Queries {
    let mut found = BTreeMap::new();
    for file in project.files.iter().filter(|f| f.path.ends_with(".sql")) {
        let mut name: Option<String> = None;
        for line in file.text.lines() {
            if let Some(next) = line.trim().strip_prefix("-- name:") {
                let next = next.split_whitespace().next().unwrap_or("");
                let next = next.trim_end_matches(['^', '$', '!', '*', '<', '#']);
                name = Some(next.replace('-', "_"));
            } else if let Some(name) = &name {
                let sql: &mut String = found.entry((file.path.clone(), name.clone())).or_default();
                sql.push_str(line);
                sql.push('\n');
            }
        }
    }
    Queries(found)
}
