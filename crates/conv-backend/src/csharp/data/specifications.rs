//! Ardalis specification classes (row 3028). The package applies what a
//! specification's constructor writes to the `DbSet`, so each repository call
//! is written here as that very chain: one method on the made repository class
//! per (specification constructor, call). The ordinary rules then convert it.
//!
//! The index finds a declaration by its bytes, so a calling method keeps its
//! length: the specification variable goes, and the call gets shorter.
//! Anything not known here is left as written (the caller is then not
//! converted) and the reason is noted.

use std::collections::BTreeMap;

use tree_sitter::{Node, Parser};

use super::read::{all, children, text};

const CALLS: [&str; 6] = [
    "ListAsync",
    "CountAsync",
    "AnyAsync",
    "FirstOrDefaultAsync",
    "SingleOrDefaultAsync",
    "GetByIdAsync",
];

/// A repository over the package: the made class of one `E`.
struct Repo {
    class: String,
    element: String,
    path: String,
    interfaces: Vec<(String, String)>,
    /// The type of the context its constructor hands to the package.
    context: String,
    /// The methods written so far, by their body: (name, signature, method).
    methods: Vec<(String, String, String)>,
}

struct Spec<'t> {
    node: Node<'t>,
    source: &'t str,
}

fn name_of<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    node.child_by_field_name("name")
        .map_or("", |n| text(n, source))
}

fn kids<'t>(node: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    children(node)
        .into_iter()
        .filter(|c| c.kind() == kind)
        .collect()
}

fn bases<'s>(node: Node<'_>, source: &'s str) -> Vec<(&'s str, Vec<&'s str>)> {
    kids(node, "base_list")
        .into_iter()
        .flat_map(children)
        .map(|b| {
            let written = text(b, source);
            let written = written.split('(').next().unwrap_or(written).trim();
            let (head, args) = written.split_once('<').unwrap_or((written, ""));
            let head = head.rsplit('.').next().unwrap_or(head).trim();
            let args = args.strip_suffix('>').map_or_else(Vec::new, |a| {
                a.split(',')
                    .map(|a| a.trim().rsplit('.').next().unwrap_or(a))
                    .collect()
            });
            (head, args)
        })
        .collect()
}

fn parse(parser: &mut Parser, source: &str) -> Option<tree_sitter::Tree> {
    parser.parse(source, None)
}

/// Rewrites `texts` (and adds to it) and gives why a call was left as written.
pub(super) fn desugar(
    sources: &[(&str, &str)],
    texts: &mut BTreeMap<String, String>,
    made: &[(String, String, String)],
) -> Vec<String> {
    let mut notes = Vec::new();
    if !sources
        .iter()
        .any(|(_, t)| t.contains("Ardalis.Specification"))
    {
        return notes;
    }
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return notes;
    }
    let whole: Vec<(&str, String)> = sources
        .iter()
        .map(|(path, t)| {
            (
                *path,
                texts.get(*path).map_or(*t, String::as_str).to_owned(),
            )
        })
        .collect();
    let trees: Vec<tree_sitter::Tree> = whole
        .iter()
        .filter_map(|(_, t)| parse(&mut parser, t))
        .collect();
    if trees.len() != whole.len() {
        return notes;
    }

    let mut types: BTreeMap<&str, Vec<(Node<'_>, &str)>> = BTreeMap::new();
    let mut repos: Vec<Repo> = Vec::new();
    let mut specs: BTreeMap<&str, Spec<'_>> = BTreeMap::new();
    let mut derived: Vec<&str> = Vec::new();
    for ((path, source), tree) in whole.iter().zip(&trees) {
        for node in all(tree.root_node()) {
            if !matches!(
                node.kind(),
                "class_declaration" | "record_declaration" | "interface_declaration"
            ) {
                continue;
            }
            let name = name_of(node, source);
            types.entry(name).or_default().push((node, source));
            for (head, args) in bases(node, source) {
                derived.push(head);
                if head == "Specification" && node.kind() == "class_declaration" {
                    specs.insert(name, Spec { node, source });
                }
                if head == "RepositoryBase"
                    && let [element] = args.as_slice()
                    && made.iter().any(|m| m.2 == name)
                {
                    match context_of(node, source) {
                        Some(context) => repos.push(Repo {
                            class: name.to_owned(),
                            element: (*element).to_owned(),
                            path: (*path).to_owned(),
                            interfaces: Vec::new(),
                            context,
                            methods: Vec::new(),
                        }),
                        None => notes.push(format!(
                            "{name}: the repository does more than hand its context to the package"
                        )),
                    }
                }
            }
        }
    }
    if types.contains_key("Specification") || types.contains_key("RepositoryBase") {
        return notes;
    }
    // One declaration is read (row 3043): another part of a `partial` class may
    // override a method or filter rows, so none of a split one is rewritten.
    let split = |name: &str| types.get(name).is_some_and(|found| found.len() > 1);
    repos.retain(|r| {
        let template = made.iter().find(|m| m.2 == r.class).map(|m| m.0.as_str());
        let whole = !split(&r.class) && !template.is_some_and(split);
        if !whole {
            notes.push(format!(
                "{}: the repository is declared in more than one part",
                r.class
            ));
        }
        whole
    });
    specs.retain(|name, _| {
        if split(name) {
            notes.push(format!(
                "{name}: the specification is declared in more than one part"
            ));
        }
        !split(name)
    });
    for (name, found) in &types {
        for (node, source) in found {
            let over = bases(*node, source);
            if node.kind() == "interface_declaration"
                && let Some((_, args)) = over
                    .iter()
                    .find(|(head, _)| matches!(*head, "IRepositoryBase" | "IReadRepositoryBase"))
                && let [element] = args.as_slice()
                && let Some((path, _)) = whole
                    .iter()
                    .find(|(_, t)| std::ptr::eq(t.as_str(), *source))
            {
                for repo in repos.iter_mut().filter(|r| r.element == *element) {
                    repo.interfaces
                        .push(((*name).to_owned(), (*path).to_owned()));
                }
            }
        }
    }

    // (path, start, end, new text) of the calling methods
    let mut edits: Vec<(usize, usize, usize, String)> = Vec::new();
    let mut count = 0;
    for (file, ((path, source), tree)) in whole.iter().zip(&trees).enumerate() {
        let original = sources[file].1.len();
        for method in all(tree.root_node()) {
            if method.kind() != "method_declaration" || method.end_byte() > original {
                continue;
            }
            conv_core::stop::point();
            let mut calls = Calls {
                source,
                method,
                types: &types,
                specs: &specs,
                derived: &derived,
                repos: &mut repos,
                made,
                count: &mut count,
                why: Vec::new(),
            };
            let changed = calls.rewrite();
            for why in calls.why {
                notes.push(format!("{path}: {}: {why}", name_of(method, source)));
            }
            if let Some(changed) = changed {
                edits.push((file, method.start_byte(), method.end_byte(), changed));
            }
        }
    }

    let mut out: Vec<String> = whole.iter().map(|(_, t)| t.clone()).collect();
    // The made classes and interfaces stand after the original text, so they
    // may grow; from the end, so the earlier places stay true.
    let mut grown: Vec<(usize, usize, usize, String)> = Vec::new();
    for repo in &repos {
        if repo.methods.is_empty() {
            continue;
        }
        let methods: String = repo.methods.iter().map(|m| m.2.as_str()).collect();
        if let Some(file) = whole.iter().position(|(p, _)| *p == repo.path)
            && let Some((node, _)) = types.get(repo.class.as_str()).and_then(|t| t.first())
        {
            let source = &whole[file].1;
            let written = text(*node, source);
            let head = written.split('{').next().unwrap_or(written);
            let head = head.replace(&format!("RepositoryBase<{}>,", repo.element), "");
            let head = head.replace(&format!(": RepositoryBase<{}>", repo.element), "");
            let context = &repo.context;
            let class = &repo.class;
            grown.push((
                file,
                node.start_byte(),
                node.end_byte(),
                format!(
                    "{head}{{\n    private readonly {context} conv_context;\n    public {class}({context} dbContext)\n    {{\n        conv_context = dbContext;\n    }}\n{methods}}}"
                ),
            ));
        }
        for (name, path) in &repo.interfaces {
            if let Some(file) = whole.iter().position(|(p, _)| p == path)
                && let Some((node, _)) = types.get(name.as_str()).and_then(|t| t.first())
                && node.end_byte() > sources[file].1.len()
            {
                let signatures: String = repo.methods.iter().map(|m| m.1.as_str()).collect();
                let written = text(*node, &whole[file].1).trim_end().trim_end_matches(';');
                let written = match written.strip_suffix('}') {
                    Some(open) => format!("{open}{signatures}}}"),
                    None => format!("{written}\n{{\n{signatures}}}"),
                };
                grown.push((file, node.start_byte(), node.end_byte(), written));
            }
        }
    }
    edits.extend(grown);
    edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
    for (file, start, end, new) in edits {
        out[file].replace_range(start..end, &new);
    }
    for ((path, before), after) in whole.iter().zip(out) {
        if *before != after {
            texts.insert((*path).to_owned(), after);
        }
    }
    notes
}

/// `Name(C context) : base(context) { }` and no other member: `C`.
fn context_of(class: Node<'_>, source: &str) -> Option<String> {
    let body = class.child_by_field_name("body")?;
    let members: Vec<Node<'_>> = children(body)
        .into_iter()
        .filter(|m| m.kind() != "comment")
        .collect();
    let [constructor] = members.as_slice() else {
        return None;
    };
    (constructor.kind() == "constructor_declaration").then_some(())?;
    (children(constructor.child_by_field_name("body")?).is_empty()).then_some(())?;
    let parameters = children(constructor.child_by_field_name("parameters")?);
    let [parameter] = parameters.as_slice() else {
        return None;
    };
    let given = kids(*constructor, "constructor_initializer");
    let given = text(*given.first()?, source).replace(' ', "");
    (given == format!(":base({})", name_of(*parameter, source))).then_some(())?;
    Some(text(parameter.child_by_field_name("type")?, source).to_owned())
}

struct Calls<'a, 't> {
    source: &'t str,
    method: Node<'t>,
    types: &'a BTreeMap<&'t str, Vec<(Node<'t>, &'t str)>>,
    specs: &'a BTreeMap<&'t str, Spec<'t>>,
    derived: &'a [&'t str],
    repos: &'a mut Vec<Repo>,
    made: &'a [(String, String, String)],
    count: &'a mut usize,
    why: Vec<String>,
}

/// One `repository.Call(..)` of the method.
struct Call<'t> {
    /// From the method's name to the closing bracket.
    start: usize,
    end: usize,
    name: &'t str,
    repo: usize,
    arguments: Vec<Node<'t>>,
}

/// A parameter of a specification's constructor.
struct Param<'t> {
    name: &'t str,
    ty: &'t str,
    listed: bool,
}

fn value(argument: Node<'_>) -> Option<Node<'_>> {
    children(argument).into_iter().last()
}

impl<'t> Calls<'_, 't> {
    fn say(&self, node: Node<'t>) -> &'t str {
        text(node, self.source)
    }

    /// The type written for a name the method reads.
    fn declared(&self, name: &str) -> Option<&'t str> {
        let typed = |node: Node<'t>| node.child_by_field_name("type").map(|t| self.say(t));
        for node in all(self.method) {
            if node.kind() == "parameter" && name_of(node, self.source) == name {
                return typed(node);
            }
            if node.kind() == "variable_declaration"
                && kids(node, "variable_declarator")
                    .iter()
                    .any(|d| name_of(*d, self.source) == name)
            {
                return typed(node).filter(|t| *t != "var");
            }
        }
        let mut class = self.method.parent();
        while let Some(at) = class {
            if at.kind() == "class_declaration" {
                break;
            }
            class = at.parent();
        }
        let class = class?;
        let primary = kids(class, "parameter_list").into_iter().flat_map(children);
        for node in primary {
            if name_of(node, self.source) == name {
                return typed(node);
            }
        }
        for member in children(class.child_by_field_name("body")?) {
            if member.kind() == "property_declaration" && name_of(member, self.source) == name {
                return typed(member);
            }
            if member.kind() == "field_declaration" {
                for list in kids(member, "variable_declaration") {
                    if kids(list, "variable_declarator")
                        .iter()
                        .any(|d| name_of(*d, self.source) == name)
                    {
                        return typed(list);
                    }
                }
            }
        }
        None
    }

    fn repo_of(&self, receiver: Node<'t>) -> Option<usize> {
        let written = self.say(receiver);
        let written = written.strip_prefix("this.").unwrap_or(written);
        let ty = self.declared(written)?;
        let (head, rest) = ty.trim().split_once('<')?;
        let element = rest.strip_suffix('>')?;
        let element = element.rsplit('.').next().unwrap_or(element);
        let head = head.rsplit('.').next().unwrap_or(head);
        let class = &self.made.iter().find(|m| m.0 == head && m.1 == element)?.2;
        self.repos.iter().position(|r| {
            r.element == element
                && (r.class == *class || r.interfaces.iter().any(|i| i.0 == *class))
        })
    }

    fn found(&self) -> Vec<Call<'t>> {
        all(self.method)
            .into_iter()
            .filter(|n| n.kind() == "invocation_expression")
            .filter_map(|node| {
                let function = node.child_by_field_name("function")?;
                (function.kind() == "member_access_expression").then_some(())?;
                let name = function.child_by_field_name("name")?;
                CALLS.contains(&self.say(name)).then_some(())?;
                let repo = self.repo_of(function.child_by_field_name("expression")?)?;
                let list = node.child_by_field_name("arguments")?;
                Some(Call {
                    start: name.start_byte(),
                    end: node.end_byte(),
                    name: self.say(name),
                    repo,
                    arguments: children(list)
                        .into_iter()
                        .filter(|a| a.kind() == "argument")
                        .collect(),
                })
            })
            .collect()
    }

    fn is_token(&self, argument: Node<'t>) -> bool {
        value(argument).is_some_and(|v| {
            v.kind() == "identifier"
                && self
                    .declared(self.say(v))
                    .is_some_and(|t| t.trim_end_matches('?').ends_with("CancellationToken"))
        })
    }

    /// The method with every call this can write, or `None`.
    fn rewrite(&mut self) -> Option<String> {
        let calls = self.found();
        if calls.is_empty() {
            return None;
        }
        // (start, end, new text) inside the method
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut variables: BTreeMap<&str, Vec<Call<'t>>> = BTreeMap::new();
        for call in calls {
            let mut arguments = call.arguments.clone();
            if arguments.last().is_some_and(|a| self.is_token(*a)) {
                arguments.pop();
            }
            let written = match arguments.as_slice() {
                [] if matches!(call.name, "ListAsync" | "CountAsync" | "AnyAsync") => {
                    Some(self.plain(&call, None))
                }
                [only] if call.name == "GetByIdAsync" => Some(self.plain(&call, value(*only))),
                [only] if call.name != "GetByIdAsync" => match value(*only) {
                    Some(v) if v.kind() == "object_creation_expression" => {
                        Some(self.specified(&call, v, false))
                    }
                    Some(v) if v.kind() == "identifier" => {
                        variables.entry(self.say(v)).or_default().push(call);
                        continue;
                    }
                    _ => Some(Err(
                        "the specification is not made where it is used".to_owned()
                    )),
                },
                _ => Some(Err(format!("this form of {} is not read", call.name))),
            };
            match written {
                Some(Ok(new)) => edits.push((call.start, call.end, new)),
                Some(Err(why)) => self.why.push(why),
                None => {}
            }
        }
        for (variable, calls) in variables {
            match self.held(variable, &calls) {
                Ok(more) => edits.extend(more),
                Err(why) => self.why.push(why),
            }
        }
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let (from, to) = (self.method.start_byte(), self.method.end_byte());
        let mut new = self.source[from..to].to_owned();
        for (start, end, text) in edits {
            new.replace_range(start - from..end - from, &text);
        }
        if new.len() > to - from {
            self.why
                .push("the specification is used too often to be written at each call".to_owned());
            return None;
        }
        // Before the closing brace or `;`.
        let at = new.len() - 1;
        let pad = " ".repeat(to - from - new.len());
        new.insert_str(at, &pad);
        Some(new)
    }

    /// `var spec = new S(..);` whose every use is a repository call.
    fn held(
        &mut self,
        variable: &str,
        calls: &[Call<'t>],
    ) -> Result<Vec<(usize, usize, String)>, String> {
        let declarators: Vec<Node<'t>> = all(self.method)
            .into_iter()
            .filter(|n| n.kind() == "variable_declarator" && name_of(*n, self.source) == variable)
            .collect();
        let not_here = || format!("`{variable}` is not one specification made in this method");
        let [declarator] = declarators.as_slice() else {
            return Err(not_here());
        };
        let made = children(*declarator)
            .into_iter()
            .last()
            .filter(|m| m.kind() == "object_creation_expression")
            .ok_or_else(not_here)?;
        let statement = declarator
            .parent()
            .filter(|list| kids(*list, "variable_declarator").len() == 1)
            .and_then(|list| list.parent())
            .filter(|s| s.kind() == "local_declaration_statement")
            .ok_or_else(not_here)?;
        let uses = all(self.method)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && self.say(*n) == variable)
            .filter(|n| n.parent() != Some(*declarator))
            .count();
        if uses != calls.len() {
            return Err(format!(
                "`{variable}` is used for more than repository calls (changed or evaluated in memory)"
            ));
        }
        self.stable(made)?;
        let mut edits = Vec::new();
        for call in calls {
            edits.push((call.start, call.end, self.specified(call, made, true)?));
        }
        let lines = "\n".repeat(self.say(statement).matches('\n').count());
        edits.push((statement.start_byte(), statement.end_byte(), lines));
        Ok(edits)
    }

    /// The arguments read at the call give what they gave at the declaration.
    fn stable(&self, made: Node<'t>) -> Result<(), String> {
        let list = made.child_by_field_name("arguments");
        let read: Vec<&str> = list
            .into_iter()
            .flat_map(all)
            .filter(|n| n.kind() == "identifier")
            .map(|n| self.say(n))
            .collect();
        let root = |node: Node<'t>| {
            let written = self.say(node);
            written.split(['.', '[', '?']).next().unwrap_or(written)
        };
        let again = list.is_some_and(|l| {
            !kids(l, "argument")
                .into_iter()
                .filter_map(value)
                .all(|v| self.pure(v))
        });
        if again {
            return Err("an argument of the specification runs code".to_owned());
        }
        for node in all(self.method) {
            let target = match node.kind() {
                "assignment_expression" => node.child_by_field_name("left"),
                "prefix_unary_expression" | "postfix_unary_expression"
                    if self.say(node).starts_with("++")
                        || self.say(node).starts_with("--")
                        || self.say(node).ends_with("++")
                        || self.say(node).ends_with("--") =>
                {
                    node.named_child(0)
                }
                "argument" => {
                    let by_reference = node
                        .child(0)
                        .is_some_and(|c| matches!(c.kind(), "ref" | "out"));
                    // An object handed to a call may be changed by it.
                    value(node).filter(|v| {
                        by_reference
                            || v.kind() == "identifier"
                                && all(self.method).iter().any(|m| {
                                    m.kind() == "member_access_expression"
                                        && m.child_by_field_name("expression")
                                            .is_some_and(|e| self.say(e) == self.say(*v))
                                        && list.is_some_and(|l| {
                                            l.start_byte() <= m.start_byte()
                                                && m.end_byte() <= l.end_byte()
                                        })
                                })
                    })
                }
                _ => None,
            };
            if target.is_some_and(|t| read.contains(&root(t))) {
                return Err("a value the specification was made with may change".to_owned());
            }
        }
        Ok(())
    }

    /// `ListAsync()`, `CountAsync()`, `AnyAsync()` and `GetByIdAsync(id)`.
    fn plain(&mut self, call: &Call<'t>, id: Option<Node<'t>>) -> Result<String, String> {
        let element = self.repos[call.repo].element.clone();
        let set = format!("conv_context.Set<{element}>()");
        let (returns, chain) = match call.name {
            "ListAsync" => (format!("List<{element}>"), format!("{set}.ToListAsync()")),
            "CountAsync" => ("int".to_owned(), format!("{set}.CountAsync()")),
            "AnyAsync" => ("bool".to_owned(), format!("{set}.AnyAsync()")),
            _ => {
                let ty = self
                    .property(&element, "Id", 0)
                    .ok_or_else(|| format!("`{element}` has no `Id` to find it by"))?;
                let id = id.ok_or_else(|| "no id".to_owned())?;
                let name = self.write(
                    call.repo,
                    &format!("{element}?"),
                    &format!("{ty} id"),
                    &format!("{set}.FindAsync(id)"),
                );
                return Ok(format!("{name}({})", self.say(id)));
            }
        };
        let name = self.write(call.repo, &returns, "", &chain);
        Ok(format!("{name}()"))
    }

    /// The written type of a property of a class or of its bases.
    fn property(&self, class: &str, property: &str, depth: usize) -> Option<String> {
        let [(node, source)] = self.types.get(class)?.as_slice() else {
            return None;
        };
        let body = node.child_by_field_name("body")?;
        for member in children(body) {
            if member.kind() == "property_declaration" && name_of(member, source) == property {
                return member
                    .child_by_field_name("type")
                    .map(|t| text(t, source).to_owned());
            }
        }
        if depth > 6 {
            return None;
        }
        bases(*node, source)
            .iter()
            .find_map(|(base, _)| self.property(base, property, depth + 1))
    }

    /// The method of this body on the repository, written once; its name.
    fn write(&mut self, repo: usize, returns: &str, parameters: &str, chain: &str) -> String {
        let body = format!("({parameters})\n    {{\n        return await {chain};\n    }}\n");
        let held = &self.repos[repo].methods;
        if let Some((name, ..)) = held
            .iter()
            .find(|(name, _, method)| method.ends_with(&format!("{name}{body}")))
        {
            return name.clone();
        }
        let name = format!("Sq{}", *self.count);
        *self.count += 1;
        let signature = format!("    Task<{returns}> {name}({parameters});\n");
        let method = format!("    public async Task<{returns}> {name}{body}");
        self.repos[repo]
            .methods
            .push((name.clone(), signature, method));
        name
    }

    /// The written type of an argument, where the text says it.
    fn typed(&self, node: Node<'t>) -> Option<String> {
        match node.kind() {
            "integer_literal" => Some("int".to_owned()),
            "string_literal" => Some("string".to_owned()),
            "identifier" => self.declared(self.say(node)).map(str::to_owned),
            "member_access_expression" => {
                let holder = self.typed(node.child_by_field_name("expression")?)?;
                let name = self.say(node.child_by_field_name("name")?);
                self.property(holder.trim_end_matches('?'), name, 0)
            }
            _ => None,
        }
    }

    /// A value with nothing that runs code, so it may be read at another place.
    fn pure(&self, node: Node<'t>) -> bool {
        all(node).iter().all(|n| {
            !matches!(
                n.kind(),
                "invocation_expression"
                    | "object_creation_expression"
                    | "assignment_expression"
                    | "await_expression"
                    | "lambda_expression"
                    | "postfix_unary_expression"
            ) && !(n.kind() == "prefix_unary_expression"
                && (self.say(*n).starts_with("++") || self.say(*n).starts_with("--")))
        })
    }

    /// The arguments in the order of the parameters, as written.
    fn fit(&self, parameters: &[Param<'t>], made: Node<'t>) -> Option<Vec<String>> {
        let arguments: Vec<Node<'t>> = made
            .child_by_field_name("arguments")
            .map(|l| kids(l, "argument"))
            .unwrap_or_default();
        let one_list = |a: &Node<'t>| {
            value(*a).is_some_and(|v| {
                matches!(
                    v.kind(),
                    "array_creation_expression" | "implicit_array_creation_expression"
                ) || self.typed(v).is_some_and(|t| t.ends_with("[]"))
                    || (v.kind() == "identifier" && self.typed(v).is_none())
            })
        };
        if let [only] = parameters
            && only.listed
            && !(arguments.len() == 1 && arguments.iter().all(one_list))
        {
            let each: Option<Vec<&str>> = arguments
                .iter()
                .map(|a| value(*a).filter(|v| self.pure(*v)).map(|v| self.say(v)))
                .collect();
            return Some(vec![format!("new[] {{ {} }}", each?.join(", "))]);
        }
        (arguments.len() == parameters.len()).then_some(())?;
        let mut placed: Vec<Option<String>> = vec![None; parameters.len()];
        for (at, argument) in arguments.iter().enumerate() {
            let given = value(*argument)?;
            let to = match argument.child_by_field_name("name") {
                Some(name) => parameters.iter().position(|p| p.name == self.say(name))?,
                None => at,
            };
            // Moved to another place, a value must run nothing.
            (to == at || self.pure(given)).then_some(())?;
            placed[to].is_none().then_some(())?;
            placed[to] = Some(self.say(given).to_owned());
        }
        placed.into_iter().collect()
    }

    /// The chain of `call` on the specification `made`, as a method.
    fn specified(
        &mut self,
        call: &Call<'t>,
        made: Node<'t>,
        twice: bool,
    ) -> Result<String, String> {
        let written = made
            .child_by_field_name("type")
            .map(|t| self.say(t))
            .unwrap_or_default();
        let name = written.rsplit('.').next().unwrap_or(written);
        let spec = self
            .specs
            .get(name)
            .ok_or_else(|| format!("`{written}` is not a plain specification class"))?;
        let element = self.repos[call.repo].element.clone();
        let node = spec.node;
        let source = spec.source;
        let refused = |why: &str| Err(format!("`{name}` {why}"));
        if self.types.get(name).is_some_and(|t| t.len() != 1) {
            return refused("is declared more than once");
        }
        if !kids(node, "type_parameter_list").is_empty() || written.contains('<') {
            return refused("is generic");
        }
        if self.derived.contains(&name) {
            return refused("has a subclass");
        }
        let over = bases(node, source);
        let base = over.iter().find(|(head, _)| *head == "Specification");
        if base.is_none_or(|(_, args)| args.as_slice() != [element.as_str()]) {
            return refused("selects another type, or is for another class than the repository");
        }
        if over
            .iter()
            .any(|(head, _)| !matches!(*head, "Specification" | "ISingleResultSpecification"))
        {
            return refused("has another base");
        }
        if made.child_by_field_name("initializer").is_some() {
            return refused("is changed by an object initializer");
        }
        if call.name == "SingleOrDefaultAsync"
            && !over
                .iter()
                .any(|(head, _)| *head == "ISingleResultSpecification")
        {
            return refused("is not a single result specification");
        }
        let members: Vec<Node<'t>> = node
            .child_by_field_name("body")
            .map(children)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.kind() != "comment")
            .collect();
        if members
            .iter()
            .any(|m| m.kind() != "constructor_declaration")
        {
            return refused("has members besides its constructors");
        }
        let parameters = |constructor: Node<'t>| -> Vec<Param<'t>> {
            let Some(list) = constructor.child_by_field_name("parameters") else {
                return Vec::new();
            };
            let written = text(list, source);
            let listed = written.contains("params ");
            written
                .trim_start_matches('(')
                .trim_end_matches(')')
                .split(',')
                .filter_map(|p| {
                    let p = p.trim();
                    let p = p.strip_prefix("params ").unwrap_or(p);
                    let (ty, name) = p.rsplit_once(char::is_whitespace)?;
                    Some(Param {
                        name,
                        ty: ty.trim(),
                        listed,
                    })
                })
                .collect()
        };
        let fitting: Vec<(Node<'t>, Vec<Param<'t>>, Vec<String>)> = members
            .iter()
            .filter_map(|c| {
                let parameters = parameters(*c);
                let arguments = self.fit(&parameters, made)?;
                Some((*c, parameters, arguments))
            })
            .collect();
        let typed: Vec<Option<String>> = made
            .child_by_field_name("arguments")
            .map(|l| kids(l, "argument"))
            .unwrap_or_default()
            .iter()
            .map(|a| value(*a).and_then(|v| self.typed(v)))
            .collect();
        let chosen = match fitting.as_slice() {
            [] if members.is_empty() => None,
            [only] => Some(only),
            more => {
                let same: Vec<_> = more
                    .iter()
                    .filter(|(_, parameters, _)| {
                        typed.len() == parameters.len()
                            && typed.iter().zip(parameters).all(|(t, p)| {
                                t.as_ref().is_some_and(|t| {
                                    t.trim_end_matches('?') == p.ty.trim_end_matches('?')
                                })
                            })
                    })
                    .collect();
                match same.as_slice() {
                    [only] => Some(*only),
                    _ => {
                        return refused("has no one constructor these arguments are known to call");
                    }
                }
            }
        };
        let mut steps = Steps::default();
        let (mut signature, mut arguments) = (String::new(), String::new());
        if let Some((constructor, parameters, given)) = chosen {
            if twice && typed.len() != given.len() {
                return refused("takes a list written value by value");
            }
            let initializer = kids(*constructor, "constructor_initializer");
            if initializer
                .iter()
                .any(|i| text(*i, source).replace(' ', "") != ":base()")
            {
                return refused("has a constructor that calls another");
            }
            let names: Vec<&str> = parameters.iter().map(|p| p.name).collect();
            let body = constructor.child_by_field_name("body");
            let Some(body) = body.filter(|b| b.kind() == "block") else {
                return refused("has an expression constructor that is not read");
            };
            for statement in children(body) {
                steps
                    .read(statement, source, &names)
                    .map_err(|why| format!("`{name}` {why}"))?;
            }
            signature = parameters
                .iter()
                .map(|p| format!("{} {}", p.ty, p.name))
                .collect::<Vec<_>>()
                .join(", ");
            arguments = given.join(", ");
        } else if !members.is_empty() {
            return refused("has no constructor these arguments fit");
        }
        let mut chain = format!("conv_context.Set<{element}>()");
        let filtered: String = steps
            .wheres
            .iter()
            .map(|w| format!(".Where({w})"))
            .collect();
        let (returns, last) = match call.name {
            "CountAsync" => ("int".to_owned(), "CountAsync"),
            "AnyAsync" => ("bool".to_owned(), "AnyAsync"),
            "ListAsync" => (format!("List<{element}>"), "ToListAsync"),
            other => (format!("{element}?"), other),
        };
        if matches!(call.name, "CountAsync" | "AnyAsync") {
            // The package asks these of the conditions only: no paging.
            chain.push_str(&filtered);
        } else {
            if steps.untracked {
                chain.push_str(".AsNoTracking()");
            }
            chain.push_str(&filtered);
            chain.push_str(&steps.includes);
            chain.push_str(&steps.order);
            // The package leaves a negative value out.
            if let Some(skip) = &steps.skip {
                chain.push_str(&format!(".Skip({})", guarded(skip, "0")));
            }
            if let Some(take) = &steps.take {
                chain.push_str(&format!(".Take({})", guarded(take, "2147483647")));
            }
        }
        chain.push_str(&format!(".{last}()"));
        let method = self.write(call.repo, &returns, &signature, &chain);
        Ok(format!("{method}({arguments})"))
    }
}

fn guarded(value: &str, otherwise: &str) -> String {
    if value.parse::<u32>().is_ok() {
        value.to_owned()
    } else {
        format!("{value} < 0 ? {otherwise} : {value}")
    }
}

/// What a specification's constructor asks for.
#[derive(Default)]
struct Steps {
    /// A parameter the constructor changes, and what it then holds.
    changed: BTreeMap<String, String>,
    wheres: Vec<String>,
    includes: String,
    order: String,
    skip: Option<String>,
    take: Option<String>,
    untracked: bool,
}

/// Every name in `node` is a parameter, a lambda's own, or a member after a dot.
fn closed(node: Node<'_>, source: &str, names: &[&str]) -> bool {
    let own: Vec<&str> = all(node)
        .into_iter()
        .filter(|n| n.kind() == "lambda_expression")
        .filter_map(|n| n.child_by_field_name("parameters"))
        .map(|p| text(p, source).trim_matches(['(', ')']))
        .collect();
    all(node).into_iter().all(|n| {
        n.kind() != "identifier"
            || names.contains(&text(n, source))
            || own.contains(&text(n, source))
            || n.parent().is_some_and(|p| {
                p.kind() == "member_access_expression" && p.child_by_field_name("name") == Some(n)
            })
    })
}

impl Steps {
    /// `node` as written, each changed parameter as what it holds.
    fn now(&self, node: Node<'_>, source: &str) -> String {
        let mut written = text(node, source).to_owned();
        let mut found: Vec<Node<'_>> = all(node)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && self.changed.contains_key(text(*n, source)))
            .collect();
        found.sort_by_key(|n| std::cmp::Reverse(n.start_byte()));
        for name in found {
            let at = name.start_byte() - node.start_byte()..name.end_byte() - node.start_byte();
            written.replace_range(at, &self.changed[text(name, source)]);
        }
        written
    }

    /// `if (c) { p = v; }` before the query: `p` then holds `(c ? v : p)`.
    fn change(
        &self,
        statement: Node<'_>,
        source: &str,
        names: &[&str],
    ) -> Option<(String, String)> {
        (self.wheres.is_empty() && self.skip.is_none() && self.take.is_none()).then_some(())?;
        (self.includes.is_empty() && self.order.is_empty()).then_some(())?;
        statement
            .child_by_field_name("alternative")
            .is_none()
            .then_some(())?;
        closed(statement, source, names).then_some(())?;
        let condition = statement.child_by_field_name("condition")?;
        let mut then = statement.child_by_field_name("consequence")?;
        if then.kind() == "block" {
            let [only] = children(then)[..] else {
                return None;
            };
            then = only;
        }
        let assigned = (then.kind() == "expression_statement")
            .then(|| then.named_child(0))
            .flatten()
            .filter(|a| a.kind() == "assignment_expression")?;
        let left = text(assigned.child_by_field_name("left")?, source);
        let right = assigned.child_by_field_name("right")?;
        let plain = text(assigned, source)[left.len()..]
            .trim_start()
            .starts_with('=');
        let runs = [condition, right].into_iter().flat_map(all).any(|n| {
            matches!(
                n.kind(),
                "invocation_expression" | "object_creation_expression" | "assignment_expression"
            )
        });
        (plain && !runs && names.contains(&left)).then_some(())?;
        let before = self.changed.get(left).map_or(left, String::as_str);
        Some((
            left.to_owned(),
            format!(
                "({} ? {} : {before})",
                self.now(condition, source),
                // The ordinary rules read the number, not its name.
                self.now(right, source)
                    .replace("int.MaxValue", "2147483647")
            ),
        ))
    }

    /// One statement of the constructor: a change of a parameter, or a chain
    /// that starts at `Query`.
    fn read(&mut self, statement: Node<'_>, source: &str, names: &[&str]) -> Result<(), String> {
        if statement.kind() == "comment" {
            return Ok(());
        }
        if statement.kind() == "if_statement" {
            let (name, value) = self
                .change(statement, source, names)
                .ok_or_else(|| "has a condition around or after its query".to_owned())?;
            self.changed.insert(name, value);
            return Ok(());
        }
        let not_read = || "has a statement that is not a `Query` chain".to_owned();
        if statement.kind() != "expression_statement" {
            return Err(not_read());
        }
        let mut node = statement.named_child(0).ok_or_else(not_read)?;
        let mut chain = Vec::new();
        while node.kind() == "invocation_expression" {
            let function = node.child_by_field_name("function").ok_or_else(not_read)?;
            let name = function
                .child_by_field_name("name")
                .filter(|_| function.kind() == "member_access_expression")
                .ok_or_else(not_read)?;
            chain.push((
                text(name, source),
                node.child_by_field_name("arguments")
                    .map(|l| kids(l, "argument"))
                    .unwrap_or_default(),
            ));
            node = function
                .child_by_field_name("expression")
                .ok_or_else(not_read)?;
        }
        if text(node, source) != "Query" {
            return Err(not_read());
        }
        // Whether the `ThenBy` or `ThenInclude` of this chain has something before it.
        let (mut ordered, mut included) = (false, false);
        for (step, arguments) in chain.into_iter().rev() {
            let given: Vec<Node<'_>> = arguments.iter().filter_map(|a| value(*a)).collect();
            let lambda = match given.as_slice() {
                [only] if only.kind() == "lambda_expression" => Some(text(*only, source)),
                _ => None,
            };
            if given.iter().any(|g| !closed(*g, source, names)) {
                return Err(format!("reads a name that is not a parameter in `{step}`"));
            }
            if lambda.is_some()
                && given
                    .iter()
                    .flat_map(|g| all(*g))
                    .any(|n| n.kind() == "identifier" && self.changed.contains_key(text(n, source)))
            {
                return Err(format!("reads a changed parameter in `{step}`"));
            }
            match (step, lambda, given.as_slice()) {
                ("Where", Some(lambda), _) => self.wheres.push(lambda.to_owned()),
                ("Include" | "ThenInclude", Some(lambda), _) if step == "Include" || included => {
                    included = true;
                    self.includes.push_str(&format!(".{step}({lambda})"));
                }
                ("OrderBy" | "OrderByDescending", Some(lambda), _) => {
                    if !self.order.is_empty() {
                        return Err("orders twice (the package throws)".to_owned());
                    }
                    ordered = true;
                    self.order.push_str(&format!(".{step}({lambda})"));
                }
                ("ThenBy" | "ThenByDescending", Some(lambda), _) if ordered => {
                    self.order.push_str(&format!(".{step}({lambda})"));
                }
                ("Skip", None, [only]) if self.skip.is_none() => {
                    self.skip = Some(self.now(*only, source));
                }
                ("Take", None, [only]) if self.take.is_none() => {
                    self.take = Some(self.now(*only, source));
                }
                ("AsNoTracking", None, []) => self.untracked = true,
                _ => return Err(format!("uses `{step}` in a form that is not converted")),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    const BASE: &str = "using Ardalis.Specification;
public class Repo_Item : RepositoryBase<Item>, IRepo_Item { public Repo_Item(Db db) : base(db) { } }
public interface IRepo_Item : IRepositoryBase<Item> { }
";

    /// The rewritten text of a controller over `spec`, and the notes.
    fn run(spec: &str, body: &str) -> (String, Vec<String>) {
        let caller = format!(
            "class C {{ private readonly IRepo<Item> _items;\n async Task<object> Act(int a) {{ {body} }} }}\n{spec}\n"
        );
        // The made classes stand after the original text of their file.
        let whole = format!("{caller}{BASE}");
        let mut texts = BTreeMap::from([("R.cs".to_owned(), whole)]);
        let made = [
            ("Repo".to_owned(), "Item".to_owned(), "Repo_Item".to_owned()),
            (
                "IRepo".to_owned(),
                "Item".to_owned(),
                "IRepo_Item".to_owned(),
            ),
        ];
        let original = format!("// Ardalis.Specification\n{caller}");
        texts.insert("R.cs".to_owned(), format!("{original}{BASE}"));
        let notes = super::desugar(&[("R.cs", original.as_str())], &mut texts, &made);
        (texts.remove("R.cs").unwrap_or_default(), notes)
    }

    fn spec(body: &str) -> String {
        format!("class S : Specification<Item> {{ public S(int a) {{ {body} }} }}")
    }

    const LIST: &str = "return await _items.ListAsync(new S(a));";

    #[test]
    fn a_specification_is_the_chain_it_writes() {
        let (text, notes) = run(
            &spec(
                "if (a == 0) { a = int.MaxValue; } Query.Take(a).Where(x => x.A == 1).OrderBy(x => x.Id);",
            ),
            LIST,
        );
        assert!(notes.is_empty(), "{notes:?}");
        assert!(text.contains("return await _items.Sq0(a);"), "{text}");
        // In the order the package applies them, not the order written.
        assert!(
            text.contains("Set<Item>().Where(x => x.A == 1).OrderBy(x => x.Id).Take("),
            "{text}"
        );
        assert!(text.contains("(a == 0 ? 2147483647 : a)"), "{text}");
    }

    #[test]
    fn the_calling_method_keeps_its_length() {
        let body = "var s = new S(a); var n = await _items.CountAsync(s); return await _items.ListAsync(s);";
        let (text, notes) = run(&spec("Query.Where(x => x.A == a).Skip(1);"), body);
        assert!(notes.is_empty(), "{notes:?}");
        let start = text.find("class S").expect("spec");
        let (before, _) = run("", body);
        assert_eq!(Some(start), before.find("\n\n").map(|at| at + 1), "{text}");
        // A count takes the conditions only.
        assert!(
            text.contains(".Where(x => x.A == a).CountAsync()"),
            "{text}"
        );
    }

    /// Row 3043 (S1): the other part may hold a filter the chain would lose.
    #[test]
    fn a_class_split_in_parts_stays_as_written() {
        let plain = spec("Query.Where(x => x.A == a);");
        for more in [
            "public partial class Repo_Item { public override Task<List<Item>> ListAsync(ISpecification<Item> s, CancellationToken t) => Mine(); }",
            "partial class S { public S(int a, int b) { Query.Where(x => x.Tenant == a); } }",
        ] {
            let (text, notes) = run(&format!("{plain}\n{more}"), LIST);
            assert!(!text.contains("Sq0"), "{more}: {text}");
            assert!(
                notes.iter().any(|n| n.contains("more than one part")),
                "{more}: {notes:?}"
            );
        }
    }

    #[test]
    fn what_is_not_known_stays_as_written() {
        let plain = spec("Query.Where(x => x.A == a);");
        let wrong: [(&str, &str); 12] = [
            (&spec("Query.Search(x => x.Name, \"a\");"), LIST),
            (
                &spec("Query.OrderBy(x => x.A); Query.OrderBy(x => x.Id);"),
                LIST,
            ),
            (&spec("if (a > 0) { Query.Where(x => x.A == a); }"), LIST),
            (&spec("Query.Where(x => x.A == Limits.Most);"), LIST),
            (&spec("Query.Include(\"Parts\");"), LIST),
            (
                &spec("Query.Where(x => x.A == a).EnableCache(\"k\");"),
                LIST,
            ),
            (
                &format!("{plain} class T : S {{ public T() : base(1) {{ }} }}"),
                LIST,
            ),
            (
                "class S : Specification<Item, int> { public S(int a) { Query.Select(x => x.Id); } }",
                LIST,
            ),
            (
                "class S : Specification<Item> { bool done; public S(int a) { Query.Where(x => x.A == a); } }",
                LIST,
            ),
            (
                &plain,
                "var s = new S(a); Use(s); return await _items.ListAsync(s);",
            ),
            (
                &plain,
                "var s = new S(a); a = 2; return await _items.ListAsync(s);",
            ),
            (
                &plain,
                "var s = new S(Next()); return await _items.ListAsync(s);",
            ),
        ];
        for (spec, body) in wrong {
            let (text, notes) = run(spec, body);
            assert!(!text.contains("Sq0"), "{spec} {body}: {text}");
            assert_eq!(notes.len(), 1, "{spec} {body}: {notes:?}");
        }
    }
}
