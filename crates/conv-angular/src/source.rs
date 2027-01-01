//! The TypeScript of an app as parsed trees, and the few questions asked of them.

use std::collections::BTreeMap;

use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::Parser;
use oxc_span::SourceType;

/// Deepest chain of names, re-exports or `+` that is followed.
const DEPTH: usize = 20;

#[derive(Clone, Copy)]
pub(crate) enum Item<'a> {
    Class(&'a Class<'a>),
    Value(&'a Expression<'a>),
    Function(&'a Function<'a>),
}

pub(crate) struct File<'a> {
    pub path: &'a str,
    pub text: &'a str,
    /// The parser gave up or reported errors.
    pub broken: bool,
    pub items: BTreeMap<&'a str, Item<'a>>,
    /// Declared type name of a `const`.
    pub types: BTreeMap<&'a str, &'a str>,
    /// Local name to (specifier, exported name).
    imports: BTreeMap<&'a str, (String, String)>,
    /// `export * from`.
    stars: Vec<String>,
    /// `export { a as b } from`.
    reexports: BTreeMap<String, (String, String)>,
    pub default_name: Option<&'a str>,
    pub default_value: Option<&'a Expression<'a>>,
    pub statements: &'a [Statement<'a>],
}

impl File<'_> {
    pub fn line(&self, at: u32) -> u32 {
        let before = self.text.as_bytes().iter().take(at as usize);
        1 + before.filter(|b| **b == b'\n').count() as u32
    }

    pub fn imported_from(&self, name: &str) -> Option<&str> {
        self.imports.get(name).map(|(from, _)| from.as_str())
    }
}

/// Where a name leads.
pub(crate) enum Found<'a> {
    /// Declared in the project: (file, name).
    Own(usize, &'a str),
    /// From a package: (specifier, name).
    Package(String, String),
    Lost,
}

pub(crate) struct Sources<'a> {
    pub files: Vec<File<'a>>,
    by_path: BTreeMap<&'a str, usize>,
}

fn declare<'a>(file: &mut File<'a>, declaration: &'a Declaration<'a>) {
    match declaration {
        Declaration::ClassDeclaration(c) => {
            if let Some(id) = &c.id {
                file.items.insert(id.name.as_str(), Item::Class(c));
            }
        }
        Declaration::FunctionDeclaration(f) => {
            if let Some(id) = &f.id {
                file.items.insert(id.name.as_str(), Item::Function(f));
            }
        }
        Declaration::VariableDeclaration(v) => variables(file, v),
        _ => {}
    }
}

fn variables<'a>(file: &mut File<'a>, v: &'a VariableDeclaration<'a>) {
    for d in &v.declarations {
        let BindingPattern::BindingIdentifier(id) = &d.id else {
            continue;
        };
        if let Some(init) = &d.init {
            file.items.insert(id.name.as_str(), Item::Value(init));
        }
        if let Some(t) = &d.type_annotation
            && let Some(name) = type_name(&t.type_annotation)
        {
            file.types.insert(id.name.as_str(), name);
        }
    }
}

/// `Routes`, `Route` of `Route[]`, `HttpInterceptorFn`.
pub(crate) fn type_name<'a>(t: &'a TSType<'a>) -> Option<&'a str> {
    match t {
        TSType::TSTypeReference(r) => match &r.type_name {
            TSTypeName::IdentifierReference(i) => Some(i.name.as_str()),
            _ => None,
        },
        TSType::TSArrayType(a) => type_name(&a.element_type),
        _ => None,
    }
}

impl<'a> Sources<'a> {
    pub fn parse(allocator: &'a Allocator, texts: &[(&'a str, &'a str)]) -> Self {
        let mut files = Vec::new();
        for &(path, text) in texts {
            let parsed = Parser::new(allocator, text, SourceType::ts()).parse();
            let broken = !parsed.diagnostics.is_empty();
            let program = &*allocator.alloc(parsed.program);
            let mut file = File {
                path,
                text,
                broken,
                items: BTreeMap::new(),
                types: BTreeMap::new(),
                imports: BTreeMap::new(),
                stars: Vec::new(),
                reexports: BTreeMap::new(),
                default_name: None,
                default_value: None,
                statements: &program.body,
            };
            for statement in &program.body {
                Self::statement(&mut file, statement);
            }
            files.push(file);
        }
        let by_path = files.iter().enumerate().map(|(i, f)| (f.path, i)).collect();
        Self { files, by_path }
    }

    fn statement(file: &mut File<'a>, statement: &'a Statement<'a>) {
        match statement {
            Statement::ImportDeclaration(i) => {
                let from = i.source.value.display().to_string();
                for s in i.specifiers.iter().flatten() {
                    let (local, exported) = match s {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => {
                            (s.local.name.as_str(), s.imported.name().to_string())
                        }
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                            (s.local.name.as_str(), "default".to_owned())
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                            (s.local.name.as_str(), "*".to_owned())
                        }
                    };
                    file.imports.insert(local, (from.clone(), exported));
                }
            }
            Statement::ClassDeclaration(c) => {
                if let Some(id) = &c.id {
                    file.items.insert(id.name.as_str(), Item::Class(c));
                }
            }
            Statement::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    file.items.insert(id.name.as_str(), Item::Function(f));
                }
            }
            Statement::VariableDeclaration(v) => variables(file, v),
            Statement::ExportDeclaration(e) => declare(file, &e.declaration),
            Statement::ExportFromDeclaration(e) => {
                for s in &e.specifiers {
                    file.reexports.insert(
                        s.exported.name().to_string(),
                        (
                            e.source.value.display().to_string(),
                            s.local.name().to_string(),
                        ),
                    );
                }
            }
            Statement::ExportAllDeclaration(e) => {
                file.stars.push(e.source.value.display().to_string())
            }
            Statement::ExportDefaultDeclaration(e) => match &e.declaration {
                ExportDefaultDeclarationKind::ClassDeclaration(c) => {
                    if let Some(id) = &c.id {
                        file.items.insert(id.name.as_str(), Item::Class(c));
                        file.default_name = Some(id.name.as_str());
                    }
                }
                other => match other.as_expression() {
                    Some(Expression::Identifier(i)) => file.default_name = Some(i.name.as_str()),
                    value => file.default_value = value,
                },
            },
            _ => {}
        }
    }

    /// The file a relative specifier names. Path aliases of `tsconfig` are not followed.
    pub fn module(&self, from: usize, specifier: &str) -> Option<usize> {
        if !specifier.starts_with('.') {
            return None;
        }
        let mut parts: Vec<&str> = self.files[from].path.split('/').collect();
        parts.pop();
        for part in specifier.split('/') {
            match part {
                "." | "" => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        let path = parts.join("/");
        [format!("{path}.ts"), format!("{path}/index.ts"), path]
            .iter()
            .find_map(|p| self.by_path.get(p.as_str()).copied())
    }

    /// What `name` of a file leads to.
    pub fn resolve(&self, file: usize, name: &str) -> Found<'a> {
        if let Some((&own, _)) = self.files[file].items.get_key_value(name) {
            return Found::Own(file, own);
        }
        match self.files[file].imports.get(name) {
            Some((from, exported)) => match self.module(file, from) {
                Some(target) => self.exported(target, exported, 0),
                None if from.starts_with('.') => Found::Lost,
                None => Found::Package(from.clone(), exported.clone()),
            },
            None => Found::Lost,
        }
    }

    /// What a module exports under a name; `default` for the default export.
    pub fn exported(&self, file: usize, name: &str, depth: usize) -> Found<'a> {
        let f = &self.files[file];
        let name = match (name, f.default_name) {
            ("default", Some(n)) => n,
            _ => name,
        };
        if let Some((&own, _)) = f.items.get_key_value(name) {
            return Found::Own(file, own);
        }
        if depth > DEPTH {
            return Found::Lost;
        }
        if let Some((from, local)) = f.reexports.get(name) {
            return match self.module(file, from) {
                Some(target) => self.exported(target, local, depth + 1),
                None => Found::Package(from.clone(), local.clone()),
            };
        }
        if f.imports.contains_key(name) && depth == 0 {
            return self.resolve(file, name);
        }
        for star in &f.stars {
            if let Some(target) = self.module(file, star)
                && let found @ Found::Own(..) = self.exported(target, name, depth + 1)
            {
                return found;
            }
        }
        Found::Lost
    }

    pub fn item(&self, file: usize, name: &str) -> Option<Item<'a>> {
        self.files[file].items.get(name).copied()
    }

    /// The constant a name stands for, with the file it is in.
    pub fn value(&self, file: usize, name: &str) -> Option<(usize, &'a Expression<'a>)> {
        match self.resolve(file, name) {
            Found::Own(at, name) => match self.item(at, name)? {
                Item::Value(v) => Some((at, v)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The texts an expression can stand for. `{}` is a part not known here.
    pub fn texts(
        &self,
        file: usize,
        class: Option<&'a Class<'a>>,
        expression: &'a Expression<'a>,
        depth: usize,
    ) -> Vec<String> {
        let unknown = || vec!["{}".to_owned()];
        if depth > DEPTH {
            return unknown();
        }
        let next = |e| self.texts(file, class, e, depth + 1);
        let joined = |a: Vec<String>, b: Vec<String>| -> Vec<String> {
            let all = a
                .iter()
                .flat_map(|x| b.iter().map(move |y| format!("{x}{y}")));
            all.take(8).map(|t| t.chars().take(400).collect()).collect()
        };
        match expression.get_inner_expression() {
            Expression::StringLiteral(s) => vec![s.value.display().to_string()],
            Expression::TemplateLiteral(t) => {
                let mut all = vec![String::new()];
                for (i, quasi) in t.quasis.iter().enumerate() {
                    all = joined(all, vec![quasi.value.raw.to_string()]);
                    if let Some(e) = t.expressions.get(i) {
                        all = joined(all, next(e));
                    }
                }
                all
            }
            Expression::BinaryExpression(b) if b.operator.as_str() == "+" => {
                joined(next(&b.left), next(&b.right))
            }
            Expression::ConditionalExpression(c) => {
                let mut all = next(&c.consequent);
                all.extend(next(&c.alternate));
                all.dedup();
                all
            }
            Expression::Identifier(i) => match self.value(file, &i.name) {
                Some((at, v)) => self.texts(at, None, v, depth + 1),
                None => unknown(),
            },
            Expression::StaticMemberExpression(m) => {
                let property = m.property.name.as_str();
                match &m.object {
                    Expression::ThisExpression(_) => class
                        .and_then(|c| field(c, property))
                        .map_or_else(unknown, next),
                    Expression::Identifier(object) => match self.value(file, &object.name) {
                        Some((at, v)) => match v.get_inner_expression() {
                            Expression::ObjectExpression(o) => prop(o, property)
                                .map_or_else(unknown, |v| self.texts(at, None, v, depth + 1)),
                            _ => unknown(),
                        },
                        None => unknown(),
                    },
                    _ => unknown(),
                }
            }
            _ => unknown(),
        }
    }
}

pub(crate) fn key<'a>(key: &PropertyKey<'a>) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(i) => Some(i.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(s.value.display().to_string()),
        _ => None,
    }
}

pub(crate) fn prop<'a>(o: &'a ObjectExpression<'a>, name: &str) -> Option<&'a Expression<'a>> {
    o.properties.iter().find_map(|p| match p {
        ObjectPropertyKind::ObjectProperty(p) if key(&p.key).as_deref() == Some(name) => {
            Some(&p.value)
        }
        _ => None,
    })
}

pub(crate) fn text_of(e: &Expression<'_>) -> Option<String> {
    match e {
        Expression::StringLiteral(s) => Some(s.value.display().to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
            Some(t.quasis.iter().map(|q| q.value.raw.as_str()).collect())
        }
        _ => None,
    }
}

/// The value of a class property.
fn field<'a>(class: &'a Class<'a>, name: &str) -> Option<&'a Expression<'a>> {
    class.body.body.iter().find_map(|e| match e {
        ClassElement::PropertyDefinition(p) if key(&p.key).as_deref() == Some(name) => {
            p.value.as_ref()
        }
        _ => None,
    })
}
