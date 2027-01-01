//! Which written functions can stop at run time: those that can reach, by the
//! calls in the written Rust text, a function that is not converted. The one
//! truth for the report and for the list of routes.
//!
//! A receiver's type is read where the text says it (`self`, a parameter, a
//! field, a `let`, a return type). Where it cannot be told and a function of
//! that name could stop, the call is said to be unknown. Calls the text does
//! not show (`Display` in a format string, `==`, `Drop`) are not followed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use conv_core::model::{OutputFile, Reach, SymbolId};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::parse::Parser as _;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};

mod caller;

/// How many paths a function names; the rest is counted.
const SHOWN: usize = 3;
/// How deep types and fields are followed.
const DEEPEST: usize = 8;
/// The runtime's sender. Its file is not read; its `send_*` methods are: the
/// converter writes one for each request, beside the one handler.
const SENDER: [&str; 2] = ["conv_runtime", "Sender"];

/// Written first in a route handler whose C#, on a write, reads who calls.
pub const CALLER_MARK: &str = "// The source reads who calls here (row 2983).";

type Path = Vec<String>;

/// What a value is, as far as the text says.
#[derive(Debug, Clone, PartialEq)]
enum Ty {
    /// A type or trait of the project.
    Project(Path),
    Other,
    /// `Result<T>`, `Option<T>`: `?` gives the `T`.
    Wrapped(Box<Ty>),
    Unknown,
}

struct Node {
    symbol: Option<SymbolId>,
    name: String,
    module: Path,
    owner: Option<Path>,
    function: String,
    /// Parameters besides `self`.
    arity: usize,
    stub: bool,
    /// In a file the user changed: what is on disk is not this.
    kept: bool,
    edges: Vec<usize>,
    /// Calls that could not be resolved: what was called, and what it may be.
    /// No candidate: nothing is known about it.
    untold: Vec<(String, Vec<usize>)>,
    caller: caller::Use,
}

/// A function body waiting for all names to be known.
struct Body<'a> {
    node: usize,
    signature: &'a syn::Signature,
    block: &'a syn::Block,
    generics: BTreeSet<String>,
    route: bool,
}

#[derive(Default)]
struct Names<'a> {
    modules: BTreeSet<Path>,
    types: BTreeSet<Path>,
    traits: BTreeSet<Path>,
    fields: BTreeMap<(Path, String), (Path, &'a syn::Type)>,
    /// `#[serde(default = "..")]` of a type: functions serde calls.
    defaults: BTreeMap<Path, Vec<(Path, Path)>>,
    imports: BTreeMap<Path, BTreeMap<String, Path>>,
    free: BTreeMap<Path, usize>,
    methods: BTreeMap<(Path, String), Vec<usize>>,
    named: BTreeMap<String, Vec<usize>>,
    implemented: BTreeMap<Path, Vec<Path>>,
    /// The return type as written, and the module that wrote it.
    returns: BTreeMap<usize, (Path, &'a syn::Type)>,
}

pub struct Calls {
    nodes: Vec<Node>,
    /// Whether the node is a stub or can reach one.
    bad: Vec<bool>,
    /// Generated files that do not parse: what they call, and whether it is a
    /// stub, cannot be told.
    unread: Vec<String>,
}

impl Calls {
    /// `files` as written; `kept`: the paths the user changed.
    pub fn of(files: &[OutputFile], kept: &[String]) -> Self {
        let rust: Vec<(
            &OutputFile,
            conv_core::model::RenderedFile,
            Option<syn::File>,
        )> = files
            .iter()
            .filter(|f| f.path.starts_with("src/") && f.path.ends_with(".rs"))
            .filter(|f| f.path != "src/conv_runtime.rs")
            .map(|f| {
                let rendered = f.render();
                let parsed = syn::parse_file(&rendered.text).ok();
                (f, rendered, parsed)
            })
            .collect();
        // `#[path = "A.b.rs"] mod A_b;`
        let mut renamed = BTreeMap::new();
        for (file, _, parsed) in &rust {
            for item in parsed.iter().flat_map(|p| &p.items) {
                if let syn::Item::Mod(module) = item
                    && let Some(path) = path_attribute(module)
                {
                    let folder = file.path.rsplit_once('/').map_or("", |(f, _)| f);
                    renamed.insert(format!("{folder}/{path}"), module.ident.to_string());
                }
            }
        }
        let mut names = Names::default();
        let mut nodes = Vec::new();
        let mut bodies = Vec::new();
        for (file, rendered, parsed) in &rust {
            let Some(parsed) = parsed else { continue };
            let mut module: Path = file.path["src/".len()..file.path.len() - ".rs".len()]
                .split('/')
                .map(str::to_owned)
                .collect();
            if let Some(name) = renamed.get(&file.path) {
                module.pop();
                module.push(name.clone());
            }
            if matches!(module.last().map(String::as_str), Some("mod" | "main")) {
                module.pop();
            }
            for end in 0..=module.len() {
                names.modules.insert(module[..end].to_vec());
            }
            let mut reader = Reader {
                names: &mut names,
                nodes: &mut nodes,
                bodies: &mut bodies,
                rendered,
                kept: kept.contains(&file.path),
                route: file.path == "src/conv_routes.rs",
            };
            reader.items(&parsed.items, &module);
        }
        for body in &bodies {
            let (edges, untold) = read(&names, &nodes, body);
            nodes[body.node].edges = edges;
            nodes[body.node].untold = untold;
        }
        // A function that returns who calls makes its callers read it too.
        let mut again = true;
        while again {
            again = false;
            for body in &bodies {
                let node = &nodes[body.node];
                let sources: BTreeSet<&str> = node
                    .edges
                    .iter()
                    .chain(node.untold.iter().flat_map(|(_, may_be)| may_be))
                    .filter(|&&to| nodes[to].caller.returned)
                    .map(|&to| nodes[to].function.as_str())
                    .collect();
                let found = caller::of(body.block, &sources);
                if found != nodes[body.node].caller {
                    again |= found.returned != nodes[body.node].caller.returned;
                    nodes[body.node].caller = found;
                }
            }
        }
        let unread: Vec<String> = rust
            .iter()
            .filter(|(.., parsed)| parsed.is_none())
            .map(|(file, ..)| format!("`{}` does not parse", file.path))
            .collect();
        let mut bad: Vec<bool> = nodes.iter().map(|n| n.stub || !unread.is_empty()).collect();
        let mut callers = vec![Vec::new(); nodes.len()];
        for (at, node) in nodes.iter().enumerate() {
            for &to in &node.edges {
                callers[to].push(at);
            }
        }
        let mut work: Vec<usize> = (0..nodes.len()).filter(|&n| bad[n]).collect();
        while let Some(node) = work.pop() {
            for &caller in &callers[node] {
                if !bad[caller] {
                    bad[caller] = true;
                    work.push(caller);
                }
            }
        }
        Self { nodes, bad, unread }
    }

    /// The actions of the handlers marked [`CALLER_MARK`] whose converted code
    /// does not use who calls: none of it is read on the way, or some of what
    /// is read goes nowhere. Whose the row is was decided by the source and is
    /// not by this code.
    pub fn unread_caller(&self, files: &[OutputFile]) -> Vec<SymbolId> {
        let marked: BTreeSet<&str> = files
            .iter()
            .filter(|f| f.path == "src/conv_routes.rs")
            .flat_map(|f| &f.parts)
            .flat_map(|p| p.text.split("async fn ").skip(1))
            .filter(|handler| handler.contains(CALLER_MARK))
            .filter_map(|handler| handler.split_once('('))
            .map(|(name, _)| name)
            .collect();
        let mut found = Vec::new();
        for name in marked {
            let Some(handler) = self.free("conv_routes", name) else {
                continue;
            };
            // Used: only by what is certainly called. Dropped: by anything
            // that may be.
            let sure = self.behind(handler, false);
            let used = sure.iter().any(|&n| self.nodes[n].caller.used);
            let maybe = self.behind(handler, true);
            let dropped = maybe.iter().any(|&n| self.nodes[n].caller.dropped);
            if used && !dropped {
                continue;
            }
            found.extend(
                self.nodes[handler]
                    .edges
                    .iter()
                    .filter(|&&n| self.nodes[n].function != "conv_new")
                    .filter_map(|&n| self.nodes[n].symbol.clone()),
            );
        }
        found
    }

    /// The nodes called from `start`; `untold`: also those that may be.
    fn behind(&self, start: usize, untold: bool) -> BTreeSet<usize> {
        let mut seen = BTreeSet::from([start]);
        let mut work = vec![start];
        while let Some(at) = work.pop() {
            let node = &self.nodes[at];
            let may = node.untold.iter().flat_map(|(_, may_be)| may_be);
            let may = may.filter(|_| untold);
            for &to in node.edges.iter().chain(may) {
                if seen.insert(to) {
                    work.push(to);
                }
            }
        }
        seen
    }

    /// The written functions that write to the database, themselves or through
    /// a call, and can also reach a stub.
    pub fn halfway(&self, files: &[OutputFile]) -> Vec<SymbolId> {
        const WRITES: &[&str] = &[".save().await", ".execute(", ".begin("];
        let writers: BTreeSet<&SymbolId> = files
            .iter()
            .flat_map(|f| &f.parts)
            .filter(|p| p.stub.as_ref() != Some(&p.text))
            .filter(|p| WRITES.iter().any(|w| p.text.contains(w)))
            .filter_map(|p| p.symbol.as_ref())
            .collect();
        let mut writes: Vec<bool> = self
            .nodes
            .iter()
            .map(|n| n.symbol.as_ref().is_some_and(|s| writers.contains(s)))
            .collect();
        // ponytail: whole passes until nothing changes; the graph is small.
        let mut again = true;
        while again {
            again = false;
            for (at, node) in self.nodes.iter().enumerate() {
                if !writes[at] && node.edges.iter().any(|&to| writes[to]) {
                    writes[at] = true;
                    again = true;
                }
            }
        }
        self.nodes
            .iter()
            .enumerate()
            .filter(|(at, n)| writes[*at] && self.bad[*at] && !n.stub && !n.kept)
            .filter_map(|(_, n)| n.symbol.clone())
            .collect()
    }

    /// What the function of this symbol can run into. `None`: nothing.
    #[cfg(test)]
    pub fn function(&self, symbol: &SymbolId) -> Option<Reach> {
        let at = |n: &Node| n.symbol.as_ref() == Some(symbol);
        self.reach(self.nodes.iter().position(at)?)
    }

    /// Every function of the output that can run into something.
    pub fn all(&self) -> BTreeMap<SymbolId, Reach> {
        let mut found = BTreeMap::new();
        for (at, node) in self.nodes.iter().enumerate() {
            if let Some(symbol) = &node.symbol
                && let Some(reach) = self.reach(at)
            {
                found.entry(symbol.clone()).or_insert(reach);
            }
        }
        found
    }

    /// The function `name` of the file-level module `module`.
    pub fn free(&self, module: &str, name: &str) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| n.owner.is_none() && n.function == name && n.module == [module])
    }

    pub fn of_symbol(&self, symbol: &SymbolId) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| n.symbol.as_ref() == Some(symbol))
    }

    /// The method `name` of the type that holds the function of `symbol`.
    pub fn sibling(&self, symbol: &SymbolId, name: &str) -> Option<usize> {
        let owner = self.nodes[self.of_symbol(symbol)?].owner.as_ref()?;
        self.nodes
            .iter()
            .position(|n| n.owner.as_ref() == Some(owner) && n.function == name)
    }

    /// Whether the node itself is not converted.
    pub fn is_stub(&self, node: usize) -> bool {
        self.nodes[node].stub
    }

    /// The shortest paths from a node to the stubs it can reach, and what
    /// could not be told on the way.
    pub fn reach(&self, start: usize) -> Option<Reach> {
        if self.nodes[start].kept {
            return None;
        }
        let mut from = BTreeMap::from([(start, start)]);
        let mut queue = VecDeque::from([start]);
        let mut found = Reach::default();
        let mut unknown: BTreeSet<String> = self.unread.iter().cloned().collect();
        while let Some(at) = queue.pop_front() {
            let node = &self.nodes[at];
            if node.stub || node.kept {
                if node.kept {
                    unknown.insert(node.name.clone());
                    continue;
                }
                if found.stops.len() == SHOWN {
                    found.more += 1;
                    continue;
                }
                let mut path = vec![node.name.clone()];
                let mut back = at;
                while back != start {
                    back = from[&back];
                    path.push(self.nodes[back].name.clone());
                }
                path.reverse();
                found.stops.push(path);
                continue;
            }
            for (called, may_be) in &node.untold {
                let may_stop = |n: &usize| self.bad[*n] || self.nodes[*n].kept;
                if may_be.is_empty() || may_be.iter().any(may_stop) {
                    unknown.insert(called.clone());
                }
            }
            for &to in &node.edges {
                if let std::collections::btree_map::Entry::Vacant(free) = from.entry(to) {
                    free.insert(at);
                    queue.push_back(to);
                }
            }
        }
        found.unknown = unknown.into_iter().collect();
        (!found.stops.is_empty() || !found.unknown.is_empty()).then_some(found)
    }
}

fn path_attribute(module: &syn::ItemMod) -> Option<String> {
    module.attrs.iter().find_map(|a| match &a.meta {
        syn::Meta::NameValue(pair) if pair.path.is_ident("path") => match &pair.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(s.value()),
            _ => None,
        },
        _ => None,
    })
}

/// The first reading: every name of the project.
struct Reader<'r, 'a> {
    names: &'r mut Names<'a>,
    nodes: &'r mut Vec<Node>,
    bodies: &'r mut Vec<Body<'a>>,
    rendered: &'r conv_core::model::RenderedFile,
    kept: bool,
    route: bool,
}

fn joined(module: &[String], name: impl ToString) -> Path {
    let mut path = module.to_vec();
    path.push(name.to_string());
    path
}

fn generics(of: &syn::Generics) -> impl Iterator<Item = String> + '_ {
    of.type_params().map(|p| p.ident.to_string())
}

impl<'a> Reader<'_, 'a> {
    fn items(&mut self, items: &'a [syn::Item], module: &[String]) {
        for item in items {
            match item {
                syn::Item::Use(import) => self.import(&import.tree, module, &mut Vec::new()),
                syn::Item::Mod(inner) => {
                    let inside = joined(module, &inner.ident);
                    self.names.modules.insert(inside.clone());
                    if let Some((_, items)) = &inner.content {
                        self.items(items, &inside);
                    }
                }
                syn::Item::Struct(item) => {
                    let name = joined(module, &item.ident);
                    self.names.types.insert(name.clone());
                    for field in &item.fields {
                        let Some(ident) = &field.ident else { continue };
                        self.names.fields.insert(
                            (name.clone(), ident.to_string()),
                            (module.to_vec(), &field.ty),
                        );
                        if let Some(function) = serde_default(field) {
                            let defaults = self.names.defaults.entry(name.clone()).or_default();
                            defaults.push((module.to_vec(), function));
                        }
                    }
                }
                syn::Item::Enum(item) => {
                    self.names.types.insert(joined(module, &item.ident));
                }
                syn::Item::Trait(item) => {
                    let name = joined(module, &item.ident);
                    self.names.traits.insert(name.clone());
                    for member in &item.items {
                        if let syn::TraitItem::Fn(function) = member
                            && let Some(block) = &function.default
                        {
                            self.function(
                                module,
                                Some(&name),
                                &function.sig,
                                block,
                                generics(&item.generics).collect(),
                            );
                        }
                    }
                }
                syn::Item::Fn(function) => {
                    let node = self.function(
                        module,
                        None,
                        &function.sig,
                        &function.block,
                        BTreeSet::new(),
                    );
                    self.names
                        .free
                        .insert(joined(module, &function.sig.ident), node);
                }
                syn::Item::Impl(block) => self.implementation(block, module),
                _ => {}
            }
        }
    }

    fn implementation(&mut self, block: &'a syn::ItemImpl, module: &[String]) {
        let syn::Type::Path(of) = &*block.self_ty else {
            return;
        };
        let Some(owner) = self.written(module, &of.path) else {
            return;
        };
        if let Some((path, _)) = &block.trait_
            && let Some(interface) = self.written(module, path)
        {
            let those = self.names.implemented.entry(interface).or_default();
            those.push(owner.clone());
        }
        if owner == SENDER {
            self.names.types.insert(owner.clone());
        }
        let outer: BTreeSet<String> = generics(&block.generics).collect();
        for member in &block.items {
            if let syn::ImplItem::Fn(function) = member {
                self.function(
                    module,
                    Some(&owner),
                    &function.sig,
                    &function.block,
                    outer.clone(),
                );
            }
        }
    }

    /// A name of a type where it is declared or imported in this module. The
    /// written output declares a type before or in the file that implements it.
    fn written(&self, module: &[String], path: &syn::Path) -> Option<Path> {
        let segments: Path = path.segments.iter().map(|s| s.ident.to_string()).collect();
        Some(match segments.first()?.as_str() {
            "crate" => segments[1..].to_vec(),
            first => match self.names.imports.get(module).and_then(|i| i.get(first)) {
                Some(import) => import.iter().chain(&segments[1..]).cloned().collect(),
                None => module.iter().chain(&segments).cloned().collect(),
            },
        })
    }

    fn function(
        &mut self,
        module: &[String],
        owner: Option<&Path>,
        signature: &'a syn::Signature,
        block: &'a syn::Block,
        mut outer: BTreeSet<String>,
    ) -> usize {
        let line = u32::try_from(signature.ident.span().start().line).unwrap_or(0);
        let symbol = self.rendered.symbol_at(line).cloned();
        let function = signature.ident.to_string();
        let name = match (&symbol, owner) {
            (Some(symbol), _) => {
                let full = symbol.0.rsplit_once('#').map_or(&*symbol.0, |(_, n)| n);
                full.rsplit_once('~').map_or(full, |(n, _)| n).to_owned()
            }
            (None, Some(owner)) => {
                format!("{}.{function}", owner.last().map_or("", String::as_str))
            }
            (None, None) => function.clone(),
        };
        let node = self.nodes.len();
        let arity = signature
            .inputs
            .iter()
            .filter(|a| matches!(a, syn::FnArg::Typed(_)))
            .count();
        let mut marker = Marker(false);
        marker.visit_block(block);
        self.nodes.push(Node {
            symbol,
            name,
            module: module.to_vec(),
            owner: owner.cloned(),
            function: function.clone(),
            arity,
            stub: marker.0,
            kept: self.kept,
            edges: Vec::new(),
            untold: Vec::new(),
            caller: caller::Use::default(),
        });
        if let Some(owner) = owner {
            let methods = self
                .names
                .methods
                .entry((owner.clone(), function.clone()))
                .or_default();
            methods.push(node);
            self.names.named.entry(function).or_default().push(node);
        }
        outer.extend(generics(&signature.generics));
        if let syn::ReturnType::Type(_, ty) = &signature.output {
            self.names.returns.insert(node, (module.to_vec(), ty));
        }
        self.bodies.push(Body {
            node,
            signature,
            block,
            generics: outer,
            route: self.route,
        });
        node
    }

    fn import(&mut self, tree: &syn::UseTree, module: &[String], prefix: &mut Path) {
        match tree {
            syn::UseTree::Path(path) => {
                if path.ident != "crate" {
                    prefix.push(path.ident.to_string());
                }
                self.import(&path.tree, module, prefix);
                if path.ident != "crate" {
                    prefix.pop();
                }
            }
            syn::UseTree::Name(name) => {
                let imports = self.names.imports.entry(module.to_vec()).or_default();
                imports.insert(name.ident.to_string(), joined(prefix, &name.ident));
            }
            syn::UseTree::Group(group) => {
                for tree in &group.items {
                    self.import(tree, module, prefix);
                }
            }
            _ => {}
        }
    }
}

fn serde_default(field: &syn::Field) -> Option<Path> {
    let mut found = None;
    for attribute in field.attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let _ = attribute.parse_nested_meta(|meta| {
            if let Ok(value) = meta.value() {
                let text: syn::LitStr = value.parse()?;
                if meta.path.is_ident("default") {
                    found = Some(text.value().split("::").map(str::to_owned).collect());
                }
            }
            Ok(())
        });
    }
    found
}

/// Whether a body says it is not converted.
struct Marker(bool);

impl<'ast> Visit<'ast> for Marker {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        self.0 |= m.path.is_ident("unimplemented") || m.path.is_ident("todo");
    }
    fn visit_expr_path(&mut self, e: &'ast syn::ExprPath) {
        let last = e.path.segments.last();
        self.0 |= last.is_some_and(|s| s.ident == "not_converted");
    }
    fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
        // A form body is refused before the handler; any other request goes on.
        if refuses_a_form(&e.cond) {
            if let Some((_, other)) = &e.else_branch {
                self.visit_expr(other);
            }
            return;
        }
        visit::visit_expr_if(self, e);
    }
}

fn ends_with(path: &syn::Path, names: &[&str]) -> bool {
    let from = path.segments.len().checked_sub(names.len());
    from.is_some_and(|from| {
        path.segments
            .iter()
            .skip(from)
            .zip(names)
            .all(|(s, name)| s.ident == name)
    })
}

/// Whether `cond` is `crate::conv_runtime::is_form(..)` or `form_binds(..)`.
fn refuses_a_form(cond: &syn::Expr) -> bool {
    let syn::Expr::Call(call) = cond else {
        return false;
    };
    let syn::Expr::Path(called) = &*call.func else {
        return false;
    };
    let names = called.path.segments.iter().map(|s| s.ident.to_string());
    let names: Vec<String> = names.collect();
    matches!(
        names.iter().map(String::as_str).collect::<Vec<_>>()[..],
        ["crate", "conv_runtime", "is_form" | "form_binds"]
    )
}

/// The second reading: the calls of one body.
struct Walk<'n, 'a> {
    names: &'n Names<'a>,
    nodes: &'n [Node],
    module: &'n [String],
    owner: Option<&'n Path>,
    generics: &'n BTreeSet<String>,
    locals: BTreeMap<String, Ty>,
    /// Locals that are a closure written in this body.
    closures: BTreeSet<String>,
    edges: Vec<usize>,
    untold: Vec<(String, Vec<usize>)>,
}

/// What a path of the text means.
enum Meant {
    Functions(Vec<usize>),
    /// Of a generic type: any function of the name.
    AnyOf(String),
    /// Outside the project, or a derived function.
    Other,
}

fn read(
    names: &Names<'_>,
    nodes: &[Node],
    body: &Body<'_>,
) -> (Vec<usize>, Vec<(String, Vec<usize>)>) {
    let node = &nodes[body.node];
    let mut walk = Walk {
        names,
        nodes,
        module: &node.module,
        owner: node.owner.as_ref(),
        generics: &body.generics,
        locals: BTreeMap::new(),
        closures: BTreeSet::new(),
        edges: Vec::new(),
        untold: Vec::new(),
    };
    for input in &body.signature.inputs {
        if let syn::FnArg::Typed(input) = input {
            let ty = walk.ty(&input.ty, 0);
            walk.bind(&input.pat, ty);
            if body.route {
                walk.read_by_serde(&input.ty);
            }
        }
    }
    walk.visit_block(body.block);
    (walk.edges, walk.untold)
}

impl<'a> Walk<'_, 'a> {
    /// The absolute path, or `None` for what is not of the project.
    fn absolute(&self, module: &[String], segments: &[String]) -> Option<Path> {
        let first = segments.first()?.as_str();
        let rest = &segments[1..];
        let chain = |start: &[String]| start.iter().chain(rest).cloned().collect();
        match first {
            "crate" => Some(rest.to_vec()),
            "Self" => self.owner.map(|o| chain(o)),
            "super" => Some(chain(module.split_last()?.1)),
            "self" => Some(chain(module)),
            _ => {
                if let Some(import) = self.names.imports.get(module).and_then(|i| i.get(first)) {
                    return Some(chain(import));
                }
                let local = joined(module, first);
                let known = self.names.types.contains(&local)
                    || self.names.traits.contains(&local)
                    || self.names.modules.contains(&local)
                    || self.names.free.contains_key(&local);
                known.then(|| chain(&local))
            }
        }
    }

    fn ty_in(&self, module: &[String], ty: &syn::Type, depth: usize) -> Ty {
        if depth > DEEPEST {
            return Ty::Unknown;
        }
        let inner = |t: &syn::Type| self.ty_in(module, t, depth + 1);
        match ty {
            syn::Type::Reference(r) => inner(&r.elem),
            syn::Type::Paren(p) => inner(&p.elem),
            syn::Type::Group(g) => inner(&g.elem),
            syn::Type::TraitObject(t) => self.bounds(module, &t.bounds),
            syn::Type::ImplTrait(t) => self.bounds(module, &t.bounds),
            syn::Type::Path(path) => {
                let Some(last) = path.path.segments.last() else {
                    return Ty::Unknown;
                };
                let argument = || match &last.arguments {
                    syn::PathArguments::AngleBracketed(a) => a.args.iter().find_map(|a| match a {
                        syn::GenericArgument::Type(t) => Some(inner(t)),
                        _ => None,
                    }),
                    _ => None,
                };
                let segments: Path = path
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect();
                if segments.len() == 1 && self.generics.contains(&segments[0]) {
                    return Ty::Unknown;
                }
                if let Some(full) = self.absolute(module, &segments)
                    && (self.names.types.contains(&full) || self.names.traits.contains(&full))
                {
                    return Ty::Project(full);
                }
                match last.ident.to_string().as_str() {
                    "Box" | "Arc" | "Rc" => argument().unwrap_or(Ty::Unknown),
                    "AppResult" | "Result" | "Option" => {
                        Ty::Wrapped(Box::new(argument().unwrap_or(Ty::Unknown)))
                    }
                    _ => Ty::Other,
                }
            }
            _ => Ty::Other,
        }
    }

    fn bounds(
        &self,
        module: &[String],
        bounds: &Punctuated<syn::TypeParamBound, syn::Token![+]>,
    ) -> Ty {
        bounds
            .iter()
            .find_map(|b| match b {
                syn::TypeParamBound::Trait(t) => {
                    let segments: Path = t
                        .path
                        .segments
                        .iter()
                        .map(|s| s.ident.to_string())
                        .collect();
                    let full = self.absolute(module, &segments)?;
                    self.names
                        .traits
                        .contains(&full)
                        .then_some(Ty::Project(full))
                }
                _ => None,
            })
            .unwrap_or(Ty::Unknown)
    }

    fn ty(&self, ty: &syn::Type, depth: usize) -> Ty {
        self.ty_in(self.module, ty, depth)
    }

    fn bind(&mut self, pattern: &syn::Pat, ty: Ty) {
        match pattern {
            syn::Pat::Ident(p) => {
                self.closures.remove(&p.ident.to_string());
                self.locals.insert(p.ident.to_string(), ty);
            }
            syn::Pat::Type(p) => {
                let written = self.ty(&p.ty, 0);
                self.bind(&p.pat, written);
            }
            _ => {
                let mut every = Bindings(Vec::new());
                every.visit_pat(pattern);
                for name in every.0 {
                    self.closures.remove(&name);
                    self.locals.insert(name, Ty::Unknown);
                }
            }
        }
    }

    /// The methods `name` of a type, or of every type behind a trait.
    fn of_type(&self, ty: &[String], name: &str) -> Vec<usize> {
        let get = |owner: &[String]| {
            let key = (owner.to_vec(), name.to_owned());
            self.names.methods.get(&key).cloned().unwrap_or_default()
        };
        let mut found = get(ty);
        if self.names.traits.contains(ty) {
            for owner in self.names.implemented.get(ty).into_iter().flatten() {
                found.extend(get(owner));
            }
        } else if found.is_empty() {
            for (interface, owners) in &self.names.implemented {
                if owners.iter().any(|o| o == ty) {
                    found.extend(get(interface));
                }
            }
        }
        found
    }

    fn meant(&self, path: &syn::Path) -> Meant {
        let segments: Path = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some(name) = segments.last() else {
            return Meant::Other;
        };
        if segments.len() > 1 && self.generics.contains(&segments[0]) {
            return Meant::AnyOf(name.clone());
        }
        let Some(full) = self.absolute(self.module, &segments) else {
            return Meant::Other;
        };
        if let Some(&node) = self.names.free.get(&full) {
            return Meant::Functions(vec![node]);
        }
        match full.split_last() {
            Some((name, owner)) if !owner.is_empty() => Meant::Functions(self.of_type(owner, name)),
            _ => Meant::Other,
        }
    }

    fn any_of(&mut self, name: &str, arity: Option<usize>) {
        let may_be: Vec<usize> = self
            .names
            .named
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&n| arity.is_none_or(|a| self.nodes[n].arity == a))
            .collect();
        if !may_be.is_empty() {
            self.untold.push((name.to_owned(), may_be));
        }
    }

    fn follow(&mut self, meant: Meant) {
        match meant {
            Meant::Functions(nodes) => self.edges.extend(nodes),
            Meant::AnyOf(name) => self.any_of(&name, None),
            Meant::Other => {}
        }
    }

    /// What the functions say they return.
    fn returned(&self, nodes: &[usize], returns: &BTreeMap<usize, Ty>) -> Ty {
        let mut types = nodes.iter().filter_map(|n| returns.get(n));
        match types.next() {
            Some(first) if types.all(|t| t == first) => first.clone(),
            _ => Ty::Unknown,
        }
    }

    fn value(&self, expr: &syn::Expr, depth: usize) -> Ty {
        if depth > DEEPEST {
            return Ty::Unknown;
        }
        let inner = |e: &syn::Expr| self.value(e, depth + 1);
        let unwrapped = |ty| match ty {
            Ty::Wrapped(t) => *t,
            _ => Ty::Unknown,
        };
        match expr {
            syn::Expr::Path(p) => match p.path.get_ident() {
                Some(name) if name == "self" => {
                    self.owner.map_or(Ty::Unknown, |o| Ty::Project(o.clone()))
                }
                Some(name) => self
                    .locals
                    .get(&name.to_string())
                    .cloned()
                    .unwrap_or(Ty::Unknown),
                None => Ty::Unknown,
            },
            syn::Expr::Reference(e) => inner(&e.expr),
            syn::Expr::Paren(e) => inner(&e.expr),
            syn::Expr::Await(e) => inner(&e.base),
            syn::Expr::Try(e) => unwrapped(inner(&e.expr)),
            syn::Expr::Lit(_) | syn::Expr::Macro(_) => Ty::Other,
            syn::Expr::Struct(e) => match self.meant_type(&e.path) {
                Some(ty) => Ty::Project(ty),
                None => Ty::Other,
            },
            syn::Expr::Field(e) => {
                let (Ty::Project(owner), syn::Member::Named(name)) = (inner(&e.base), &e.member)
                else {
                    return Ty::Unknown;
                };
                match self.names.fields.get(&(owner, name.to_string())) {
                    Some((module, ty)) => self.ty_in(module, ty, depth + 1),
                    None => Ty::Unknown,
                }
            }
            syn::Expr::Call(e) => {
                let syn::Expr::Path(function) = &*e.func else {
                    return Ty::Unknown;
                };
                // The handler of a transaction is changed through its `Arc`.
                if ends_with(&function.path, &["Arc", "get_mut"])
                    && let Some(shared) = e.args.first()
                {
                    return Ty::Wrapped(Box::new(inner(shared)));
                }
                match self.meant(&function.path) {
                    Meant::Functions(nodes) if !nodes.is_empty() => {
                        self.returned(&nodes, &self.returns(&nodes))
                    }
                    // A derived `default`, or a variant.
                    _ => match self.meant_type(&function.path) {
                        Some(ty) => Ty::Project(ty),
                        None => Ty::Unknown,
                    },
                }
            }
            syn::Expr::MethodCall(e) => {
                let receiver = inner(&e.receiver);
                let name = e.method.to_string();
                if let Ty::Project(ty) = &receiver {
                    let nodes = self.of_type(ty, &name);
                    if !nodes.is_empty() {
                        return self.returned(&nodes, &self.returns(&nodes));
                    }
                }
                match name.as_str() {
                    "clone" => receiver,
                    "unwrap" | "expect" => unwrapped(receiver),
                    "ok_or_else" if matches!(receiver, Ty::Wrapped(_)) => receiver,
                    _ if receiver == Ty::Other => Ty::Other,
                    _ => Ty::Unknown,
                }
            }
            _ => Ty::Unknown,
        }
    }

    /// The type that `a::Type::function` or `Type { .. }` names.
    fn meant_type(&self, path: &syn::Path) -> Option<Path> {
        let segments: Path = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let mut full = self.absolute(self.module, &segments)?;
        if !self.names.types.contains(&full) {
            full.pop();
        }
        self.names.types.contains(&full).then_some(full)
    }

    fn returns(&self, nodes: &[usize]) -> BTreeMap<usize, Ty> {
        nodes
            .iter()
            .filter_map(|&n| {
                let (module, ty) = self.names.returns.get(&n)?;
                let there = Walk {
                    names: self.names,
                    nodes: self.nodes,
                    module,
                    owner: self.nodes[n].owner.as_ref(),
                    generics: self.generics,
                    locals: BTreeMap::new(),
                    closures: BTreeSet::new(),
                    edges: Vec::new(),
                    untold: Vec::new(),
                };
                Some((n, there.ty(ty, 0)))
            })
            .collect()
    }

    /// What serde calls to read a request: the defaults of the types in `ty`.
    fn read_by_serde(&mut self, ty: &syn::Type) {
        let mut paths = TypePaths(Vec::new());
        paths.visit_type(ty);
        let mut work: Vec<Path> = paths
            .0
            .iter()
            .filter_map(|p| self.absolute(self.module, p))
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(ty) = work.pop() {
            if !seen.insert(ty.clone()) {
                continue;
            }
            for (module, function) in self.names.defaults.get(&ty).into_iter().flatten() {
                if let Some(full) = self.absolute(module, function)
                    && let Some((name, owner)) = full.split_last()
                {
                    self.edges.extend(self.of_type(owner, name));
                }
            }
            for ((owner, _), (module, field)) in &self.names.fields {
                if *owner == ty {
                    let mut paths = TypePaths(Vec::new());
                    paths.visit_type(field);
                    work.extend(paths.0.iter().filter_map(|p| self.absolute(module, p)));
                }
            }
        }
    }

    /// A macro whose arguments are not expressions: the names before `(..)`.
    fn tokens(&mut self, stream: TokenStream) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        for (at, token) in tokens.iter().enumerate() {
            let TokenTree::Group(group) = token else {
                continue;
            };
            self.tokens(group.stream());
            if group.delimiter() != Delimiter::Parenthesis {
                continue;
            }
            if let Some(TokenTree::Ident(name)) = at.checked_sub(1).map(|i| &tokens[i]) {
                self.any_of(&name.to_string(), None);
            }
        }
    }
}

struct Bindings(Vec<String>);

impl<'ast> Visit<'ast> for Bindings {
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        self.0.push(p.ident.to_string());
    }
}

struct TypePaths(Vec<Path>);

impl<'ast> Visit<'ast> for TypePaths {
    fn visit_type_path(&mut self, p: &'ast syn::TypePath) {
        let segments = p.path.segments.iter().map(|s| s.ident.to_string());
        self.0.push(segments.collect());
        visit::visit_type_path(self, p);
    }
}

impl<'ast> Visit<'ast> for Walk<'_, '_> {
    /// A name is what it was again where its block ends.
    fn visit_block(&mut self, block: &'ast syn::Block) {
        let outer = (self.locals.clone(), self.closures.clone());
        visit::visit_block(self, block);
        (self.locals, self.closures) = outer;
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        let mut ty = Ty::Unknown;
        if let Some(init) = &local.init {
            self.visit_expr(&init.expr);
            ty = self.value(&init.expr, 0);
            if let Some((_, other)) = &init.diverge {
                self.visit_expr(other);
            }
        }
        self.bind(&local.pat, ty);
        if let syn::Pat::Ident(name) = &local.pat
            && let Some(init) = &local.init
            && matches!(*init.expr, syn::Expr::Closure(_))
        {
            self.closures.insert(name.ident.to_string());
        }
    }

    fn visit_pat(&mut self, pattern: &'ast syn::Pat) {
        // A closure, a `for`, a `match` arm: the name hides an earlier one.
        self.bind(pattern, Ty::Unknown);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        match &*call.func {
            // A closure written here: its body is read with this one.
            syn::Expr::Paren(p) if matches!(*p.expr, syn::Expr::Closure(_)) => {
                self.visit_expr(&p.expr);
            }
            syn::Expr::Path(function) => match function.path.get_ident() {
                Some(name) if self.closures.contains(&name.to_string()) => {}
                Some(name) if self.locals.contains_key(&name.to_string()) => {
                    self.untold.push((name.to_string(), Vec::new()));
                }
                _ => {
                    let meant = self.meant(&function.path);
                    self.follow(meant);
                }
            },
            // A function kept in a value: nothing says which.
            other => {
                self.untold.push(("a function value".into(), Vec::new()));
                self.visit_expr(other);
            }
        }
        for argument in &call.args {
            self.visit_expr(argument);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.visit_expr(&call.receiver);
        for argument in &call.args {
            self.visit_expr(argument);
        }
        let name = call.method.to_string();
        match self.value(&call.receiver, 0) {
            Ty::Project(ty) => {
                let found = self.of_type(&ty, &name);
                self.edges.extend(found);
            }
            Ty::Other | Ty::Wrapped(_) => {}
            Ty::Unknown => self.any_of(&name, Some(call.args.len())),
        }
    }

    /// A function or a static that is named without being called.
    fn visit_expr_path(&mut self, e: &'ast syn::ExprPath) {
        let shadowed = e
            .path
            .get_ident()
            .is_some_and(|n| self.locals.contains_key(&n.to_string()));
        if !shadowed {
            let meant = self.meant(&e.path);
            self.follow(meant);
        }
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let parsed =
            Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated.parse2(m.tokens.clone());
        match parsed {
            Ok(arguments) => {
                for argument in &arguments {
                    self.visit_expr(argument);
                }
            }
            Err(_) => self.tokens(m.tokens.clone()),
        }
    }
}

#[cfg(test)]
mod caller_tests;
#[cfg(test)]
mod tests;
