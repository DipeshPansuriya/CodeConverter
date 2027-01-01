//! The declarations of the whole project, read once.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::SourceFile;
use tree_sitter::{Node, Tree};

use super::{ATTRIBUTES, CALLS, MEMBERS, TYPES};
use crate::csharp::{index, lexical};

pub(super) struct Type<'t> {
    pub(super) name: String,
    pub(super) arity: usize,
    /// `Namespace.Outer.Name`; the parts of a partial type share it.
    pub(super) full: String,
    pub(super) namespace: String,
    pub(super) outer: Option<usize>,
    pub(super) file: usize,
    pub(super) node: Node<'t>,
    /// Base name and the names of its type arguments.
    pub(super) bases: Vec<(String, Vec<String>)>,
    pub(super) type_params: Vec<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Member<'t> {
    pub(super) owner: usize,
    pub(super) node: Node<'t>,
}

pub(super) struct World<'t> {
    pub(super) sources: Vec<&'t SourceFile>,
    pub(super) types: Vec<Type<'t>>,
    pub(super) by_name: BTreeMap<String, Vec<usize>>,
    pub(super) methods: BTreeMap<String, Vec<Member<'t>>>,
    /// Properties, fields and events by name.
    pub(super) values: BTreeMap<String, Vec<Member<'t>>>,
    pub(super) namespaces: BTreeSet<String>,
    pub(super) aliases: BTreeSet<String>,
    /// Types that take a constructor argument of this name.
    pub(super) injected: BTreeSet<String>,
    /// Types named by `using static`, `global` or not.
    pub(super) imported: BTreeSet<String>,
    /// Lifetimes seen in the registrations: names of types.
    pub(super) singletons: BTreeSet<String>,
    pub(super) scoped: BTreeSet<String>,
    /// A registration gives an object whose type cannot be read.
    pub(super) hidden: bool,
    /// And a parameter takes it as `object`: it can be cast to anything.
    pub(super) anything: bool,
    /// Why nothing of the project can be read for certain.
    pub(super) broken: Option<String>,
    /// Comments and literals of each file, read a second way.
    pub(super) readings: Vec<lexical::Reading>,
    /// The classes the new app writes itself (rows 2914, 3025): their own code is
    /// not walked, as what runs in its place is not it.
    pub(super) writers: Vec<usize>,
    /// Behaviours whose `Handle` is converted as a whole: the transaction of
    /// a write (row 2983). They are made and their `Handle` is not walked.
    pub(super) converted: Vec<String>,
    /// Set for the reading of a route that writes (row 2983): the classes
    /// whose save hook is converted, if the data layer agrees. Their override
    /// is not walked, and `DateTime.UtcNow` is what a write stores.
    pub(super) saving: Option<Vec<String>>,
    /// The `[GeneratedRegex]` methods of a walk of a write: file and byte.
    pub(super) generated: BTreeSet<(usize, usize)>,
}

impl World<'_> {
    /// The type declared at this place of the file, counted without a byte
    /// order mark.
    /// The file and byte of a declaration that starts at `start` of its text
    /// without the byte order mark.
    pub(super) fn declared(&self, path: &str, start: usize) -> Option<(usize, usize)> {
        let at = self.sources.iter().position(|s| s.path == path)?;
        let text = &self.sources[at].text;
        Some((
            at,
            start + text.len() - text.trim_start_matches('\u{feff}').len(),
        ))
    }

    pub(super) fn declared_at(&self, path: &str, start: usize) -> Option<usize> {
        self.types.iter().position(|t| {
            let source = self.sources[t.file];
            let mark = source.text.len() - source.text.trim_start_matches('\u{feff}').len();
            source.path == path && t.node.start_byte() == start + mark
        })
    }
}

/// The tokens of a node written one way: what a shape is compared with.
pub(super) fn canonical(world: &World<'_>, file: usize, node: Node<'_>) -> String {
    crate::csharp::syntax::canonical(node, &world.sources[file].text)
}

pub(super) fn text<'t>(world: &World<'t>, file: usize, node: Node<'_>) -> &'t str {
    let source: &'t SourceFile = world.sources[file];
    source.text.get(node.byte_range()).unwrap_or("")
}

/// The parts of a node. A comment is none of them: it may stand anywhere.
pub(super) fn kids(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|c| c.kind() != "comment")
        .collect()
}

pub(super) fn child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    kids(node).into_iter().find(|c| c.kind() == kind)
}

/// Every node from `root` down, without recursion.
pub(super) fn all(root: Node<'_>) -> Vec<Node<'_>> {
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let node = found[at];
        found.extend(node.children(&mut node.walk()));
        at += 1;
    }
    found
}

pub(super) fn is_declaration(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration"
            | "record_declaration"
            | "struct_declaration"
            | "record_struct_declaration"
            | "interface_declaration"
            | "enum_declaration"
            | "delegate_declaration"
    )
}

/// The last part of a written name and its number of type arguments.
pub(super) fn written(name: &str) -> (String, usize) {
    let name = name.trim().trim_end_matches('?');
    let (head, args) = match name.split_once('<') {
        Some((head, rest)) => {
            let mut depth = 0i32;
            let mut count = 1;
            for c in rest.strip_suffix('>').unwrap_or(rest).chars() {
                match c {
                    '<' | '(' | '[' => depth += 1,
                    '>' | ')' | ']' => depth -= 1,
                    ',' if depth == 0 => count += 1,
                    _ => {}
                }
            }
            (head, count)
        }
        None => (name, 0),
    };
    let head = head.rsplit(['.', ':']).next().unwrap_or(head);
    (head.trim().to_owned(), args)
}

pub(super) fn has_modifier(world: &World<'_>, file: usize, node: Node<'_>, word: &str) -> bool {
    kids(node)
        .iter()
        .any(|c| c.kind() == "modifier" && text(world, file, *c) == word)
}

impl<'t> World<'t> {
    pub(super) fn new(sources: Vec<&'t SourceFile>, trees: &'t [Tree]) -> Self {
        let mut world = World {
            sources,
            writers: Vec::new(),
            converted: Vec::new(),
            saving: None,
            generated: BTreeSet::new(),
            types: Vec::new(),
            by_name: BTreeMap::new(),
            methods: BTreeMap::new(),
            values: BTreeMap::new(),
            namespaces: BTreeSet::new(),
            aliases: BTreeSet::new(),
            injected: BTreeSet::new(),
            imported: BTreeSet::new(),
            singletons: BTreeSet::new(),
            scoped: BTreeSet::new(),
            hidden: false,
            anything: false,
            broken: None,
            readings: Vec::new(),
        };
        for (file, tree) in trees.iter().enumerate() {
            world.read(file, tree.root_node());
        }
        world.unbound();
        world.records();
        world
    }

    /// A record or struct that is a service holds its parameters like a class.
    fn records(&mut self) {
        let mut done = BTreeSet::new();
        loop {
            let held = |name: &str| {
                self.injected.contains(name)
                    || self.singletons.contains(name)
                    || self.scoped.contains(name)
            };
            let next = (0..self.types.len()).find(|&t| {
                self.types[t].node.kind() != "class_declaration"
                    && !done.contains(&t)
                    && self.family(t).iter().any(|&f| held(&self.types[f].name))
            });
            let Some(t) = next else { return };
            done.insert(t);
            let file = self.types[t].file;
            for p in child(self.types[t].node, "parameter_list")
                .map(kids)
                .unwrap_or_default()
            {
                self.inject(file, p);
            }
        }
    }

    pub(super) fn read(&mut self, file: usize, root: Node<'t>) {
        let source = self.sources[file];
        if all(root)
            .iter()
            .any(|n| matches!(n.kind(), "extension_declaration" | "union_declaration"))
        {
            self.broken = Some(format!(
                "{} has a kind of type that is not read",
                source.path
            ));
        }
        if root.has_error() {
            self.broken = Some(format!("{} has a syntax error", source.path));
        }
        match lexical::read(&source.text) {
            Ok(reading) => self.readings.push(reading),
            Err(why) => self.broken = Some(format!("{}: {why}", source.path)),
        }
        if source.text.lines().any(|l| {
            let l = l.trim_start();
            l.strip_prefix('#')
                .is_some_and(|d| d.trim_start().starts_with("if"))
        }) {
            self.broken = Some(format!("{} has code behind #if", source.path));
        }
        let mine = self.types.len();
        // (node, namespace, enclosing type)
        let mut work = vec![(root, String::new(), None::<usize>)];
        while let Some((node, mut namespace, outer)) = work.pop() {
            let mut inner = outer;
            match node.kind() {
                "using_directive" => self.using(file, node),
                // An alias of an assembly, or a name written so that it does
                // not read as what it means.
                "extern_alias_directive" => {
                    self.broken = Some(format!("{} has an extern alias", source.path));
                }
                // A descriptor or a registration held as a value, or another
                // container: what is registered is not seen.
                "identifier" if unseen_registration(self, file, node) => {
                    self.hidden = true;
                }
                "identifier" if disguised(text(self, file, node)) => {
                    self.broken = Some(format!("{} has a name written oddly", source.path));
                }
                "namespace_declaration" | "file_scoped_namespace_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let name = text(self, file, name);
                        self.namespaces.extend(name.split('.').map(str::to_owned));
                        namespace = if namespace.is_empty() {
                            name.to_owned()
                        } else {
                            format!("{namespace}.{name}")
                        };
                    }
                }
                "invocation_expression" | "object_creation_expression" => {
                    self.registered(file, node);
                }
                kind if is_declaration(kind) => inner = self.declare(file, node, &namespace, outer),
                _ => {}
            }
            // A file-scoped namespace covers what follows it.
            let mut scope = namespace.clone();
            for c in kids(node) {
                if c.kind() == "file_scoped_namespace_declaration"
                    && let Some(name) = c.child_by_field_name("name")
                {
                    let name = text(self, file, name);
                    self.namespaces.extend(name.split('.').map(str::to_owned));
                    scope = name.to_owned();
                    work.push((c, namespace.clone(), inner));
                    continue;
                }
                work.push((c, scope.clone(), inner));
            }
        }
        // The second reading: every type the index finds must be found here.
        for symbol in index::index(source).value.symbols {
            use conv_core::model::SymbolKind::{Class, Interface, Record, Struct};
            if matches!(symbol.kind, Class | Interface | Record | Struct)
                && !self.types[mine..].iter().any(|t| t.name == symbol.name)
            {
                self.broken = Some(format!("{}: two readings of {}", source.path, symbol.name));
            }
        }
    }

    /// `using` of a source file, read from the tree: comments may stand
    /// between any two words.
    fn using(&mut self, file: usize, node: Node<'t>) {
        let name = |n: Node<'_>| text(self, file, n).trim_start_matches('@').to_owned();
        if let Some(alias) = node.child_by_field_name("name") {
            let alias = name(alias);
            self.aliases.insert(alias);
        } else if (0..node.child_count())
            .filter_map(|i| node.child(i))
            .any(|c| c.kind() == "static")
            && let Some(last) = kids(node).last()
        {
            let last = written(&name(*last)).0;
            self.imported.insert(last);
        }
    }

    pub(super) fn declare(
        &mut self,
        file: usize,
        node: Node<'t>,
        namespace: &str,
        outer: Option<usize>,
    ) -> Option<usize> {
        let name = text(self, file, node.child_by_field_name("name")?).to_owned();
        let type_params: Vec<String> = child(node, "type_parameter_list")
            .map(|list| {
                kids(list)
                    .iter()
                    .filter_map(|p| p.child_by_field_name("name"))
                    .map(|n| text(self, file, n).to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let full = match outer {
            Some(o) => format!("{}.{name}", self.types[o].full),
            None => format!("{namespace}.{name}"),
        };
        let mut bases = Vec::new();
        if let Some(list) = child(node, "base_list") {
            for base in kids(list) {
                if base.kind() == "argument_list" {
                    continue;
                }
                let base = match base.kind() {
                    "primary_constructor_base_type" => kids(base)[0],
                    _ => base,
                };
                let whole = text(self, file, base);
                let args = all(base)
                    .into_iter()
                    .find(|n| n.kind() == "type_argument_list")
                    .map(|a| {
                        kids(a)
                            .iter()
                            .map(|t| text(self, file, *t).to_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                bases.push((written(whole).0, args));
            }
        }
        let at = self.types.len();
        self.by_name.entry(name.clone()).or_default().push(at);
        self.types.push(Type {
            name,
            arity: type_params.len(),
            full,
            namespace: namespace.to_owned(),
            outer,
            file,
            node,
            bases,
            type_params,
        });
        if let Some(params) = child(node, "parameter_list") {
            let class = node.kind() == "class_declaration";
            for p in kids(params) {
                if class {
                    self.inject(file, p);
                }
                if let Some(name) = p.child_by_field_name("name") {
                    let name = text(self, file, name).to_owned();
                    let member = Member { owner: at, node: p };
                    self.values.entry(name).or_default().push(member);
                }
            }
        }
        let body = node.child_by_field_name("body");
        for m in body.map(kids).unwrap_or_default() {
            let member = Member { owner: at, node: m };
            match m.kind() {
                "method_declaration" => {
                    for p in child(m, "parameter_list").map(kids).unwrap_or_default() {
                        if text(self, file, p).contains("FromServices") {
                            self.inject(file, p);
                        }
                    }
                    if let Some(n) = m.child_by_field_name("name") {
                        let n = text(self, file, n).to_owned();
                        self.methods.entry(n).or_default().push(member);
                    }
                }
                "property_declaration" | "event_declaration" => {
                    if let Some(n) = m.child_by_field_name("name") {
                        let n = text(self, file, n).to_owned();
                        self.values.entry(n).or_default().push(member);
                    }
                }
                "field_declaration" | "event_field_declaration" => {
                    for d in all(m) {
                        if d.kind() == "variable_declarator"
                            && let Some(n) = d.child_by_field_name("name").or(d.named_child(0))
                        {
                            let n = text(self, file, n).to_owned();
                            self.values.entry(n).or_default().push(member);
                        }
                    }
                }
                "constructor_declaration" if node.kind() == "class_declaration" => {
                    for p in child(m, "parameter_list").map(kids).unwrap_or_default() {
                        self.inject(file, p);
                    }
                }
                _ => {}
            }
        }
        Some(at)
    }

    /// A call that registers a service, with the lifetime it gives.
    fn registered(&mut self, file: usize, call: Node<'t>) {
        let Some(found) = registration(self, file, call) else {
            return;
        };
        self.hidden |= found.hidden;
        if found.single {
            self.singletons.extend(found.names);
        } else {
            self.scoped.extend(found.names);
        }
    }

    /// With such a registration, any parameter that the request does not fill
    /// may be that object.
    fn unbound(&mut self) {
        if !self.hidden {
            return;
        }
        let parameters: Vec<(usize, Node<'t>)> = self
            .types
            .iter()
            .flat_map(|t| {
                let methods = t.node.child_by_field_name("body").map(kids);
                methods
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|m| m.kind() == "method_declaration")
                    .filter_map(|m| child(m, "parameter_list"))
                    .flat_map(kids)
                    .map(|p| (t.file, p))
            })
            .collect();
        for (file, p) in parameters {
            let filled = [
                "FromBody",
                "FromQuery",
                "FromRoute",
                "FromForm",
                "FromHeader",
            ];
            // By the attributes alone: a type or a name may hold the words.
            let bound = kids(p)
                .into_iter()
                .filter(|c| c.kind() == "attribute_list")
                .flat_map(kids)
                .filter_map(|a| a.child_by_field_name("name"))
                .any(|n| filled.contains(&written(text(self, file, n)).0.as_str()));
            if !bound {
                self.inject(file, p);
                let ty = p.child_by_field_name("type");
                let ty = ty.map_or("", |ty| text(self, file, ty).trim_end_matches('?'));
                self.anything |= ["object", "Object", "dynamic"].contains(&ty);
            }
        }
    }

    pub(super) fn inject(&mut self, file: usize, parameter: Node<'t>) {
        if let Some(ty) = parameter.child_by_field_name("type") {
            for n in all(ty) {
                if n.kind() == "identifier" {
                    let name = text(self, file, n).to_owned();
                    self.injected.insert(name);
                }
            }
        }
    }

    /// `of` and every class it derives from or implements.
    pub(super) fn above(&self, of: usize) -> BTreeSet<usize> {
        let mut found = BTreeSet::from([of]);
        let mut work = vec![of];
        while let Some(t) = work.pop() {
            let parts = self.parts(t);
            let bases = parts.iter().flat_map(|&p| &self.types[p].bases);
            for (base, _) in bases {
                for &b in self.by_name.get(base).into_iter().flatten() {
                    if found.insert(b) {
                        work.push(b);
                    }
                }
            }
            for p in parts {
                if found.insert(p) {
                    work.push(p);
                }
            }
        }
        found
    }

    pub(super) fn below(&self, of: usize) -> Vec<usize> {
        let name = &self.types[of].name;
        (0..self.types.len())
            .filter(|&t| self.types[t].bases.iter().any(|(b, _)| b == name))
            .collect()
    }

    /// `of`, everything below it, and everything above all of those.
    pub(super) fn family(&self, of: usize) -> BTreeSet<usize> {
        let mut down = BTreeSet::from([of]);
        let mut work = vec![of];
        while let Some(t) = work.pop() {
            for d in self.below(t) {
                if down.insert(d) {
                    work.push(d);
                }
            }
        }
        down.into_iter().flat_map(|t| self.above(t)).collect()
    }

    /// The types named by `using static`, and what they inherit from.
    pub(super) fn statics(&self) -> BTreeSet<usize> {
        let named = self.imported.iter().filter_map(|n| self.by_name.get(n));
        named.flatten().flat_map(|&t| self.above(t)).collect()
    }

    pub(super) fn parts(&self, of: usize) -> Vec<usize> {
        let full = &self.types[of].full;
        self.by_name[&self.types[of].name]
            .iter()
            .copied()
            .filter(|&t| &self.types[t].full == full)
            .collect()
    }

    /// Whether `of`, its bases or their bases are written with one of these.
    pub(super) fn based_on(&self, of: usize, names: &[&str]) -> bool {
        self.above(of).iter().any(|&t| {
            self.types[t]
                .bases
                .iter()
                .any(|(b, _)| names.contains(&b.as_str()))
        })
    }

    /// The project types a written name can mean where it stands: nested
    /// first, then the namespace and those around it, else all of that name.
    pub(super) fn resolve(&self, dotted: &str, arity: usize, from: Option<usize>) -> Vec<usize> {
        let last = dotted.rsplit('.').next().unwrap_or(dotted);
        let suffix = format!(".{dotted}");
        let found: Vec<usize> = self
            .by_name
            .get(last)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&t| self.types[t].arity == arity)
            .filter(|&t| format!(".{}", self.types[t].full).ends_with(&suffix))
            .collect();
        let Some(from) = from else {
            return found;
        };
        let mut scope = Some(from);
        while let Some(s) = scope {
            let around = self.above(s);
            let nested: Vec<usize> = found
                .iter()
                .copied()
                .filter(|&t| {
                    !dotted.contains('.')
                        && (t == s || self.types[t].outer.is_some_and(|o| around.contains(&o)))
                })
                .collect();
            if !nested.is_empty() {
                return nested;
            }
            scope = self.types[s].outer;
        }
        let mut namespace = self.types[from].namespace.as_str();
        while !namespace.is_empty() {
            let full = format!("{namespace}.{dotted}");
            let near: Vec<usize> = found
                .iter()
                .copied()
                .filter(|&t| self.types[t].full == full)
                .collect();
            if !near.is_empty() {
                return near;
            }
            namespace = namespace.rsplit_once('.').map_or("", |(a, _)| a);
        }
        found
    }
}

pub(super) struct Registration<'t> {
    pub(super) single: bool,
    /// The set-up of a database context: the set-up readers judge it.
    pub(super) context: bool,
    /// Every type it names: in the angle brackets and in what it is given.
    pub(super) names: Vec<String>,
    /// What it gives cannot be told from the code of the call.
    pub(super) hidden: bool,
    /// The type arguments and the arguments.
    pub(super) parts: Vec<Node<'t>>,
}

/// What `node` registers, if it registers a service.
pub(super) fn registration<'t>(
    world: &World<'_>,
    file: usize,
    node: Node<'t>,
) -> Option<Registration<'t>> {
    let creation = node.kind() == "object_creation_expression";
    let name = if creation {
        node.child_by_field_name("type")?
    } else if node.kind() == "invocation_expression" {
        let f = node.child_by_field_name("function")?;
        let bound = child(f, "member_binding_expression").unwrap_or(f);
        bound.child_by_field_name("name").unwrap_or(f)
    } else {
        return None;
    };
    let (method, _) = written(text(world, file, name));
    let has = |words: &[&str]| words.iter().any(|w| method.contains(w));
    let descriptor = if creation {
        method == "ServiceDescriptor"
    } else {
        method == "Describe" && text(world, file, node).contains("ServiceDescriptor")
    };
    let context = method.starts_with("AddDbContext") || method.starts_with("AddPooledDbContext");
    let client = method.starts_with("AddHttpClient");
    // Scanning for the classes a library calls gives no object by hand.
    let scans = method.contains("FromAssembl");
    let other = !creation
        && !scans
        && (method.starts_with("Register") || method == "Scan" || method == "Decorate");
    let lifetime = has(&["Singleton", "Scoped", "Transient", "HostedService"]) && !creation;
    if !(lifetime || descriptor || context || client || other) {
        return None;
    }
    let line = canonical(world, file, node);
    let single = has(&["Singleton", "HostedService"]) || line.contains("ServiceLifetime.Singleton");
    let generics: Vec<Node<'t>> = all(name)
        .into_iter()
        .find(|n| n.kind() == "type_argument_list")
        .map(kids)
        .unwrap_or_default();
    let arguments: Vec<Node<'t>> = node
        .child_by_field_name("arguments")
        .map(kids)
        .unwrap_or_default();
    let mut names = Vec::new();
    let mut hidden = false;
    let identifiers = |n: Node<'t>| {
        all(n)
            .into_iter()
            .filter(|n| n.kind() == "identifier")
            .map(|n| text(world, file, n).to_owned())
            .collect::<Vec<_>>()
    };
    for &g in &generics {
        names.extend(identifiers(g));
        // `AddSingleton<T>` inside a method of `T`: any type.
        let mut around = Some(node);
        while let Some(a) = around {
            let params = child(a, "type_parameter_list").map(identifiers);
            hidden |= params
                .unwrap_or_default()
                .iter()
                .any(|p| identifiers(g).contains(p));
            around = a.parent();
        }
    }
    let made = |v: Node<'t>| {
        let kind = v.kind();
        kind == "object_creation_expression"
            || kind == "implicit_object_creation_expression" && !generics.is_empty()
            || kind == "typeof_expression"
    };
    for &a in &arguments {
        let Some(value) = kids(a).last().copied() else {
            continue;
        };
        names.extend(identifiers(a));
        let readable = made(value)
            || value.kind().contains("literal")
            || text(world, file, value).starts_with("ServiceLifetime.")
            || forwards(world, file, value)
            || value.kind() == "lambda_expression"
                && value.child_by_field_name("body").is_some_and(made);
        // The options of a context or a client are no object of the app's.
        hidden |= !readable && !context && !client;
    }
    let mut parts = generics;
    parts.extend(node.child_by_field_name("arguments"));
    Some(Registration {
        single,
        context,
        names,
        hidden,
        parts,
    })
}

/// An identifier that does not read as the name it is: written with escapes or
/// characters that are not seen, or with a needless `@` on a listed name.
fn disguised(name: &str) -> bool {
    let (bare, at) = match name.strip_prefix('@') {
        Some(bare) => (bare, true),
        None => (name, false),
    };
    !bare.chars().all(|c| c.is_alphanumeric() || c == '_')
        || at
            && [TYPES, CALLS, MEMBERS, ATTRIBUTES]
                .iter()
                .any(|l| l.contains(&bare))
}

const REGISTERS: &[&str] = &[
    "AddSingleton",
    "AddScoped",
    "AddTransient",
    "TryAddSingleton",
    "TryAddScoped",
    "TryAddTransient",
    "AddKeyedSingleton",
    "AddKeyedScoped",
    "AddKeyedTransient",
    "TryAddKeyedSingleton",
    "TryAddKeyedScoped",
    "TryAddKeyedTransient",
    "AddHostedService",
];

fn unseen_registration(world: &World<'_>, file: usize, node: Node<'_>) -> bool {
    let name = text(world, file, node);
    let Some(parent) = node.parent() else {
        return false;
    };
    if ["ConfigureContainer", "UseServiceProviderFactory"].contains(&name) {
        return true;
    }
    // `new ServiceDescriptor(..)` and its static methods are read as calls.
    if name == "ServiceDescriptor" {
        let read = ["object_creation_expression", "member_access_expression"];
        return !read.contains(&parent.kind());
    }
    let mut at = node;
    while let Some(p) = at.parent() {
        match p.kind() {
            "generic_name" | "member_access_expression" | "member_binding_expression" => at = p,
            "invocation_expression" => return false,
            "conditional_access_expression" => at = p,
            "method_declaration" | "local_function_statement" => return false,
            _ => break,
        }
    }
    REGISTERS.contains(&name)
}

/// `p => p.GetRequiredService<U>()`: it hands on what the registration of `U`
/// gives, and that one is read for itself.
fn forwards(world: &World<'_>, file: usize, value: Node<'_>) -> bool {
    let asked = || {
        let parameters = value.child_by_field_name("parameters")?;
        let provider = text(world, file, parameters);
        let provider = provider.trim_matches(['(', ')']).trim();
        let body = value.child_by_field_name("body")?;
        let f = body.child_by_field_name("function")?;
        let receiver = f.child_by_field_name("expression")?;
        let name = text(world, file, f.child_by_field_name("name")?);
        let asks = ["GetRequiredService<", "GetService<"];
        Some(text(world, file, receiver) == provider && asks.iter().any(|a| name.starts_with(a)))
    };
    // The project's own method of either name can give anything.
    let own = ["GetRequiredService", "GetService"];
    let own = own.iter().any(|n| world.methods.contains_key(*n));
    !own && value.kind() == "lambda_expression" && asked() == Some(true)
}
