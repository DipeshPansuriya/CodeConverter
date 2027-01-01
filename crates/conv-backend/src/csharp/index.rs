//! Symbols of one C# file, by tree-sitter. PLAN.md step 5.
//!
//! Symbols come out flat and in source order. Spans are byte offsets into the
//! text as given (BOM and CRLF included). What has no symbol kind of its own is
//! reported as a diagnostic, never dropped silently.
//!
//! The grammar reads only the first branch of an `#if`. Each other branch is
//! read by parsing the file again with the rest of that `#if` blanked out, so
//! offsets and lines stay those of the source.

use std::collections::HashMap;
use std::ops::Range;

use conv_core::model::{
    Diagnostic, FileIndex, Location, Outcome, Param, Severity, SourceFile, Span, Symbol, SymbolId,
    SymbolKind,
};
use tree_sitter::{Node, Parser, Tree};

/// Enough to show where a broken file is broken without flooding the report.
const MAX_SYNTAX_WARNINGS: usize = 20;
/// Parses of one file for its `#elif` and `#else` branches.
const MAX_BRANCH_PARSES: usize = 16;
/// The modifier of a method without a body.
pub(super) const NO_BODY: &str = conv_core::report::NO_BODY;
/// Namespaces and types inside one another. Each name holds all those around
/// it, so the work grows with the square of the depth. Written code has a few.
pub(super) const DEEPEST_NESTING: usize = 32;
/// Members of one type. Several steps look through all the others for each one,
/// so the work grows with the square of the number. Written code has far fewer.
pub(super) const MOST_MEMBERS: usize = 2_000;

/// How many members the body of a type has, those in `#if` blocks too.
pub(super) fn members(body: Node<'_>) -> usize {
    let mut work = vec![body];
    let mut count = 0;
    while let Some(node) = work.pop() {
        for child in node.named_children(&mut node.walk()) {
            if child.kind().starts_with("preproc") {
                work.push(child);
            } else if child.kind() != "comment" {
                count += 1;
            }
        }
    }
    count
}
const ROUTE_VERBS: [&str; 5] = ["MapGet", "MapPost", "MapPut", "MapDelete", "MapPatch"];

pub(super) fn index(file: &SourceFile) -> Outcome<FileIndex> {
    let mut parser = Parser::new();
    let tree = parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .ok()
        .and_then(|()| parser.parse(&file.text, None));
    let mut main = Walk::new(file);
    match tree {
        Some(tree) => {
            main.read(tree.root_node());
            main.other_branches(&mut parser, tree);
        }
        None => main.notes.push(Note {
            at: 0,
            symbol: None,
            diagnostic: Diagnostic::new(Severity::Error, "the C# parser could not read this file"),
        }),
    }
    main.finish()
}

/// A symbol before it has an id.
struct Found {
    symbol: Symbol,
    /// Index of the enclosing type.
    parent: Option<usize>,
    /// The property an accessor belongs to.
    property: Option<String>,
}

impl Found {
    /// The same in every parse of the file.
    fn key(&self) -> (usize, u8, String, Option<String>) {
        (
            self.symbol.span.start_byte,
            self.symbol.kind as u8,
            self.symbol.name.clone(),
            self.property.clone(),
        )
    }
}

struct Note {
    /// Byte offset it is about: tells which branch it comes from.
    at: usize,
    symbol: Option<usize>,
    diagnostic: Diagnostic,
}

/// The `#elif` and `#else` branches of one `#if`.
struct Group {
    /// Start of the `#if` line.
    start: usize,
    end: usize,
    /// The code of each branch after the first, without directive lines.
    branches: Vec<Range<usize>>,
}

fn line_start(text: &str, at: usize) -> usize {
    text.get(..at)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |i| i + 1)
}

/// The word of a directive line: `if`, `endif` and so on.
fn directive(line: &str) -> Option<String> {
    let line = line.trim_start().strip_prefix('#')?.trim_start();
    line.split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .map(str::to_owned)
}

/// Where the number of open `#if` blocks changes: the start of the line and
/// the number from there on. Read once for the file, not for each member.
fn if_depths(text: &str) -> Vec<(usize, usize)> {
    let mut depth = 0usize;
    let mut at = 0;
    let mut changes = Vec::new();
    for line in text.split_inclusive('\n') {
        match directive(line).as_deref() {
            Some("if") => depth += 1,
            Some("endif") => depth = depth.saturating_sub(1),
            _ => {
                at += line.len();
                continue;
            }
        }
        changes.push((at, depth));
        at += line.len();
    }
    changes
}

/// Whether the declaration starts inside an `#if`, or has one before its
/// body: a build may leave it, or its attributes, out.
fn in_if(text: &str, depths: &[(usize, usize)], start: usize, end: usize) -> bool {
    let before = depths.partition_point(|&(line, _)| line < start);
    let depth = before.checked_sub(1).map_or(0, |i| depths[i].1);
    let declaration = text.get(start..end).unwrap_or("");
    let header = declaration.split(['{', ';']).next().unwrap_or("");
    depth > 0
        || header
            .lines()
            .any(|l| directive(l).as_deref() == Some("if"))
}

/// `#if` lines that have `#elif` or `#else` branches, in source order.
fn groups(text: &str, tree: &Tree) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut open = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        match node.kind() {
            "preproc_if" => open.push(line_start(text, node.start_byte())),
            "preproc_endif" => {
                open.pop();
            }
            "preproc_else" => {
                if let Some(&start) = open.last() {
                    groups.push(Group {
                        start,
                        end: node.end_byte(),
                        branches: branches(text, node.byte_range()),
                    });
                }
            }
            _ => {}
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return groups;
            }
        }
    }
}

/// Splits the text from the first `#elif`/`#else` to `#endif` at the directive
/// lines of its own level.
fn branches(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let mut branches: Vec<Range<usize>> = Vec::new();
    let mut depth = 0usize;
    let mut at = range.start;
    let whole = text.get(range.clone()).unwrap_or("");
    for line in whole.split_inclusive('\n') {
        let next = at + line.len();
        let directive = line.trim_start().strip_prefix('#').map(str::trim_start);
        let word = directive.and_then(|d| d.split(|c: char| !c.is_ascii_alphabetic()).next());
        match word {
            Some("if") => depth += 1,
            Some("endif") => depth = depth.saturating_sub(1),
            Some("elif" | "else") if depth == 0 => {
                if let Some(last) = branches.last_mut() {
                    last.end = at;
                }
                branches.push(next..range.end);
            }
            _ => {}
        }
        at = next;
    }
    branches
}

/// The file with branch `n` as the code of every `#if` that has one.
fn activate(text: &str, groups: &[Group], n: usize) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for group in groups {
        let Some(branch) = group.branches.get(n) else {
            continue;
        };
        for range in [group.start..branch.start, branch.end..group.end] {
            for byte in bytes.get_mut(range).unwrap_or_default() {
                if !matches!(byte, b'\n' | b'\r') {
                    *byte = b' ';
                }
            }
        }
    }
    // Whole lines are blanked, so the text stays UTF-8.
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Where a declaration sits.
#[derive(Clone, Default)]
struct Scope {
    namespace: String,
    /// Index of the enclosing type in `Walk::found`.
    parent: Option<usize>,
    /// Namespace and type declarations around it.
    depth: usize,
    /// Inside an `extension` block: its receiver, if that has a name.
    extension: Option<Option<Param>>,
}

/// What one parse of the file gives.
struct Walk<'a> {
    file: &'a SourceFile,
    /// Each with the byte offset of its `using`.
    imports: Vec<(usize, String)>,
    found: Vec<Found>,
    notes: Vec<Note>,
    /// Top-level statements without a symbol: offset, first and last line.
    statements: Vec<(usize, u32, u32)>,
    /// Variables that hold a route group, with its prefixes, outermost first.
    route_groups: HashMap<String, Vec<String>>,
}

/// A stack instead of recursion: deeply nested input must not overflow.
type Work<'t> = Vec<(Node<'t>, Scope)>;

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.children(&mut node.walk()).collect()
}

fn child_of<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    children(node).into_iter().find(|c| c.kind() == kind)
}

/// Puts the children on the stack so that they are taken in source order. A
/// file scoped namespace also covers the siblings that follow it.
fn push_children<'t>(work: &mut Work<'t>, node: Node<'t>, mut scope: Scope, file: &str) {
    let mut found = Vec::new();
    for child in children(node) {
        if child.kind() == "file_scoped_namespace_declaration"
            && let Some(name) = child.child_by_field_name("name")
        {
            scope.namespace = join(&scope.namespace, file.get(name.byte_range()).unwrap_or(""));
        }
        found.push((child, scope.clone()));
    }
    work.extend(found.into_iter().rev());
}

fn join(outer: &str, name: &str) -> String {
    if outer.is_empty() {
        name.to_owned()
    } else {
        format!("{outer}.{name}")
    }
}

impl<'a> Walk<'a> {
    fn new(file: &'a SourceFile) -> Self {
        Self {
            file,
            imports: Vec::new(),
            found: Vec::new(),
            notes: Vec::new(),
            statements: Vec::new(),
            route_groups: HashMap::new(),
        }
    }

    fn read(&mut self, root: Node<'_>) {
        self.declarations(root);
        self.scan(root);
    }

    fn text(&self, node: Node<'_>) -> &'a str {
        self.file.text.get(node.byte_range()).unwrap_or("")
    }

    fn field(&self, node: Node<'_>, field: &str) -> Option<String> {
        node.child_by_field_name(field)
            .map(|n| self.text(n).to_owned())
    }

    fn texts(&self, node: Node<'_>, kind: &str) -> Vec<String> {
        children(node)
            .into_iter()
            .filter(|c| c.kind() == kind)
            .map(|c| self.text(c).to_owned())
            .collect()
    }

    fn location(&self, start: usize) -> Location {
        let before = self.file.text.get(..start).unwrap_or("");
        let line = &before[line_start(before, before.len())..];
        Location {
            path: self.file.path.clone(),
            line: before.matches('\n').count() as u32 + 1,
            column: line.trim_start_matches('\u{feff}').chars().count() as u32 + 1,
        }
    }

    fn report(&mut self, severity: Severity, node: Node<'_>, message: impl Into<String>) {
        let mut diagnostic = Diagnostic::new(severity, message);
        diagnostic.location = Some(self.location(node.start_byte()));
        self.notes.push(Note {
            at: node.start_byte(),
            symbol: None,
            diagnostic,
        });
    }

    /// Reads the `#elif` and `#else` branches, and those nested in them.
    fn other_branches(&mut self, parser: &mut Parser, tree: Tree) {
        let whole = 0..self.file.text.len();
        let mut queue = vec![(self.file.text.clone(), tree, vec![whole])];
        let mut parses = 0;
        while let Some((text, tree, ranges)) = queue.pop() {
            let mut found = groups(&text, &tree);
            found.retain(|g| ranges.iter().any(|r| r.contains(&g.start)));
            let count = found.iter().map(|g| g.branches.len()).max().unwrap_or(0);
            for n in 0..count {
                let allowed: Vec<_> = found
                    .iter()
                    .filter_map(|g| g.branches.get(n).cloned())
                    .collect();
                parses += 1;
                let variant = activate(&text, &found, n);
                let parsed = (parses <= MAX_BRANCH_PARSES)
                    .then(|| parser.parse(&variant, None))
                    .flatten();
                let Some(tree) = parsed else {
                    let at = allowed.first().map_or(0, |r| r.start);
                    let message = "#else: too many branches, this one is not read";
                    let mut diagnostic = Diagnostic::new(Severity::Manual, message);
                    diagnostic.location = Some(self.location(at));
                    self.notes.push(Note {
                        at,
                        symbol: None,
                        diagnostic,
                    });
                    return;
                };
                let mut walk = Walk::new(self.file);
                walk.read(tree.root_node());
                self.merge(walk, &allowed);
                queue.push((variant, tree, allowed));
            }
        }
    }

    /// Takes over what another parse found inside the `allowed` ranges.
    fn merge(&mut self, other: Walk<'_>, allowed: &[Range<usize>]) {
        let inside = |at: usize| allowed.iter().any(|r| r.contains(&at));
        let mut known: HashMap<_, _> = self
            .found
            .iter()
            .enumerate()
            .map(|(i, f)| (f.key(), i))
            .collect();
        // Index in `other` to index here; parents come before their members.
        let mut here: Vec<Option<usize>> = Vec::with_capacity(other.found.len());
        for mut found in other.found {
            let key = found.key();
            let at = known.get(&key).copied().or_else(|| {
                inside(found.symbol.span.start_byte).then(|| {
                    found.parent = found.parent.and_then(|p| here[p]);
                    found.symbol.modifiers.push("#else".into());
                    self.found.push(found);
                    known.insert(key, self.found.len() - 1);
                    self.found.len() - 1
                })
            });
            here.push(at);
        }
        for mut note in other.notes {
            if inside(note.at) {
                note.symbol = note.symbol.and_then(|s| here[s]);
                self.notes.push(note);
            }
        }
        self.imports
            .extend(other.imports.into_iter().filter(|(at, _)| inside(*at)));
        self.statements
            .extend(other.statements.into_iter().filter(|s| inside(s.0)));
    }

    /// Ids, parents and the notes that need them.
    fn finish(mut self) -> Outcome<FileIndex> {
        let count = self.found.len();
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| self.found[i].symbol.span.start_byte);
        // A route has no parent yet: it is the type around it.
        let mut around: Vec<usize> = Vec::new();
        for &i in &order {
            let span = self.found[i].symbol.span;
            while around
                .last()
                .is_some_and(|&t| self.found[t].symbol.span.end_byte <= span.start_byte)
            {
                around.pop();
            }
            match self.found[i].symbol.kind {
                SymbolKind::Endpoint => {
                    if let Some(&owner) = around.last() {
                        self.found[i].parent = Some(owner);
                        self.found[i].symbol.namespace = self.found[owner].symbol.namespace.clone();
                    }
                }
                SymbolKind::Class
                | SymbolKind::Record
                | SymbolKind::Struct
                | SymbolKind::Interface => around.push(i),
                _ => {}
            }
        }
        let mut names = vec![String::new(); count];
        let mut ids: Vec<Option<SymbolId>> = vec![None; count];
        let mut ordinals: HashMap<String, u32> = HashMap::new();
        for &i in &order {
            let found = &self.found[i];
            let mut name = found.parent.map_or_else(String::new, |p| names[p].clone());
            if let Some(property) = &found.property {
                name = join(&name, property);
            }
            name = join(&name, &found.symbol.name);
            let ordinal = ordinals.entry(name.clone()).or_insert(0);
            *ordinal += 1;
            ids[i] = Some(SymbolId::new(&self.file.path, &name, *ordinal));
            names[i] = name;
        }

        let mut diagnostics: Vec<Diagnostic> = self
            .notes
            .into_iter()
            .map(|note| {
                let mut diagnostic = note.diagnostic;
                diagnostic.symbol = note.symbol.and_then(|s| ids[s].clone());
                diagnostic
            })
            .collect();
        let mut symbols = Vec::with_capacity(count);
        let depths = if_depths(&self.file.text);
        for &i in &order {
            let found = &mut self.found[i];
            let mut symbol = found.symbol.clone();
            symbol.id = ids[i].clone().unwrap_or_else(|| symbol.id.clone());
            symbol.parent = found.parent.and_then(|p| ids[p].clone());
            if in_if(
                &self.file.text,
                &depths,
                symbol.span.start_byte,
                symbol.span.end_byte,
            ) {
                symbol.modifiers.push("#if".into());
            }
            manual_notes(&self.file.path, &symbol, &names[i], &mut diagnostics);
            symbols.push(symbol);
        }

        self.statements.sort_unstable();
        self.statements.dedup();
        if let Some(&(at, ..)) = self.statements.first() {
            let mut lines: Vec<(u32, u32)> = Vec::new();
            for &(_, first, last) in &self.statements {
                match lines.last_mut() {
                    Some(run) if first <= run.1 + 1 => run.1 = run.1.max(last),
                    _ => lines.push((first, last)),
                }
            }
            let lines: Vec<String> = lines
                .iter()
                .map(|&(a, b)| {
                    if a == b {
                        a.to_string()
                    } else {
                        format!("{a}-{b}")
                    }
                })
                .collect();
            let message = format!(
                "top-level statements not converted: lines {}",
                lines.join(", ")
            );
            let mut diagnostic = Diagnostic::coded("BE-X014", message);
            let before = self.file.text.get(..at).unwrap_or("");
            diagnostic.location = Some(Location {
                path: self.file.path.clone(),
                line: before.matches('\n').count() as u32 + 1,
                column: 1,
            });
            diagnostics.push(diagnostic);
        }

        let mut imports: Vec<String> = Vec::new();
        for (_, import) in self.imports {
            if !imports.contains(&import) {
                imports.push(import);
            }
        }
        Outcome {
            value: FileIndex {
                settings: Default::default(),
                path: self.file.path.clone(),
                language: "csharp".into(),
                source_hash: self.file.hash.clone(),
                imports,
                symbols,
            },
            diagnostics,
        }
    }

    fn declarations(&mut self, root: Node<'_>) {
        let mut work = vec![(root, Scope::default())];
        while let Some((node, scope)) = work.pop() {
            self.declaration(node, scope, &mut work);
        }
    }

    fn declaration<'t>(&mut self, node: Node<'t>, scope: Scope, work: &mut Work<'t>) {
        let file = self.file.text.as_str();
        match node.kind() {
            "compilation_unit"
            | "declaration_list"
            | "enum_member_declaration_list"
            | "file_scoped_namespace_declaration"
            | "extension_body" => push_children(work, node, scope, file),
            "extension_declaration" => {
                let receiver = child_of(node, "receiver_parameter").and_then(|r| {
                    Some(Param {
                        name: self.field(r, "name")?,
                        type_name: self.field(r, "type")?,
                        attributes: self.texts(r, "attribute_list"),
                        default: None,
                    })
                });
                let inner = Scope {
                    extension: Some(receiver),
                    ..scope
                };
                if let Some(body) = child_of(node, "extension_body") {
                    push_children(work, body, inner, file);
                }
            }
            "ERROR" => self.broken(node, scope, work),
            "namespace_declaration" if self.too_deep(node, &scope) => {}
            "namespace_declaration" => {
                let name = self.field(node, "name").unwrap_or_default();
                let inner = Scope {
                    namespace: join(&scope.namespace, &name),
                    depth: scope.depth + 1,
                    ..scope
                };
                if let Some(body) = node.child_by_field_name("body") {
                    push_children(work, body, inner, file);
                }
            }
            "using_directive" => {
                let text = self.text(node).trim_end_matches(';');
                let words: Vec<_> = text.split_whitespace().filter(|w| *w != "using").collect();
                self.imports.push((node.start_byte(), words.join(" ")));
            }
            "class_declaration" => self.type_declaration(node, scope, SymbolKind::Class, work),
            "record_declaration" => self.type_declaration(node, scope, SymbolKind::Record, work),
            "struct_declaration" => self.type_declaration(node, scope, SymbolKind::Struct, work),
            "interface_declaration" => {
                self.type_declaration(node, scope, SymbolKind::Interface, work);
            }
            "enum_declaration" => self.type_declaration(node, scope, SymbolKind::Enum, work),
            "enum_member_declaration" => {
                let name = self.field(node, "name").unwrap_or_default();
                self.add(node, &scope, SymbolKind::EnumMember, name);
            }
            "method_declaration" => {
                let name = self.field(node, "name").unwrap_or_default();
                self.callable(node, &scope, SymbolKind::Method, name, "returns");
            }
            "constructor_declaration" => {
                let name = self.field(node, "name").unwrap_or_default();
                self.callable(node, &scope, SymbolKind::Constructor, name, "");
            }
            "destructor_declaration" => {
                let name = format!("~{}", self.field(node, "name").unwrap_or_default());
                self.special(node, &name, "destructor");
                self.callable(node, &scope, SymbolKind::Method, name, "");
            }
            "operator_declaration" => {
                let name = format!(
                    "operator {}",
                    self.field(node, "operator").unwrap_or_default()
                );
                self.special(node, &name, "operator");
                self.callable(node, &scope, SymbolKind::Method, name, "type");
            }
            "conversion_operator_declaration" => {
                let way = if child_of(node, "implicit").is_some() {
                    "implicit"
                } else {
                    "explicit"
                };
                let name = format!(
                    "{way} operator {}",
                    self.field(node, "type").unwrap_or_default()
                );
                self.special(node, &name, "conversion");
                self.callable(node, &scope, SymbolKind::Method, name, "type");
            }
            "property_declaration" => {
                let name = self.field(node, "name").unwrap_or_default();
                let at = self.callable(node, &scope, SymbolKind::Property, name, "type");
                let value = node
                    .child_by_field_name("value")
                    .filter(|v| v.kind() != "arrow_expression_clause")
                    .map(|v| self.text(v).to_owned());
                self.starts(at, value);
                self.accessors(node, &scope, at);
            }
            "indexer_declaration" => {
                self.special(node, "this[]", "indexer");
                let name = "this[]".into();
                let at = self.callable(node, &scope, SymbolKind::Property, name, "type");
                self.accessors(node, &scope, at);
            }
            "field_declaration" => {
                for (name, type_name) in self.variables(node) {
                    let value = self.start_of_variable(node, &name);
                    let at = self.add(node, &scope, SymbolKind::Field, name);
                    self.found[at].symbol.type_name = Some(type_name);
                    self.starts(at, value);
                }
            }
            "event_field_declaration" => {
                for (name, _) in self.variables(node) {
                    self.not_indexed(node, &scope, &format!("event {name}"));
                }
            }
            "event_declaration" | "delegate_declaration" => {
                let what = node.kind().trim_end_matches("_declaration");
                let name = self.field(node, "name").unwrap_or_default();
                self.not_indexed(node, &scope, &format!("{what} {name}"));
            }
            "global_statement" => self.statement(node, &scope),
            "global_attribute" => {
                // Kept with the imports: it can change the whole application.
                let written = self.text(node).to_owned();
                self.imports.push((node.start_byte(), written));
                self.report(Severity::Info, node, "assembly attribute is not a symbol");
            }
            other if other.ends_with("_declaration") => {
                self.not_indexed(node, &scope, &other.replace('_', " "));
            }
            _ => {}
        }
    }

    /// A top-level statement: a local function or a route mapping has a symbol
    /// of its own, everything else is listed.
    fn statement(&mut self, node: Node<'_>, scope: &Scope) {
        let Some(inner) = node.named_child(0) else {
            return;
        };
        if inner.kind() == "local_function_statement" {
            let name = self.field(inner, "name").unwrap_or_default();
            self.callable(inner, scope, SymbolKind::Function, name, "type");
            return;
        }
        // `app.MapGet(..).WithName(..);`: a route with calls chained on it.
        let mut expression = (inner.kind() == "expression_statement")
            .then(|| inner.named_child(0))
            .flatten();
        while let Some(call) = expression {
            if self.route(call).is_some() {
                return;
            }
            expression = call
                .child_by_field_name("function")
                .and_then(|f| f.child_by_field_name("expression"));
        }
        self.statements.push((
            node.start_byte(),
            node.start_position().row as u32 + 1,
            end_line(node),
        ));
    }

    /// The verb and route of a minimal API mapping.
    fn route(&self, call: Node<'_>) -> Option<(&'a str, String)> {
        let (verb, _) = self.called(call)?;
        let arguments = call.child_by_field_name("arguments")?;
        if !ROUTE_VERBS.contains(&verb) || arguments.named_child_count() < 2 {
            return None;
        }
        Some((verb, one_line(self.text(arguments.named_child(0)?))))
    }

    /// `x.Name(..)`: the name and `x`.
    fn called<'t>(&self, call: Node<'t>) -> Option<(&'a str, Node<'t>)> {
        if call.kind() != "invocation_expression" {
            return None;
        }
        let function = call.child_by_field_name("function")?;
        let name = self.text(function.child_by_field_name("name")?);
        let name = name.split('<').next().unwrap_or(name);
        Some((name, function.child_by_field_name("expression")?))
    }

    /// The `MapGroup` prefixes an expression stands for, outermost first.
    fn prefixes(&self, mut expression: Node<'_>) -> Vec<String> {
        let mut prefixes = Vec::new();
        loop {
            if let Some((name, receiver)) = self.called(expression) {
                if name == "MapGroup"
                    && let Some(argument) = expression
                        .child_by_field_name("arguments")
                        .and_then(|a| a.named_child(0))
                {
                    prefixes.push(format!("MapGroup({})", one_line(self.text(argument))));
                }
                expression = receiver;
            } else {
                if let Some(outer) = self.route_groups.get(self.text(expression)) {
                    prefixes.extend(outer.iter().rev().cloned());
                }
                prefixes.reverse();
                return prefixes;
            }
        }
    }

    /// A mapping whose handler is written in it is a function of its own; one
    /// that names a method only registers it (`mapped` reads those).
    fn endpoint(&mut self, call: Node<'_>) {
        let written = call.child_by_field_name("arguments").is_some_and(|list| {
            children(list).into_iter().skip(1).any(|argument| {
                children(argument).last().is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "lambda_expression" | "anonymous_method_expression"
                    )
                })
            })
        });
        let Some((verb, route)) = self.route(call).filter(|_| written) else {
            return;
        };
        let prefixes = self
            .called(call)
            .map(|(_, receiver)| self.prefixes(receiver))
            .unwrap_or_default();
        let name = format!("{verb} {route}");
        let at = self.add(call, &Scope::default(), SymbolKind::Endpoint, name);
        self.found[at].symbol.attributes = prefixes;
    }

    /// Remembers a variable that is given a route group.
    fn route_group(&mut self, name: Option<Node<'_>>, value: Option<Node<'_>>) {
        if let (Some(name), Some(value)) = (name, value) {
            let prefixes = self.prefixes(value);
            if !prefixes.is_empty() {
                let name = self.text(name).to_owned();
                self.route_groups.insert(name, prefixes);
            }
        }
    }

    /// What can still be read of a part with syntax errors. A type whose
    /// braces do not match has no node of its own, only its keyword and name,
    /// so the members that follow are put under it.
    fn broken<'t>(&mut self, node: Node<'t>, scope: Scope, work: &mut Work<'t>) {
        let mut inner = scope;
        let mut keyword = None;
        let mut found = Vec::new();
        for child in children(node) {
            let kind = match child.kind() {
                "class" => Some(SymbolKind::Class),
                "record" => Some(SymbolKind::Record),
                "struct" => Some(SymbolKind::Struct),
                "interface" => Some(SymbolKind::Interface),
                "enum" => Some(SymbolKind::Enum),
                _ => None,
            };
            if let Some(kind) = kind {
                keyword = Some((kind, child));
            } else if let Some((kind, start)) = keyword.take()
                && child.kind() == "identifier"
            {
                let name = self.text(child).to_owned();
                let at = self.add(child, &inner, kind, name);
                // The end of the type is unknown: it runs to the end of this part.
                let span = &mut self.found[at].symbol.span;
                span.start_byte = start.start_byte();
                span.start_line = start.start_position().row as u32 + 1;
                span.end_byte = node.end_byte();
                span.end_line = node.end_position().row as u32 + 1;
                inner.parent = Some(at);
            } else {
                found.push((child, inner.clone()));
            }
        }
        work.extend(found.into_iter().rev());
    }

    /// Adds a symbol with what every declaration has; returns its index.
    fn add(&mut self, node: Node<'_>, scope: &Scope, kind: SymbolKind, name: String) -> usize {
        let mut modifiers = self.texts(node, "modifier");
        if scope.extension.is_some() {
            modifiers.push("extension".into());
        }
        // A declaration only: there is nothing to convert in it.
        if node.kind() == "method_declaration" && node.child_by_field_name("body").is_none() {
            modifiers.push(NO_BODY.into());
        }
        let symbol = Symbol {
            // The id and the parent id are set in `finish`.
            id: SymbolId(String::new()),
            name,
            kind,
            parent: None,
            namespace: scope.namespace.clone(),
            type_name: None,
            type_params: self.type_params(node),
            params: Vec::new(),
            modifiers,
            attributes: self.texts(node, "attribute_list"),
            bases: self.bases(node),
            span: Span {
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
                start_line: node.start_position().row as u32 + 1,
                end_line: end_line(node),
            },
        };
        self.found.push(Found {
            symbol,
            parent: scope.parent,
            property: None,
        });
        self.found.len() - 1
    }

    /// The get and set that have code. An auto property has none.
    fn accessors(&mut self, node: Node<'_>, scope: &Scope, property: usize) {
        let mut found = Vec::new();
        if let Some(list) = node.child_by_field_name("accessors") {
            for accessor in children(list) {
                if accessor.child_by_field_name("body").is_some() {
                    let name = self.field(accessor, "name").unwrap_or_default();
                    found.push((accessor, name));
                }
            }
        } else if let Some(value) = node.child_by_field_name("value")
            && value.kind() == "arrow_expression_clause"
        {
            found.push((value, "get".to_owned()));
        }
        for (accessor, written) in found {
            let owner = self.found[property].symbol.clone();
            // `init` is a set that runs only while the object is made.
            let name = if written == "init" { "set" } else { &written };
            let at = self.add(accessor, scope, SymbolKind::Accessor, name.to_owned());
            self.found[at].property = Some(owner.name);
            let symbol = &mut self.found[at].symbol;
            symbol.type_name = owner.type_name;
            symbol.params = owner.params;
            let mut modifiers = owner.modifiers;
            modifiers.append(&mut symbol.modifiers);
            modifiers.dedup();
            if written == "init" {
                modifiers.push(written.clone());
            }
            symbol.modifiers = modifiers;
        }
    }

    fn type_declaration<'t>(
        &mut self,
        node: Node<'t>,
        scope: Scope,
        kind: SymbolKind,
        work: &mut Work<'t>,
    ) {
        if self.too_deep(node, &scope) || self.too_big(node) {
            return;
        }
        let name = self.field(node, "name").unwrap_or_default();
        let at = self.add(node, &scope, kind, name);
        // Primary constructor.
        if let Some(list) = child_of(node, "parameter_list") {
            self.found[at].symbol.params = self.params(list);
        }
        if kind == SymbolKind::Record && child_of(node, "struct").is_some() {
            self.found[at].symbol.modifiers.push("struct".into());
        }
        if let Some(body) = node.child_by_field_name("body") {
            let inner = Scope {
                parent: Some(at),
                depth: scope.depth + 1,
                ..scope
            };
            push_children(work, body, inner, &self.file.text);
        }
    }

    /// Says which type is left out, with all its members.
    fn too_big(&mut self, node: Node<'_>) -> bool {
        let count = node.child_by_field_name("body").map_or(0, members);
        if count <= MOST_MEMBERS {
            return false;
        }
        let name = self.field(node, "name").unwrap_or_default();
        self.report(
            Severity::Manual,
            node,
            format!(
                "`{name}` has {count} members and at most {MOST_MEMBERS} are read in one type: \
                 it is not converted. Split it into smaller types"
            ),
        );
        true
    }

    /// Says which declaration is left out, with all inside it.
    fn too_deep(&mut self, node: Node<'_>, scope: &Scope) -> bool {
        if scope.depth < DEEPEST_NESTING {
            return false;
        }
        let name = self.field(node, "name").unwrap_or_default();
        self.report(
            Severity::Manual,
            node,
            format!(
                "`{name}` is nested more than {DEEPEST_NESTING} deep: it and what is inside it \
                 are not converted"
            ),
        );
        true
    }

    /// Methods, constructors, operators, properties and indexers.
    fn callable(
        &mut self,
        node: Node<'_>,
        scope: &Scope,
        kind: SymbolKind,
        name: String,
        type_field: &str,
    ) -> usize {
        let at = self.add(node, scope, kind, name);
        let type_name = self.field(node, type_field);
        let mut params = node
            .child_by_field_name("parameters")
            .map(|list| self.params(list))
            .unwrap_or_default();
        // The receiver of an extension block is the first parameter, as in
        // the older `this` form.
        if let Some(Some(receiver)) = &scope.extension
            && !self.found[at]
                .symbol
                .modifiers
                .iter()
                .any(|m| m == "static")
        {
            params.insert(0, receiver.clone());
        }
        let explicit = child_of(node, "explicit_interface_specifier")
            .map(|e| format!("explicit {}", self.text(e).trim_end_matches('.')));
        let symbol = &mut self.found[at].symbol;
        symbol.type_name = type_name;
        symbol.params = params;
        symbol.modifiers.extend(explicit);
        at
    }

    fn params(&mut self, list: Node<'_>) -> Vec<Param> {
        let mut params = Vec::new();
        // A `params` array has no `parameter` node: its parts sit in the list.
        let mut loose = Param {
            name: String::new(),
            type_name: String::new(),
            attributes: Vec::new(),
            default: None,
        };
        let mut cursor = list.walk();
        if !cursor.goto_first_child() {
            return params;
        }
        loop {
            let node = cursor.node();
            match (node.kind(), cursor.field_name()) {
                ("parameter", _) => {
                    let name = self.field(node, "name").unwrap_or_default();
                    for modifier in self.texts(node, "modifier") {
                        self.parameter_modifier(node, &modifier, &name);
                    }
                    params.push(Param {
                        name,
                        type_name: self.field(node, "type").unwrap_or_default(),
                        attributes: self.texts(node, "attribute_list"),
                        default: self.default_of(node),
                    });
                }
                ("attribute_list", _) => loose.attributes.push(self.text(node).to_owned()),
                (_, Some("type")) => loose.type_name = self.text(node).to_owned(),
                (_, Some("name")) => {
                    loose.name = self.text(node).to_owned();
                    self.parameter_modifier(node, "params", &loose.name);
                    params.push(loose.clone());
                }
                _ => {}
            }
            if !cursor.goto_next_sibling() {
                return params;
            }
        }
    }

    /// The value after `=` of a parameter.
    fn default_of(&self, node: Node<'_>) -> Option<String> {
        let value = children(node)
            .into_iter()
            .rfind(|c| c.kind() != "comment")?;
        let before = self.file.text.get(node.start_byte()..value.start_byte())?;
        before
            .trim_end()
            .ends_with('=')
            .then(|| self.text(value).to_owned())
    }

    fn parameter_modifier(&mut self, node: Node<'_>, modifier: &str, name: &str) {
        let message = format!("parameter {name}: modifier `{modifier}` is not in the index");
        self.report(Severity::Info, node, message);
    }

    fn type_params(&self, node: Node<'_>) -> Vec<String> {
        let Some(list) = child_of(node, "type_parameter_list") else {
            return Vec::new();
        };
        children(list)
            .into_iter()
            .filter(|c| c.kind() == "type_parameter")
            .filter_map(|c| self.field(c, "name"))
            .collect()
    }

    fn bases(&self, node: Node<'_>) -> Vec<String> {
        let Some(list) = child_of(node, "base_list") else {
            return Vec::new();
        };
        children(list)
            .into_iter()
            .filter(|c| c.is_named() && !matches!(c.kind(), "argument_list" | "comment"))
            .map(|c| match c.kind() {
                // `Base(x)`: the type without the arguments.
                "primary_constructor_base_type" => c.named_child(0).unwrap_or(c),
                _ => c,
            })
            .map(|c| self.text(c).to_owned())
            .collect()
    }

    /// The start value of a field or property, kept with its symbol: a class
    /// of another file may take it over (`rules/inherit.rs`).
    fn starts(&mut self, at: usize, value: Option<String>) {
        if let Some(value) = value.filter(|v| v.len() <= 80) {
            let mark = super::rules::STARTS;
            self.found[at]
                .symbol
                .modifiers
                .push(format!("{mark}{value}"));
        }
    }

    fn start_of_variable(&self, node: Node<'_>, name: &str) -> Option<String> {
        let declaration = child_of(node, "variable_declaration")?;
        let found = children(declaration).into_iter().find(|c| {
            c.kind() == "variable_declarator" && self.field(*c, "name").is_some_and(|n| n == name)
        })?;
        let value = self.text(found).split_once('=')?.1.trim();
        Some(value.to_owned())
    }

    /// Name and type of each variable of a field declaration.
    fn variables(&self, node: Node<'_>) -> Vec<(String, String)> {
        let Some(declaration) = child_of(node, "variable_declaration") else {
            return Vec::new();
        };
        let type_name = self.field(declaration, "type").unwrap_or_default();
        children(declaration)
            .into_iter()
            .filter(|c| c.kind() == "variable_declarator")
            .filter_map(|c| self.field(c, "name"))
            .map(|name| (name, type_name.clone()))
            .collect()
    }

    fn special(&mut self, node: Node<'_>, name: &str, what: &str) {
        let message = format!("{what} {name} has no plain Rust name");
        self.report(Severity::Warning, node, message);
    }

    fn not_indexed(&mut self, node: Node<'_>, scope: &Scope, what: &str) {
        self.report(Severity::Manual, node, format!("{what} is not indexed"));
        if let Some(last) = self.notes.last_mut() {
            last.symbol = scope.parent;
        }
    }

    /// One pass over the whole tree for what can sit at any depth: syntax
    /// errors, conditional code and local functions.
    fn scan(&mut self, root: Node<'_>) {
        let mut errors = 0;
        let mut cursor = root.walk();
        // End of the outermost ERROR node, to report it only once.
        let mut error_end = 0;
        loop {
            let node = cursor.node();
            if (node.is_error() || node.is_missing()) && node.start_byte() >= error_end {
                error_end = node.end_byte();
                errors += 1;
                if errors <= MAX_SYNTAX_WARNINGS {
                    let message = if node.is_missing() {
                        format!("syntax error: `{}` is missing", node.kind())
                    } else {
                        "syntax error: this part may not be read correctly".into()
                    };
                    self.report(Severity::Warning, node, message);
                }
            }
            match node.kind() {
                "preproc_if" => self.report(
                    Severity::Warning,
                    node,
                    "#if: the condition is not checked, the code is read as present",
                ),
                "preproc_else" => self.report(
                    Severity::Warning,
                    node,
                    "#else: this branch is not the one compiled, what it declares is marked #else",
                ),
                "local_function_statement"
                    if node.parent().is_none_or(|p| p.kind() != "global_statement") =>
                {
                    let name = self.field(node, "name").unwrap_or_default();
                    // With syntax errors it may be a method after a lost brace.
                    let severity = if root.has_error() {
                        Severity::Warning
                    } else {
                        Severity::Info
                    };
                    let message = format!("local function {name} is part of the code around it");
                    self.report(severity, node, message);
                }
                "invocation_expression" => self.endpoint(node),
                "variable_declarator" => {
                    let name = node.child_by_field_name("name");
                    let value = children(node)
                        .into_iter()
                        .rev()
                        .find(|c| c.is_named() && Some(*c) != name);
                    self.route_group(name, value);
                }
                "assignment_expression" => self.route_group(
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ),
                _ => {}
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    if root.has_error() && errors == 0 {
                        self.report(Severity::Warning, root, "syntax error in this file");
                    }
                    return;
                }
            }
        }
    }
}

/// The last line of a node; one that ends right after a newline ends before it.
fn end_line(node: Node<'_>) -> u32 {
    let (start, end) = (node.start_position(), node.end_position());
    (end.row + usize::from(end.column > 0 || end.row == start.row)) as u32
}

/// An expression as part of a name.
fn one_line(text: &str) -> String {
    if text.contains('\n') {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text.to_owned()
    }
}

/// What the POC leaves to a person, said for the symbol it is about.
fn manual_notes(path: &str, symbol: &Symbol, name: &str, diagnostics: &mut Vec<Diagnostic>) {
    let function = matches!(
        symbol.kind,
        SymbolKind::Method
            | SymbolKind::Constructor
            | SymbolKind::Accessor
            | SymbolKind::Function
            | SymbolKind::Endpoint
    );
    let mut add = |code: &str, message: String| {
        let mut diagnostic = Diagnostic::coded(code, message);
        diagnostic.symbol = Some(symbol.id.clone());
        diagnostic.location = Some(Location {
            path: path.to_owned(),
            line: symbol.span.start_line,
            column: 1,
        });
        diagnostics.push(diagnostic);
    };
    if symbol.kind == SymbolKind::Endpoint {
        add(
            "BE-X013",
            format!("route {name}: its handler is not converted"),
        );
    }
    if symbol.kind == SymbolKind::Function {
        add(
            "BE-X014",
            format!("top-level local function {name} is left as a stub"),
        );
    }
    if function {
        for (mark, what) in [("#else", "#else branch"), ("extension", "extension member")] {
            if symbol.modifiers.iter().any(|m| m == mark) {
                add("BE-X015", format!("{what} {name} is left as a stub"));
            }
        }
    }
}

/// The statements of a function body, in source order, nested ones included:
/// statement `n` of an account is the `n`-th of these. An expression body is
/// one statement. A block is not one.
pub(super) fn statements(body: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    if body.kind() == "arrow_expression_clause" {
        found.extend(body.named_child(0));
    }
    // By hand: the source sets how deep it goes.
    let mut open = vec![body];
    while let Some(node) = open.pop() {
        if node.is_named()
            && node.kind().ends_with("_statement")
            && node.kind() != "empty_statement"
        {
            found.push(node);
        }
        let from = open.len();
        open.extend(node.children(&mut node.walk()));
        open[from..].reverse();
    }
    found
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::path::Path;

    use conv_core::model::{
        Diagnostic, FileIndex, Outcome, Severity, SourceFile, Symbol, SymbolKind,
    };

    use super::index;

    fn run(text: &str) -> Outcome<FileIndex> {
        index(&SourceFile::new("A.cs", text))
    }

    fn ids(out: &Outcome<FileIndex>) -> Vec<&str> {
        out.value.symbols.iter().map(|s| s.id.0.as_str()).collect()
    }

    fn find<'a>(out: &'a Outcome<FileIndex>, id: &str) -> &'a Symbol {
        out.value
            .symbols
            .iter()
            .find(|s| s.id.0 == id)
            .unwrap_or_else(|| panic!("no {id} in {:?}", ids(out)))
    }

    #[test]
    fn nested_types_overloads_and_constructors() {
        let out = run("namespace N;
public class Order : Base<int>, IThing
{
    public Order() { }
    public Order(string name) : this() { }
    public int Get() => 1;
    public int Get(int a, string? b = null) { return a; }
    public class Line { public decimal Sum() => 0; }
}");
        assert_eq!(
            ids(&out),
            [
                "A.cs#Order~1",
                "A.cs#Order.Order~1",
                "A.cs#Order.Order~2",
                "A.cs#Order.Get~1",
                "A.cs#Order.Get~2",
                "A.cs#Order.Line~1",
                "A.cs#Order.Line.Sum~1",
            ]
        );
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
        let order = find(&out, "A.cs#Order~1");
        assert_eq!(order.namespace, "N");
        assert_eq!(order.bases, ["Base<int>", "IThing"]);
        let get = find(&out, "A.cs#Order.Get~2");
        assert_eq!(get.kind, SymbolKind::Method);
        assert_eq!(get.parent.as_ref().unwrap().0, "A.cs#Order~1");
        assert_eq!(get.type_name.as_deref(), Some("int"));
        assert_eq!(get.params[1].name, "b");
        assert_eq!(get.params[1].type_name, "string?");
        assert_eq!(
            find(&out, "A.cs#Order.Order~2").kind,
            SymbolKind::Constructor
        );
    }

    #[test]
    fn records_enums_interfaces_generics_and_block_namespaces() {
        let out = run("using System;
using static System.Math;
using X = A.B;
namespace Outer { namespace Inner {
    public sealed record Dto<T>(T Value, [property: Key] int Id) : IDto where T : class;
    public record struct P(int X);
    public struct S { }
    [Flags] public enum E { A, B = 2 }
    public interface IRepo<TKey> { TKey Find<TValue>(TKey key); }
    public partial class C { }
    public partial class C { [HttpGet(\"{id}\")] public void M([FromQuery] int id) { } }
} }
class Global { }");
        assert_eq!(
            out.value.imports,
            ["System", "static System.Math", "X = A.B"]
        );
        let dto = find(&out, "A.cs#Dto~1");
        assert_eq!(dto.kind, SymbolKind::Record);
        assert_eq!(dto.namespace, "Outer.Inner");
        assert_eq!(dto.type_params, ["T"]);
        assert_eq!(dto.params.len(), 2);
        assert_eq!(dto.params[1].attributes, ["[property: Key]"]);
        let p = find(&out, "A.cs#P~1");
        assert_eq!(p.kind, SymbolKind::Record);
        assert!(p.modifiers.contains(&"struct".to_owned()));
        assert_eq!(find(&out, "A.cs#S~1").kind, SymbolKind::Struct);
        assert_eq!(find(&out, "A.cs#E~1").attributes, ["[Flags]"]);
        assert_eq!(find(&out, "A.cs#E.B~1").kind, SymbolKind::EnumMember);
        assert_eq!(find(&out, "A.cs#IRepo.Find~1").type_params, ["TValue"]);
        let m = find(&out, "A.cs#C.M~1");
        assert_eq!(m.parent.as_ref().unwrap().0, "A.cs#C~2");
        assert_eq!(m.attributes, ["[HttpGet(\"{id}\")]"]);
        assert_eq!(m.params[0].attributes, ["[FromQuery]"]);
        assert_eq!(find(&out, "A.cs#Global~1").namespace, "");
    }

    #[test]
    fn members_without_a_plain_kind_are_never_dropped() {
        let out = run("class C {
    int a, b;
    public string Name { get; set; } = \"\";
    public int this[int i] => i;
    public static C operator +(C x, C y) => x;
    public static implicit operator int(C c) => 0;
    ~C() { }
    void System.IDisposable.Dispose() { }
    static void Ref(ref int x, params int[] rest) { }
    public event System.Action Changed;
    delegate void D();
    void Outer() { int Local(int z) => z; }
}");
        for id in [
            "A.cs#C.a~1",
            "A.cs#C.b~1",
            "A.cs#C.Name~1",
            "A.cs#C.this[]~1",
            "A.cs#C.operator +~1",
            "A.cs#C.implicit operator int~1",
            "A.cs#C.~C~1",
            "A.cs#C.Dispose~1",
        ] {
            find(&out, id);
        }
        let params = &find(&out, "A.cs#C.Ref~1").params;
        assert_eq!(params.len(), 2);
        assert_eq!(
            (params[1].name.as_str(), params[1].type_name.as_str()),
            ("rest", "int[]")
        );
        assert!(
            find(&out, "A.cs#C.Dispose~1")
                .modifiers
                .contains(&"explicit System.IDisposable".to_owned())
        );
        let said = |what: &str| out.diagnostics.iter().any(|d| d.message.contains(what));
        for what in [
            "event Changed",
            "delegate D",
            "local function Local",
            "`ref`",
            "`params`",
        ] {
            assert!(said(what), "{what}: {:?}", out.diagnostics);
        }
    }

    #[test]
    fn top_level_statements_and_conditional_code() {
        let out = run("var x = 1;
static int Twice(int a) => a * 2;
#if DEBUG
class D { }
#else
class R { }
#endif
public partial class Program { }");
        assert_eq!(
            ids(&out),
            ["A.cs#Twice~1", "A.cs#D~1", "A.cs#R~1", "A.cs#Program~1"]
        );
        let said = |what: &str| out.diagnostics.iter().any(|d| d.message.contains(what));
        for what in ["top-level statements not converted", "#if", "#else"] {
            assert!(said(what), "{what}: {:?}", out.diagnostics);
        }
    }

    #[test]
    fn spans_cut_the_source_with_bom_crlf_and_non_ascii() {
        let text = "\u{feff}// \u{91d}\u{947} \u{1f600}\r\nnamespace Caf\u{e9};\r\n\r\nclass \u{c9}t\u{e9}\r\n{\r\n    string Pr\u{e9}nom() => \"\u{92e}\u{93e}\u{91f}\";\r\n}\r\n";
        let out = run(text);
        let class = find(&out, "A.cs#\u{c9}t\u{e9}~1").span;
        let method = find(&out, "A.cs#\u{c9}t\u{e9}.Pr\u{e9}nom~1").span;
        assert_eq!((class.start_line, class.end_line), (4, 7));
        assert_eq!((method.start_line, method.end_line), (6, 6));
        assert_eq!(
            &text[method.start_byte..method.end_byte],
            "string Pr\u{e9}nom() => \"\u{92e}\u{93e}\u{91f}\";"
        );
        assert!(text[class.start_byte..class.end_byte].starts_with("class"));
        assert!(text[class.start_byte..class.end_byte].ends_with('}'));
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for text in [
            "",
            "\u{feff}",
            "}}}}{{{{",
            "class",
            "class { void () }",
            "\0\u{1f600}<<<",
        ] {
            run(text);
        }
        // Cut anywhere, conditional code must not panic either.
        let text = "#if A\nclass \u{c9} { void M() => app.MapGet(\"/\u{e9}\", H);\n#elif B\n  #if C\n  #else\n  int P => 1;\n#endif\n#else\n extension(int i) {\n#endif\n}\n";
        for (at, _) in text.char_indices() {
            run(&text[..at]);
            run(&text[at..]);
        }
        let many = "#if A\n#else\n".repeat(200) + &"#endif\n".repeat(200);
        run(&many);
        let deep = "class A{".repeat(20_000);
        let out = run(&deep);
        assert!(!out.diagnostics.is_empty());
    }

    fn about<'a>(out: &'a Outcome<FileIndex>, what: &str) -> &'a Diagnostic {
        out.diagnostics
            .iter()
            .find(|d| d.message.contains(what))
            .unwrap_or_else(|| panic!("nothing about {what}: {:?}", out.diagnostics))
    }

    fn cut<'a>(text: &'a str, symbol: &Symbol) -> &'a str {
        &text[symbol.span.start_byte..symbol.span.end_byte]
    }

    fn coded<'a>(out: &'a Outcome<FileIndex>, code: &str) -> Vec<&'a str> {
        out.diagnostics
            .iter()
            .filter(|d| d.code.as_ref().is_some_and(|c| c.0 == code))
            .inspect(|d| assert_eq!(d.severity, Severity::Manual))
            .filter_map(|d| d.symbol.as_ref().map(|s| s.0.as_str()))
            .collect()
    }

    #[test]
    fn minimal_api_routes_local_functions_and_other_statements() {
        let text = r#"var app = b.Build();
app.MapGet("/x", (int id) => Results.Ok(id));
static int H() => 1;
var g = app.MapGroup("/api").MapGroup("/v1");
g.MapPost("/y", () => 1).RequireAuthorization();
app.MapGroup("/z").MapDelete("{id}", (int id) => id);
app.MapPut("/x", () => 2);
app.MapPatch("/x", delegate { return 3; });
app.MapGet("/x", () => 4);
app.MapGet("/named", Named);
app.MapPost(Named, "{id}");
app.Run();
"#;
        let out = run(text);
        let routes = [
            r#"A.cs#MapGet "/x"~1"#,
            r#"A.cs#MapPost "/y"~1"#,
            r#"A.cs#MapDelete "{id}"~1"#,
            r#"A.cs#MapPut "/x"~1"#,
            r#"A.cs#MapPatch "/x"~1"#,
            r#"A.cs#MapGet "/x"~2"#,
        ];
        let mut all = routes.to_vec();
        all.insert(1, "A.cs#H~1");
        assert_eq!(ids(&out), all);
        let get = find(&out, routes[0]);
        assert_eq!(get.kind, SymbolKind::Endpoint);
        assert_eq!(get.name, r#"MapGet "/x""#);
        assert_eq!(
            cut(text, get),
            r#"app.MapGet("/x", (int id) => Results.Ok(id))"#
        );
        assert_eq!(find(&out, "A.cs#H~1").kind, SymbolKind::Function);
        assert_eq!(
            find(&out, routes[1]).attributes,
            [r#"MapGroup("/api")"#, r#"MapGroup("/v1")"#]
        );
        assert_eq!(find(&out, routes[2]).attributes, [r#"MapGroup("/z")"#]);
        assert_eq!(coded(&out, "BE-X013"), routes);
        assert_eq!(coded(&out, "BE-X014"), ["A.cs#H~1"]);
        let rest = about(&out, "top-level statements not converted");
        assert_eq!(rest.severity, Severity::Manual);
        assert_eq!(rest.code.as_ref().unwrap().0, "BE-X014");
        assert!(rest.message.ends_with("lines 1, 4, 12"), "{}", rest.message);
    }

    #[test]
    fn routes_inside_a_method_belong_to_its_type() {
        let out = run(r#"namespace N; static class Users {
    public static void Map(IEndpointRouteBuilder app) { app.MapGet("/u", () => 1); }
}"#);
        let route = find(&out, r#"A.cs#Users.MapGet "/u"~1"#);
        assert_eq!(route.parent.as_ref().unwrap().0, "A.cs#Users~1");
        assert_eq!(route.namespace, "N");
    }

    #[test]
    fn accessors_with_logic_are_symbols_of_their_own() {
        let text = "class C {
    public int Auto { get; private set; }
    public string Name { get { return _n; } set { _n = value; } }
    public int Total => Sum();
    public int Id { get => _id; init => _id = value; }
    public int this[int i] { get => i; }
}";
        let out = run(text);
        assert_eq!(
            ids(&out),
            [
                "A.cs#C~1",
                "A.cs#C.Auto~1",
                "A.cs#C.Name~1",
                "A.cs#C.Name.get~1",
                "A.cs#C.Name.set~1",
                "A.cs#C.Total~1",
                "A.cs#C.Total.get~1",
                "A.cs#C.Id~1",
                "A.cs#C.Id.get~1",
                "A.cs#C.Id.set~1",
                "A.cs#C.this[]~1",
                "A.cs#C.this[].get~1",
            ]
        );
        let set = find(&out, "A.cs#C.Name.set~1");
        assert_eq!(set.kind, SymbolKind::Accessor);
        assert_eq!(set.name, "set");
        assert_eq!(set.type_name.as_deref(), Some("string"));
        assert_eq!(set.parent.as_ref().unwrap().0, "A.cs#C~1");
        assert_eq!(cut(text, set), "set { _n = value; }");
        assert_eq!(cut(text, find(&out, "A.cs#C.Total.get~1")), "=> Sum()");
        let init = find(&out, "A.cs#C.Id.set~1");
        assert!(init.modifiers.contains(&"init".to_owned()));
    }

    #[test]
    fn else_branches_have_symbols_of_their_own() {
        let text = "class A {
#if X
    void P() { }
#elif Y
    void P() { var y = 1; }
#else
    void P() { var z = 2; }
    void Q() { }
#endif
}";
        let out = run(text);
        assert_eq!(
            ids(&out),
            [
                "A.cs#A~1",
                "A.cs#A.P~1",
                "A.cs#A.P~2",
                "A.cs#A.P~3",
                "A.cs#A.Q~1"
            ]
        );
        let marked = |id: &str| find(&out, id).modifiers.contains(&"#else".to_owned());
        assert!(!marked("A.cs#A.P~1") && marked("A.cs#A.P~2") && marked("A.cs#A.Q~1"));
        assert_eq!(
            cut(text, find(&out, "A.cs#A.P~3")),
            "void P() { var z = 2; }"
        );
        assert_eq!(
            coded(&out, "BE-X015"),
            ["A.cs#A.P~2", "A.cs#A.P~3", "A.cs#A.Q~1"]
        );
    }

    #[test]
    fn else_branches_with_their_own_braces_nesting_and_top_level() {
        let out = run(r#"#if NEW
class C : Base {
#else
class C {
#endif
    void M() { }
}
#if A
#else
  #if B
  class D { }
  #else
  class E { }
  #endif
app.MapGet("/old", () => 1);
#endif
"#);
        assert_eq!(
            ids(&out),
            [
                "A.cs#C~1",
                "A.cs#C~2",
                "A.cs#C.M~1",
                "A.cs#D~1",
                "A.cs#E~1",
                r#"A.cs#MapGet "/old"~1"#
            ]
        );
        let marked = |id: &str| find(&out, id).modifiers.contains(&"#else".to_owned());
        assert!(!marked("A.cs#C.M~1") && marked("A.cs#E~1") && marked("A.cs#D~1"));
    }

    #[test]
    fn extension_block_members_are_symbols() {
        let out = run("static class E {
    extension(string s) {
        public int Len() => s.Length;
        public bool Empty => s.Length == 0;
    }
}");
        let len = find(&out, "A.cs#E.Len~1");
        assert!(len.modifiers.contains(&"extension".to_owned()));
        assert_eq!(
            (
                len.params[0].name.as_str(),
                len.params[0].type_name.as_str()
            ),
            ("s", "string")
        );
        assert_eq!(
            coded(&out, "BE-X015"),
            ["A.cs#E.Len~1", "A.cs#E.Empty.get~1"]
        );
    }

    #[test]
    fn a_method_swallowed_by_a_missing_brace_is_a_warning() {
        let out = run("class C {\n    void M() {\n    void N() { }\n}\n");
        assert_eq!(about(&out, "local function N").severity, Severity::Warning);
        let fine = run("class C { void M() { void N() { } } }");
        assert_eq!(about(&fine, "local function N").severity, Severity::Info);
    }

    // ---- fixtures ----

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/csharp")
            .join(name)
    }

    fn sources(root: &Path, dir: &Path, found: &mut Vec<SourceFile>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "bin" && name != "obj" {
                    sources(root, &path, found);
                }
            } else if name.ends_with(".cs") {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                let text = std::fs::read_to_string(&path).unwrap();
                found.push(SourceFile::new(rel.replace('\\', "/"), text));
            }
        }
    }

    fn listing(name: &str) -> String {
        let root = fixture(name);
        let mut files = Vec::new();
        sources(&root, &root, &mut files);
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut text = String::new();
        for file in files {
            let out = index(&file);
            writeln!(text, "== {}", file.path).unwrap();
            for symbol in &out.value.symbols {
                assert!(
                    file.text
                        .get(symbol.span.start_byte..symbol.span.end_byte)
                        .is_some_and(|cut| {
                            // Accessors and routes are named after more than their text.
                            matches!(symbol.kind, SymbolKind::Accessor | SymbolKind::Endpoint)
                                || cut.contains(symbol.name.as_str())
                        }),
                    "{}",
                    symbol.id.0
                );
                let params: Vec<_> = symbol
                    .params
                    .iter()
                    .map(|p| format!("{} {}", p.type_name, p.name))
                    .collect();
                let id = symbol.id.0.split_once('#').unwrap().1;
                write!(text, "  {:?} {id}", symbol.kind).unwrap();
                if matches!(symbol.kind, SymbolKind::Method | SymbolKind::Constructor)
                    || !params.is_empty()
                {
                    write!(text, "({})", params.join(", ")).unwrap();
                }
                if let Some(type_name) = &symbol.type_name {
                    write!(text, " -> {type_name}").unwrap();
                }
                if !symbol.bases.is_empty() {
                    write!(text, " : {}", symbol.bases.join(", ")).unwrap();
                }
                writeln!(
                    text,
                    " [{}..{}]",
                    symbol.span.start_line, symbol.span.end_line
                )
                .unwrap();
            }
            for diagnostic in &out.diagnostics {
                let line = diagnostic.location.as_ref().map_or(0, |l| l.line);
                writeln!(
                    text,
                    "  ! {:?} line {line}: {}",
                    diagnostic.severity, diagnostic.message
                )
                .unwrap();
            }
        }
        text
    }

    #[test]
    fn mini_fixture() {
        insta::assert_snapshot!(listing("mini"));
    }

    #[test]
    fn broken_fixture_gives_warnings_and_what_could_be_read() {
        let text = std::fs::read_to_string(fixture("broken/Broken.cs")).unwrap();
        let out = index(&SourceFile::new("Broken.cs", text));
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.severity == Severity::Warning && d.location.is_some())
        );
        find(&out, "Broken.cs#BrokenService~1");
        insta::assert_snapshot!(listing("broken"));
    }
}
