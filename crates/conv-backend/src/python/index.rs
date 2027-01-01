//! What the Python sources declare, and what a written name stands for.
//! Names are followed through imports, assignments, annotations and simple
//! factories; what can stand for two things stands for [`Value::Unknown`].

use std::collections::BTreeMap;

use conv_core::model::SourceFile;
use tree_sitter::{Node, Parser, Tree};

pub(super) const LANGUAGE: &str = "python";
/// Longest chain of names that is followed.
const DEPTH: usize = 24;

pub(super) fn parse<'a>(files: &[&'a SourceFile]) -> Vec<(&'a SourceFile, Tree)> {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .is_err()
    {
        return Vec::new();
    }
    files
        .iter()
        .filter_map(|f| Some((*f, parser.parse(&f.text, None)?)))
        .collect()
}

pub(super) fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| n.kind() != "comment")
        .collect()
}

/// Every node below `root` that runs when `root` does: not the bodies of the
/// functions and classes in it.
pub(super) fn own(root: Node<'_>) -> Vec<Node<'_>> {
    conv_core::stop::point();
    let mut found = Vec::new();
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        found.push(node);
        for child in children(node).into_iter().rev() {
            if !matches!(
                child.kind(),
                "function_definition" | "class_definition" | "decorated_definition"
            ) {
                work.push(child);
            }
        }
    }
    found
}

/// Without brackets, `await` and the wrapper of an annotation.
pub(super) fn bare(mut node: Node<'_>) -> Node<'_> {
    while matches!(node.kind(), "parenthesized_expression" | "await" | "type") {
        match children(node).first() {
            Some(inner) => node = *inner,
            None => break,
        }
    }
    node
}

/// `base[a, b]`, written as an expression or as an annotation.
pub(super) fn subscripted(node: Node<'_>) -> Option<(Node<'_>, Vec<Node<'_>>)> {
    let node = bare(node);
    match node.kind() {
        "subscript" => {
            let base = node.child_by_field_name("value")?;
            let args = node
                .children_by_field_name("subscript", &mut node.walk())
                .collect();
            Some((base, args))
        }
        "generic_type" => {
            let parts = children(node);
            let args = parts.iter().find(|p| p.kind() == "type_parameter")?;
            Some((*parts.first()?, children(*args)))
        }
        _ => None,
    }
}

/// The positional and the named arguments of a call.
pub(super) fn arguments<'a>(
    call: Node<'a>,
    text: &'a str,
) -> (Vec<Node<'a>>, BTreeMap<&'a str, Node<'a>>) {
    let (mut plain, mut named) = (Vec::new(), BTreeMap::new());
    let Some(list) = call.child_by_field_name("arguments") else {
        return (plain, named);
    };
    for part in children(list) {
        if part.kind() == "keyword_argument" {
            if let (Some(name), Some(value)) = (
                part.child_by_field_name("name"),
                part.child_by_field_name("value"),
            ) {
                named.insert(&text[name.byte_range()], value);
            }
        } else {
            plain.push(part);
        }
    }
    (plain, named)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Bind<'a> {
    Function(usize),
    Class(usize),
    /// `import a.b` or `from .a import b`: dots, module, member.
    Import(usize, &'a str, Option<&'a str>),
    Value(Node<'a>),
    Parameter(usize, usize),
    Unknown,
}

pub(super) struct Scope<'a> {
    pub parent: Option<usize>,
    pub module: usize,
    names: BTreeMap<&'a str, Vec<Bind<'a>>>,
}

pub(super) struct Module<'a> {
    pub file: &'a SourceFile,
    pub root: Node<'a>,
    pub name: String,
    pub scope: usize,
}

pub(super) struct Parameter<'a> {
    pub name: &'a str,
    pub annotation: Option<Node<'a>>,
    pub default: Option<Node<'a>>,
}

pub(super) struct Function<'a> {
    pub module: usize,
    /// The scope inside, and the one the definition stands in.
    pub scope: usize,
    pub outer: usize,
    pub class: Option<usize>,
    pub name: &'a str,
    pub qualified: String,
    pub body: Node<'a>,
    pub line: u32,
    pub asynchronous: bool,
    pub parameters: Vec<Parameter<'a>>,
    pub returns: Option<Node<'a>>,
    pub decorators: Vec<Node<'a>>,
}

pub(super) struct Class<'a> {
    pub module: usize,
    pub outer: usize,
    pub name: &'a str,
    pub qualified: String,
    pub line: u32,
    pub bases: Vec<Node<'a>>,
    pub methods: BTreeMap<&'a str, usize>,
    /// Class level: name, annotation, value.
    pub fields: Vec<(&'a str, Option<Node<'a>>, Option<Node<'a>>)>,
    /// `self.x = value`, with the scope of the method.
    pub assigned: BTreeMap<&'a str, Vec<(Node<'a>, usize)>>,
    /// The class body, for nested `Config`.
    pub body: Node<'a>,
}

/// What a name or an expression stands for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Function(usize),
    Class(usize),
    /// An object of a project class; `true` if its class is written down.
    Instance(usize, bool),
    Module(usize),
    /// A folder imported as a package.
    Folder(String),
    /// Something of an installed package, by its dotted name.
    External(String),
    /// A call of something installed.
    Made(String),
    Text(String),
    /// An app or a router, by the module and place of the call that makes it.
    Router(usize, usize),
    Unknown,
}

pub(super) struct Index<'a> {
    pub modules: Vec<Module<'a>>,
    pub scopes: Vec<Scope<'a>>,
    pub functions: Vec<Function<'a>>,
    pub classes: Vec<Class<'a>>,
    paths: BTreeMap<&'a str, usize>,
    /// Calls by the last part of the name called, with their scope.
    calls: BTreeMap<&'a str, Vec<(usize, Node<'a>)>>,
    /// The calls that make an app or a router.
    pub routers: BTreeMap<(usize, usize), (bool, Node<'a>, usize)>,
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

fn join(folder: &str, rest: &str) -> String {
    match (folder.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (_, true) => folder.to_owned(),
        _ => format!("{folder}/{rest}"),
    }
}

/// `app/api/__init__.py` under the first folder that is no package: `app.api`.
fn module_names(files: &[&str]) -> Vec<String> {
    let packages: std::collections::BTreeSet<&str> = files
        .iter()
        .filter(|p| p.ends_with("__init__.py"))
        .map(|p| folder(p))
        .collect();
    let names: Vec<String> = files
        .iter()
        .map(|path| {
            let mut top = folder(path);
            // In no package: the whole path, as for a namespace package.
            if !packages.contains(top) {
                top = "";
            }
            while !top.is_empty() && packages.contains(top) {
                top = folder(top);
            }
            let below = path[top.len()..].trim_start_matches('/');
            let below = below.strip_suffix(".py").unwrap_or(below);
            let below = below.strip_suffix("/__init__").unwrap_or(below);
            below.replace('/', ".")
        })
        .collect();
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &names {
        *count.entry(name).or_default() += 1;
    }
    // Two modules of one name (two services): the whole path tells them apart.
    names
        .iter()
        .zip(files)
        .map(|(name, path)| {
            if count[name.as_str()] > 1 {
                path.trim_end_matches(".py").replace('/', ".")
            } else {
                name.clone()
            }
        })
        .collect()
}

impl<'a> Index<'a> {
    pub fn new(parsed: &'a [(&'a SourceFile, Tree)]) -> Self {
        let paths: Vec<&str> = parsed.iter().map(|(f, _)| f.path.as_str()).collect();
        let names = module_names(&paths);
        let mut index = Self {
            modules: Vec::new(),
            scopes: Vec::new(),
            functions: Vec::new(),
            classes: Vec::new(),
            paths: paths.iter().enumerate().map(|(i, p)| (*p, i)).collect(),
            calls: BTreeMap::new(),
            routers: BTreeMap::new(),
        };
        for ((file, tree), name) in parsed.iter().zip(names) {
            let module = index.modules.len();
            let scope = index.scope(None, module);
            index.modules.push(Module {
                file,
                root: tree.root_node(),
                name,
                scope,
            });
            index.declare(tree.root_node(), scope, None, "");
        }
        index.find_routers();
        index
    }

    fn scope(&mut self, parent: Option<usize>, module: usize) -> usize {
        self.scopes.push(Scope {
            parent,
            module,
            names: BTreeMap::new(),
        });
        self.scopes.len() - 1
    }

    pub fn text(&self, module: usize) -> &'a str {
        &self.modules[module].file.text
    }

    pub fn source(&self, scope: usize, node: Node<'_>) -> &'a str {
        self.text(self.scopes[scope].module)
            .get(node.byte_range())
            .unwrap_or("")
    }

    fn bind(&mut self, scope: usize, name: &'a str, bind: Bind<'a>) {
        self.scopes[scope].names.entry(name).or_default().push(bind);
    }

    /// The definitions and bindings of one body, those in blocks too.
    fn declare(&mut self, body: Node<'a>, scope: usize, class: Option<usize>, prefix: &str) {
        let module = self.scopes[scope].module;
        let text = self.text(module);
        let mut work = vec![body];
        while let Some(node) = work.pop() {
            conv_core::stop::point();
            match node.kind() {
                "function_definition" => {
                    self.function(node, scope, class, prefix, Vec::new());
                    continue;
                }
                "class_definition" => {
                    self.class(node, scope, prefix);
                    continue;
                }
                "decorated_definition" => {
                    let decorators: Vec<Node<'a>> = children(node)
                        .into_iter()
                        .filter(|c| c.kind() == "decorator")
                        .filter_map(|c| children(c).first().copied())
                        .collect();
                    for d in &decorators {
                        self.note_calls(*d, scope);
                    }
                    match node.child_by_field_name("definition") {
                        Some(d) if d.kind() == "function_definition" => {
                            self.function(d, scope, class, prefix, decorators);
                        }
                        Some(d) => self.class(d, scope, prefix),
                        None => {}
                    }
                    continue;
                }
                "import_statement" | "import_from_statement" => {
                    self.imports(node, scope);
                    continue;
                }
                "assignment" => {
                    let left = node.child_by_field_name("left");
                    let right = node.child_by_field_name("right");
                    if let Some(left) = left {
                        if left.kind() == "identifier" && class.is_none() {
                            let bind = right.map_or(Bind::Unknown, Bind::Value);
                            self.bind(scope, &text[left.byte_range()], bind);
                        } else if left.kind() != "identifier" {
                            self.unknown_targets(left, scope);
                        }
                    }
                }
                "for_statement" => {
                    if let Some(left) = node.child_by_field_name("left") {
                        self.unknown_targets(left, scope);
                    }
                }
                "as_pattern_target" => self.unknown_targets(node, scope),
                "call" => {
                    let called = node.child_by_field_name("function");
                    let last = called.map(|c| c.child_by_field_name("attribute").unwrap_or(c));
                    if let Some(last) = last.filter(|l| l.kind() == "identifier") {
                        let name = &text[last.byte_range()];
                        self.calls.entry(name).or_default().push((scope, node));
                    }
                }
                _ => {}
            }
            work.extend(children(node).into_iter().rev());
        }
    }

    fn note_calls(&mut self, root: Node<'a>, scope: usize) {
        let text = self.text(self.scopes[scope].module);
        for node in own(root) {
            if node.kind() == "call"
                && let Some(called) = node.child_by_field_name("function")
            {
                let last = called.child_by_field_name("attribute").unwrap_or(called);
                let name = &text[last.byte_range()];
                self.calls.entry(name).or_default().push((scope, node));
            }
        }
    }

    fn unknown_targets(&mut self, target: Node<'a>, scope: usize) {
        let text = self.text(self.scopes[scope].module);
        if matches!(target.kind(), "attribute" | "subscript") {
            return;
        }
        for node in own(target) {
            if node.kind() == "identifier" {
                self.bind(scope, &text[node.byte_range()], Bind::Unknown);
            }
        }
    }

    fn imports(&mut self, node: Node<'a>, scope: usize) {
        let text = self.text(self.scopes[scope].module);
        let from = node.child_by_field_name("module_name");
        let (dots, module) = match from {
            Some(m) if m.kind() == "relative_import" => {
                let written = &text[m.byte_range()];
                let rest = written.trim_start_matches('.');
                (written.len() - rest.len(), rest.trim())
            }
            Some(m) => (0, &text[m.byte_range()]),
            None => (0, ""),
        };
        let names: Vec<Node<'a>> = node
            .children_by_field_name("name", &mut node.walk())
            .collect();
        for name in names {
            let (path, alias) = match name.kind() {
                "aliased_import" => (
                    name.child_by_field_name("name"),
                    name.child_by_field_name("alias"),
                ),
                _ => (Some(name), None),
            };
            let Some(path) = path else { continue };
            let path = &text[path.byte_range()];
            let alias = alias.map(|a| &text[a.byte_range()]);
            if from.is_some() {
                let bind = Bind::Import(dots, module, Some(path));
                self.bind(scope, alias.unwrap_or(path), bind);
            } else if let Some(alias) = alias {
                self.bind(scope, alias, Bind::Import(0, path, None));
            } else {
                // `import a.b` binds `a`.
                let first = path.split('.').next().unwrap_or(path);
                self.bind(scope, first, Bind::Import(0, first, None));
            }
        }
    }

    fn function(
        &mut self,
        node: Node<'a>,
        outer: usize,
        class: Option<usize>,
        prefix: &str,
        decorators: Vec<Node<'a>>,
    ) {
        let module = self.scopes[outer].module;
        let text = self.text(module);
        let (Some(name), Some(body)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("body"),
        ) else {
            return;
        };
        let name = &text[name.byte_range()];
        let at = self.functions.len();
        let scope = self.scope(Some(outer), module);
        let mut parameters = Vec::new();
        for p in node
            .child_by_field_name("parameters")
            .map(children)
            .unwrap_or_default()
        {
            let annotation = p.child_by_field_name("type");
            let default = p.child_by_field_name("value");
            let named = match p.kind() {
                "identifier" => Some(p),
                "typed_parameter" => children(p).first().copied(),
                _ => p.child_by_field_name("name"),
            };
            let Some(named) = named.filter(|n| n.kind() == "identifier") else {
                continue;
            };
            let named = &text[named.byte_range()];
            self.bind(scope, named, Bind::Parameter(at, parameters.len()));
            parameters.push(Parameter {
                name: named,
                annotation,
                default,
            });
        }
        let qualified = format!("{prefix}{name}");
        self.functions.push(Function {
            module,
            scope,
            outer,
            class,
            name,
            qualified: qualified.clone(),
            body,
            line: u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX),
            asynchronous: node.child(0).is_some_and(|c| c.kind() == "async"),
            parameters,
            returns: node.child_by_field_name("return_type"),
            decorators,
        });
        match class {
            Some(class) => {
                self.classes[class].methods.insert(name, at);
                for n in own(body) {
                    if n.kind() == "assignment"
                        && let Some(left) = n.child_by_field_name("left")
                        && let Some(right) = n.child_by_field_name("right")
                        && let Some(field) = text[left.byte_range()].strip_prefix("self.")
                    {
                        let field = &text[left.end_byte() - field.len()..left.end_byte()];
                        self.classes[class]
                            .assigned
                            .entry(field)
                            .or_default()
                            .push((right, scope));
                    }
                }
            }
            None => self.bind(outer, name, Bind::Function(at)),
        }
        self.declare(body, scope, None, &format!("{qualified}."));
    }

    fn class(&mut self, node: Node<'a>, outer: usize, prefix: &str) {
        let module = self.scopes[outer].module;
        let text = self.text(module);
        let (Some(name), Some(body)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("body"),
        ) else {
            return;
        };
        let name = &text[name.byte_range()];
        let at = self.classes.len();
        let bases = node
            .child_by_field_name("superclasses")
            .map(children)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| b.kind() != "keyword_argument")
            .collect();
        let fields = children(body)
            .into_iter()
            .filter(|s| s.kind() == "expression_statement")
            .filter_map(|s| children(s).first().copied())
            .filter(|a| a.kind() == "assignment")
            .filter_map(|a| {
                let left = a.child_by_field_name("left")?;
                (left.kind() == "identifier").then(|| {
                    (
                        &text[left.byte_range()],
                        a.child_by_field_name("type"),
                        a.child_by_field_name("right"),
                    )
                })
            })
            .collect();
        let qualified = format!("{prefix}{name}");
        self.classes.push(Class {
            module,
            outer,
            name,
            qualified: qualified.clone(),
            line: u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX),
            bases,
            methods: BTreeMap::new(),
            fields,
            assigned: BTreeMap::new(),
            body,
        });
        self.bind(outer, name, Bind::Class(at));
        for statement in children(body) {
            let (definition, decorators) = if statement.kind() == "decorated_definition" {
                (
                    statement.child_by_field_name("definition"),
                    children(statement)
                        .into_iter()
                        .filter(|c| c.kind() == "decorator")
                        .filter_map(|c| children(c).first().copied())
                        .collect(),
                )
            } else {
                (Some(statement), Vec::new())
            };
            if let Some(definition) = definition
                && definition.kind() == "function_definition"
            {
                let prefix = format!("{qualified}.");
                self.function(definition, outer, Some(at), &prefix, decorators);
            }
        }
    }

    /// The module or folder a written module path names, seen from `module`.
    fn locate(&self, module: usize, dots: usize, written: &str) -> Value {
        let here = self.modules[module].file.path.as_str();
        let rest = written.replace('.', "/");
        let at = |stem: &str| {
            self.paths
                .get(format!("{stem}.py").as_str())
                .or_else(|| self.paths.get(join(stem, "__init__.py").as_str()))
                .map(|m| Value::Module(*m))
        };
        let has_folder = |stem: &str| {
            let inside = format!("{stem}/");
            self.paths.keys().any(|p| p.starts_with(&inside))
        };
        let mut base = folder(here);
        if dots > 0 {
            for _ in 1..dots {
                base = folder(base);
            }
            let stem = join(base, &rest);
            return at(&stem).unwrap_or(Value::Folder(stem));
        }
        // An absolute path: from the nearest folder above that has it. A
        // package is not on the import path: `import jwt` in `services/jwt.py`
        // is the installed one.
        let package = |f: &str| self.paths.contains_key(join(f, "__init__.py").as_str());
        loop {
            if !package(base) {
                let stem = join(base, &rest);
                if let Some(found) = at(&stem) {
                    return found;
                }
                if has_folder(&stem) {
                    return Value::Folder(stem);
                }
            }
            if base.is_empty() {
                break;
            }
            base = folder(base);
        }
        // Elsewhere in the project, if only one place has it.
        let ends: Vec<&usize> = self
            .paths
            .iter()
            .filter(|(p, _)| {
                [format!("/{rest}.py"), format!("/{rest}/__init__.py")]
                    .iter()
                    .any(|end| {
                        p.strip_suffix(end.as_str())
                            .is_some_and(|top| !package(top))
                    })
            })
            .map(|(_, m)| m)
            .collect();
        match ends.as_slice() {
            [] => Value::External(written.to_owned()),
            [one] => Value::Module(**one),
            _ => Value::Unknown,
        }
    }

    /// `member` of what `value` stands for.
    pub fn member(&self, value: &Value, name: &str, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        match value {
            Value::Module(m) => {
                let scope = self.modules[*m].scope;
                if self.scopes[scope].names.contains_key(name) {
                    return self.lookup(scope, name, depth + 1);
                }
                let here = self.modules[*m].file.path.as_str();
                if here.ends_with("__init__.py") {
                    self.member(&Value::Folder(folder(here).to_owned()), name, depth + 1)
                } else {
                    Value::Unknown
                }
            }
            Value::Folder(f) => {
                let stem = join(f, name);
                self.paths
                    .get(format!("{stem}.py").as_str())
                    .or_else(|| self.paths.get(join(&stem, "__init__.py").as_str()))
                    .map_or_else(
                        || {
                            let inside = format!("{stem}/");
                            if self.paths.keys().any(|p| p.starts_with(&inside)) {
                                Value::Folder(stem.clone())
                            } else {
                                Value::Unknown
                            }
                        },
                        |m| Value::Module(*m),
                    )
            }
            Value::External(d) | Value::Made(d) => Value::External(format!("{d}.{name}")),
            Value::Class(c) => self
                .method(*c, name)
                .map_or_else(|| self.field(*c, name, depth + 1), Value::Function),
            Value::Instance(c, exact) => match self.method(*c, name) {
                Some(f) => Value::Function(f),
                None => {
                    let found = self.field(*c, name, depth + 1);
                    match found {
                        Value::Instance(c, e) => Value::Instance(c, e && *exact),
                        other => other,
                    }
                }
            },
            _ => Value::Unknown,
        }
    }

    /// The class and those it inherits from, nearest first.
    /// The value a name is bound to once, at the top of a module: of this one
    /// or of one of the project that is imported. None when anything may
    /// change it.
    pub fn constant(&self, scope: usize, node: Node<'a>) -> Option<(usize, Node<'a>)> {
        let node = bare(node);
        let (mut at, name) = match node.kind() {
            "identifier" => (scope, self.source(scope, node)),
            "attribute" => {
                let object = node.child_by_field_name("object")?;
                let name = node.child_by_field_name("attribute")?;
                let Value::Module(m) = self.eval(scope, object, 1) else {
                    return None;
                };
                (self.modules[m].scope, self.source(scope, name))
            }
            _ => return None,
        };
        for _ in 0..DEPTH {
            let Some(binds) = self.scopes[at].names.get(name) else {
                at = self.scopes[at].parent?;
                continue;
            };
            let module = self.scopes[at].module;
            return match binds[..] {
                [Bind::Value(value)] => {
                    let top = self.modules[module].scope == at;
                    let written = format!(".{name} =");
                    let changed = self.modules.iter().any(|m| m.file.text.contains(&written))
                        || self.text(module).contains(&format!("global {name}"));
                    (top && !changed).then_some((at, value))
                }
                [Bind::Import(dots, written, Some(member))] => {
                    let Value::Module(m) = self.locate(module, dots, written) else {
                        return None;
                    };
                    let inner = self.modules[m].scope;
                    match self.scopes[inner].names.get(member)?[..] {
                        [Bind::Value(value)] => Some((inner, value)),
                        _ => None,
                    }
                }
                _ => None,
            };
        }
        None
    }

    pub fn lineage(&self, class: usize) -> Vec<usize> {
        let mut found = vec![class];
        let mut at = 0;
        while at < found.len() && found.len() < 64 {
            let c = &self.classes[found[at]];
            for base in &c.bases {
                let base = subscripted(*base).map_or(*base, |(b, _)| b);
                if let Value::Class(b) = self.eval(c.outer, base, 1)
                    && !found.contains(&b)
                {
                    found.push(b);
                }
            }
            at += 1;
        }
        found
    }

    /// True if an installed class of that last name is inherited from.
    pub fn inherits(&self, class: usize, names: &[&str]) -> bool {
        self.lineage(class).iter().any(|c| {
            let c = &self.classes[*c];
            c.bases.iter().any(|base| {
                let base = subscripted(*base).map_or(*base, |(b, _)| b);
                matches!(self.eval(c.outer, base, 1), Value::External(d)
                    if names.contains(&d.rsplit('.').next().unwrap_or("")))
            })
        })
    }

    pub fn method(&self, class: usize, name: &str) -> Option<usize> {
        self.lineage(class)
            .iter()
            .find_map(|c| self.classes[*c].methods.get(name).copied())
    }

    /// A class below this one defines the method anew.
    pub fn overridden(&self, class: usize, name: &str) -> bool {
        (0..self.classes.len()).any(|c| {
            c != class
                && self.classes[c].methods.contains_key(name)
                && self.lineage(c).contains(&class)
        })
    }

    fn field(&self, class: usize, name: &str, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        for c in self.lineage(class) {
            let c = &self.classes[c];
            if let Some(values) = c.assigned.get(name) {
                let found: Vec<Value> = values
                    .iter()
                    .map(|(v, scope)| self.eval(*scope, *v, depth + 1))
                    .collect();
                return same(found);
            }
            if let Some((_, annotation, value)) = c.fields.iter().find(|f| f.0 == name) {
                if let Some(value) = value {
                    return self.eval(c.outer, *value, depth + 1);
                }
                if let Some(annotation) = annotation {
                    return self.typed(c.outer, *annotation, depth + 1);
                }
                return Value::Unknown;
            }
        }
        Value::Unknown
    }

    /// What an object annotated so is.
    pub fn typed(&self, scope: usize, annotation: Node<'a>, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        let node = bare(annotation);
        if let Some((base, args)) = subscripted(node) {
            let base = self.source(scope, base);
            let base = base.rsplit('.').next().unwrap_or(base);
            return match (base, args.first()) {
                ("Annotated" | "Optional", Some(first)) => self.typed(scope, *first, depth + 1),
                _ => Value::Unknown,
            };
        }
        match node.kind() {
            "binary_operator" | "union_type" => {
                let sides: Vec<Node<'a>> = children(node)
                    .into_iter()
                    .filter(|c| bare(*c).kind() != "none")
                    .collect();
                match sides.as_slice() {
                    [one] => self.typed(scope, *one, depth + 1),
                    _ => Value::Unknown,
                }
            }
            "string" => {
                let name = self.source(scope, node).trim_matches(['"', '\'']);
                let module = self.modules[self.scopes[scope].module].scope;
                match self.lookup(module, name, depth + 1) {
                    Value::Class(c) => Value::Instance(c, true),
                    _ => Value::Unknown,
                }
            }
            _ => match self.eval(scope, node, depth + 1) {
                // `Repo = Annotated[ItemRepo, Depends(repo)]`
                Value::Unknown => match self.alias(scope, node) {
                    Some((scope, written)) => self.typed(scope, written, depth + 1),
                    None => Value::Unknown,
                },
                Value::Class(c) => Value::Instance(c, true),
                Value::External(d) => Value::Made(d),
                _ => Value::Unknown,
            },
        }
    }

    /// The `Annotated[...]` behind an annotation, through aliases, with the
    /// scope its parts are written in.
    pub fn annotated(&self, scope: usize, annotation: Node<'a>) -> Option<(usize, Vec<Node<'a>>)> {
        let (mut scope, mut node) = (scope, bare(annotation));
        for _ in 0..DEPTH {
            if let Some((base, args)) = subscripted(node) {
                let base = self.source(scope, base);
                return match base.rsplit('.').next().unwrap_or(base) {
                    "Annotated" => Some((scope, args)),
                    "Optional" => {
                        node = bare(*args.first()?);
                        continue;
                    }
                    _ => None,
                };
            }
            (scope, node) = self.alias(scope, node)?;
            node = bare(node);
        }
        None
    }

    /// The value a name is bound to, where it is written.
    pub fn alias(&self, scope: usize, node: Node<'a>) -> Option<(usize, Node<'a>)> {
        let (scope, name) = match node.kind() {
            "identifier" => (scope, self.source(scope, node)),
            "attribute" => {
                let object = node.child_by_field_name("object")?;
                let Value::Module(m) = self.eval(scope, object, 1) else {
                    return None;
                };
                let name = node.child_by_field_name("attribute")?;
                (self.modules[m].scope, self.source(scope, name))
            }
            _ => return None,
        };
        let mut at = Some(scope);
        while let Some(s) = at {
            if let Some(binds) = self.scopes[s].names.get(name) {
                return match binds.as_slice() {
                    [Bind::Value(v)] => Some((s, *v)),
                    [Bind::Import(dots, module, Some(member))] => {
                        let from = self.locate(self.scopes[s].module, *dots, module);
                        let Value::Module(m) = from else { return None };
                        let inner = self.modules[m].scope;
                        match self.scopes[inner].names.get(member)?.as_slice() {
                            [Bind::Value(v)] => Some((inner, *v)),
                            _ => None,
                        }
                    }
                    _ => None,
                };
            }
            at = self.scopes[s].parent;
        }
        None
    }

    pub fn lookup(&self, scope: usize, name: &str, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        let mut at = Some(scope);
        while let Some(s) = at {
            if let Some(binds) = self.scopes[s].names.get(name) {
                let module = self.scopes[s].module;
                let found = binds
                    .iter()
                    .map(|bind| match *bind {
                        Bind::Function(f) => Value::Function(f),
                        Bind::Class(c) => Value::Class(c),
                        Bind::Import(dots, written, member) => {
                            let from = self.locate(module, dots, written);
                            match member {
                                Some(member) => self.member(&from, member, depth + 1),
                                None => from,
                            }
                        }
                        Bind::Value(v) => self.eval(s, v, depth + 1),
                        Bind::Parameter(f, p) => self.parameter(f, p, depth + 1),
                        Bind::Unknown => Value::Unknown,
                    })
                    .collect();
                return same(found);
            }
            at = self.scopes[s].parent;
        }
        // A builtin, or a name that is nowhere.
        Value::External(format!("builtins.{name}"))
    }

    fn parameter(&self, function: usize, at: usize, depth: usize) -> Value {
        let f = &self.functions[function];
        let p = &f.parameters[at];
        if at == 0
            && let Some(class) = f.class
        {
            match p.name {
                "self" => return Value::Instance(class, true),
                "cls" => return Value::Class(class),
                _ => {}
            }
        }
        let typed = p
            .annotation
            .map_or(Value::Unknown, |a| self.typed(f.outer, a, depth + 1));
        let app =
            matches!(&typed, Value::Made(d) if d.ends_with("FastAPI") || d.ends_with("APIRouter"));
        if !(app || p.annotation.is_none()) || depth > 6 {
            return typed;
        }
        // What the callers hand over, if they all hand over the same.
        let mut given = Vec::new();
        for (scope, call) in self.calls.get(f.name).into_iter().flatten() {
            let Some(called) = call.child_by_field_name("function") else {
                continue;
            };
            if self.eval(*scope, called, depth + 1) != Value::Function(function) {
                continue;
            }
            let (plain, named) = arguments(*call, self.text(self.scopes[*scope].module));
            if let Some(value) = named.get(p.name).or_else(|| plain.get(at)) {
                given.push(self.eval(*scope, *value, depth + 1));
            }
        }
        if given.is_empty() { typed } else { same(given) }
    }

    /// What an expression stands for.
    pub fn eval(&self, scope: usize, node: Node<'a>, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        let node = bare(node);
        match node.kind() {
            "identifier" => self.lookup(scope, self.source(scope, node), depth + 1),
            "attribute" => {
                let (Some(object), Some(name)) = (
                    node.child_by_field_name("object"),
                    node.child_by_field_name("attribute"),
                ) else {
                    return Value::Unknown;
                };
                let object = self.eval(scope, object, depth + 1);
                self.member(&object, self.source(scope, name), depth + 1)
            }
            "string" | "concatenated_string" | "binary_operator" => self
                .string(scope, node, depth + 1)
                .map_or(Value::Unknown, |(t, _)| Value::Text(t)),
            "call" => self.called(scope, node, depth + 1),
            "conditional_expression" => {
                let parts = children(node);
                match parts.as_slice() {
                    [a, _, b] => same(vec![
                        self.eval(scope, *a, depth + 1),
                        self.eval(scope, *b, depth + 1),
                    ]),
                    _ => Value::Unknown,
                }
            }
            _ => Value::Unknown,
        }
    }

    fn called(&self, scope: usize, call: Node<'a>, depth: usize) -> Value {
        let module = self.scopes[scope].module;
        let key = (module, call.start_byte());
        if self.routers.contains_key(&key) {
            return Value::Router(key.0, key.1);
        }
        let Some(function) = call.child_by_field_name("function") else {
            return Value::Unknown;
        };
        match self.eval(scope, function, depth + 1) {
            Value::Class(c) => Value::Instance(c, true),
            Value::External(d) | Value::Made(d) => Value::Made(d),
            Value::Function(f) => {
                let returned = self.returned(f, scope, call, depth + 1);
                if returned != Value::Unknown {
                    return returned;
                }
                let f = &self.functions[f];
                match f.returns.map(|r| self.typed(f.outer, r, depth + 1)) {
                    Some(Value::Instance(c, _)) => Value::Instance(c, false),
                    _ => Value::Unknown,
                }
            }
            _ => Value::Unknown,
        }
    }

    /// What a factory gives back: all its `return` lines must say the same.
    /// `a if flag else b` is decided by the value the call gives `flag`.
    pub fn returned(&self, function: usize, scope: usize, call: Node<'a>, depth: usize) -> Value {
        if depth > DEPTH {
            return Value::Unknown;
        }
        let f = &self.functions[function];
        let mut found = Vec::new();
        for node in own(f.body) {
            if node.kind() != "return_statement" {
                continue;
            }
            let Some(mut value) = children(node).first().copied() else {
                return Value::Unknown;
            };
            value = bare(value);
            if value.kind() == "conditional_expression"
                && let [a, test, b] = children(value).as_slice()
                && let Some(flag) = self.flag(function, scope, call, *test)
            {
                value = if flag { *a } else { *b };
            }
            match self.eval(f.scope, value, depth + 1) {
                v @ (Value::Function(_) | Value::Router(..) | Value::Instance(_, true)) => {
                    found.push(v);
                }
                _ => return Value::Unknown,
            }
        }
        same(found)
    }

    fn flag(&self, function: usize, scope: usize, call: Node<'a>, test: Node<'a>) -> Option<bool> {
        let f = &self.functions[function];
        let name = self.source(f.scope, test);
        let at = f.parameters.iter().position(|p| p.name == name)?;
        let (plain, named) = arguments(call, self.text(self.scopes[scope].module));
        let value = named
            .get(name)
            .or_else(|| plain.get(at))
            .copied()
            .or(f.parameters[at].default)?;
        match value.kind() {
            "true" => Some(true),
            "false" | "none" => Some(false),
            _ => None,
        }
    }

    /// A text that is fixed in the source, and whether a setting may change it.
    pub fn string(&self, scope: usize, node: Node<'a>, depth: usize) -> Option<(String, bool)> {
        if depth > DEPTH {
            return None;
        }
        let node = bare(node);
        match node.kind() {
            "string" => {
                let mut text = String::new();
                let mut changeable = false;
                for part in children(node) {
                    match part.kind() {
                        "string_content" => text.push_str(self.source(scope, part)),
                        "interpolation" => {
                            let inner = part.child_by_field_name("expression")?;
                            let (inner, c) = self.string(scope, inner, depth + 1)?;
                            text.push_str(&inner);
                            changeable |= c;
                        }
                        _ => {}
                    }
                }
                Some((text, changeable))
            }
            "concatenated_string" | "binary_operator" => {
                let mut text = String::new();
                let mut changeable = false;
                for part in children(node) {
                    let (part, c) = self.string(scope, part, depth + 1)?;
                    text.push_str(&part);
                    changeable |= c;
                }
                Some((text, changeable))
            }
            "identifier" => {
                let (scope, value) = self.alias(scope, node)?;
                self.string(scope, value, depth + 1)
            }
            "attribute" => {
                if let Some((scope, value)) = self.alias(scope, node) {
                    return self.string(scope, value, depth + 1);
                }
                let object = node.child_by_field_name("object")?;
                let name = node.child_by_field_name("attribute")?;
                let name = self.source(scope, name);
                let (class, instance) = match self.eval(scope, object, depth + 1) {
                    Value::Instance(c, _) => (c, true),
                    Value::Class(c) => (c, false),
                    _ => return None,
                };
                // A subclass with another default makes it uncertain.
                let mut found = Vec::new();
                for c in 0..self.classes.len() {
                    if c != class && !self.lineage(c).contains(&class) {
                        continue;
                    }
                    if let Some((_, _, Some(v))) =
                        self.classes[c].fields.iter().find(|f| f.0 == name)
                    {
                        found.push(self.string(self.classes[c].outer, *v, depth + 1)?.0);
                    }
                }
                if found.is_empty() {
                    let c = self
                        .lineage(class)
                        .into_iter()
                        .find(|c| self.classes[*c].fields.iter().any(|f| f.0 == name))?;
                    let (_, _, v) = self.classes[c].fields.iter().find(|f| f.0 == name)?;
                    found.push(self.string(self.classes[c].outer, (*v)?, depth + 1)?.0);
                }
                found.dedup();
                let changeable = instance && self.inherits(class, &["BaseSettings"]);
                (found.len() == 1).then(|| (found.remove(0), changeable))
            }
            _ => None,
        }
    }

    fn find_routers(&mut self) {
        // Twice: a subclass or an alias may need another router first.
        for _ in 0..2 {
            let mut found = Vec::new();
            for name in self.calls.values() {
                for (scope, call) in name {
                    let Some(function) = call.child_by_field_name("function") else {
                        continue;
                    };
                    let kind = match self.eval(*scope, function, 1) {
                        Value::External(d) if d.starts_with("fastapi.") => {
                            d.rsplit('.').next().and_then(|n| match n {
                                "FastAPI" => Some(true),
                                "APIRouter" => Some(false),
                                _ => None,
                            })
                        }
                        Value::Class(c) if self.inherits(c, &["FastAPI"]) => Some(true),
                        Value::Class(c) if self.inherits(c, &["APIRouter"]) => Some(false),
                        _ => None,
                    };
                    if let Some(app) = kind {
                        let key = (self.scopes[*scope].module, call.start_byte());
                        found.push((key, (app, *call, *scope)));
                    }
                }
            }
            self.routers.extend(found);
        }
    }
}

/// One value if all say the same, else unknown.
pub(super) fn same(mut found: Vec<Value>) -> Value {
    let Some(first) = found.pop() else {
        return Value::Unknown;
    };
    if found.iter().all(|v| *v == first) {
        first
    } else {
        Value::Unknown
    }
}
