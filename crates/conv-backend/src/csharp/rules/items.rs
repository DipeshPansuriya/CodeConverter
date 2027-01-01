//! One source file to its Rust items: types, fields and the parts of its
//! functions.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use conv_core::account::Account;
use conv_core::model::{
    Code, Diagnostic, Draft, FileIndex, FunctionResult, Hole, Location, Outcome, OutputFile, Part,
    Plan, RouteAccess, SourceFile, Status, Symbol, SymbolId, SymbolKind,
};
use tree_sitter::{Node, Parser, Tree};

use super::super::lexical;
use super::body::{self, Body};
use super::constructs;
use super::copies::Copies;
use super::fallback;
use super::literals;
use super::routes;
use super::schema;
use super::types::{
    BASED_CONTROLLER, Field, Kind, Project, Ty, attribute_list, attribute_names, has,
    ignore_condition, is_type, not_in_json, qualified,
};
use super::validators;
use crate::csharp::data::generics;
use crate::csharp::{accept, syntax};
use crate::rustgen::{allow_lint, allow_type_lint, ident, scaffold, stub};

const MAIN: &str = "src/main.rs";

const RUNTIME_USE: &str = "use crate::conv_runtime::{AppError, AppResult};";
/// Schema code, left out by decision: a stub, counted apart.
const NOT_NEEDED: &str = "BE-N001";
const STATUS_USE: &str = "use axum::http::StatusCode;";

/// The syntax nodes of a file by byte range.
pub(super) struct Nodes<'t> {
    by_start: HashMap<(usize, usize), Vec<Node<'t>>>,
}

impl<'t> Nodes<'t> {
    fn new(tree: &'t Tree) -> Self {
        let mut by_start: HashMap<(usize, usize), Vec<Node<'t>>> = HashMap::new();
        let mut work = vec![tree.root_node()];
        while let Some(node) = work.pop() {
            if node.is_named() {
                by_start
                    .entry((node.start_byte(), node.end_byte()))
                    .or_default()
                    .push(node);
            }
            work.extend(node.children(&mut node.walk()));
        }
        Self { by_start }
    }

    pub(super) fn root(&self) -> Option<Node<'t>> {
        self.by_start
            .values()
            .flatten()
            .find(|n| n.parent().is_none())
            .copied()
    }

    /// The declaration of a symbol: the outermost node with its span. `None`
    /// for what only a later `#if` branch has.
    pub(super) fn of(&self, symbol: &Symbol) -> Option<Node<'t>> {
        // Asked for one member after the other, also by `body::mutating`.
        conv_core::stop::point();
        let span = (symbol.span.start_byte, symbol.span.end_byte);
        self.by_start.get(&span)?.first().copied()
    }
}

/// The signature of one function.
#[derive(Debug, Clone)]
pub(super) struct Sig {
    pub(super) name: String,
    pub(super) is_pub: &'static str,
    pub(super) is_async: bool,
    /// An interface method or its implementation: an async one returns a
    /// boxed future (rule 2.8).
    pub(super) of_trait: bool,
    /// `""`, `"&self"` or `"&mut self"`.
    pub(super) this: &'static str,
    /// Output name, type, passed as `&mut`.
    pub(super) params: Vec<(String, Ty, bool)>,
    pub(super) ret: Ty,
    pub(super) codes: Vec<&'static str>,
}

/// Where the symbol's text goes: inline modules, then its items in order.
#[derive(Default)]
struct Module {
    parts: Vec<Part>,
    below: BTreeMap<String, Module>,
}

impl Module {
    fn at(&mut self, path: &[String]) -> &mut Module {
        path.iter()
            .fold(self, |m, name| m.below.entry(name.clone()).or_default())
    }

    fn write(self, head: &[String], out: &mut Vec<Part>) {
        out.extend(self.parts);
        for (name, module) in self.below {
            let mut open = String::new();
            if let Some(allow) = allow_lint(&name) {
                open.push_str(allow);
            }
            open.push_str(&format!("pub mod {name} {{\n"));
            for line in head {
                // Not a name the module declares itself.
                let name = line.trim_end_matches(';').rsplit("::").next().unwrap_or("");
                let declared = module.parts.iter().any(|p| {
                    ["struct ", "enum "]
                        .iter()
                        .any(|kind| p.text.contains(&format!("pub {kind}{name}")))
                });
                if declared {
                    continue;
                }
                open.push_str(line);
                open.push('\n');
            }
            out.push(Part::fixed(open));
            module.write(head, out);
            out.push(Part::fixed("}\n"));
        }
    }
}

pub(super) struct File<'a, 't> {
    pub(super) source: &'a SourceFile,
    pub(super) index: &'a FileIndex,
    pub(super) project: Project<'a>,
    pub(super) nodes: Nodes<'t>,
    /// The whole text read once, not once for every member: `None` as for
    /// [`lexical::read`].
    reading: Option<lexical::Reading>,
    /// [`Self::nullable_on`], also asked for every member.
    nullable: bool,
    /// Where the types of this file go.
    pub(super) output: String,
    entry: bool,
    pub(super) uses: BTreeSet<String>,
    holes: Vec<Hole>,
    functions: Vec<FunctionResult>,
    routes: Vec<RouteAccess>,
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) copies: Copies,
}

pub(super) fn convert(source: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft> {
    // A file with templates is converted with the classes made of them.
    let longer = index
        .settings
        .get(generics::EXPANDED)
        .map(|text| SourceFile::new(source.path.clone(), text.clone()));
    let planned = plan.files.iter().find(|f| f.path == index.path);
    let (source, index) = match (&longer, planned) {
        (Some(longer), Some(planned)) => (longer, planned),
        _ => (source, index),
    };
    let mut parser = Parser::new();
    let tree = parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .ok()
        .and_then(|()| parser.parse(&source.text, None));
    // Without a tree there are no nodes: every function is then a stub.
    let nodes = tree.as_ref().map_or_else(
        || Nodes {
            by_start: HashMap::new(),
        },
        Nodes::new,
    );
    let project = Project::new(plan);
    let entry = project.layout.output_path(&source.path) == Some(MAIN);
    let output = entry
        .then(|| project.layout.types_path())
        .flatten()
        .or_else(|| project.layout.output_path(&source.path))
        .unwrap_or(MAIN)
        .to_owned();
    let mut file = File {
        source,
        index,
        project,
        nodes,
        reading: lexical::read(&source.text).ok(),
        nullable: nullable(source, index),
        output,
        entry,
        uses: BTreeSet::new(),
        holes: Vec::new(),
        functions: Vec::new(),
        routes: Vec::new(),
        diagnostics: Vec::new(),
        copies: Copies::read(plan),
    };
    let files = file.files(plan);
    Outcome {
        value: Draft {
            files,
            holes: file.holes,
            functions: file.functions,
            routes: file.routes,
        },
        diagnostics: file.diagnostics,
    }
}

fn nullable(source: &SourceFile, index: &FileIndex) -> bool {
    let said = |wanted: &str| {
        source.text.lines().any(|l| {
            let mut words = l.split_whitespace();
            words.next() == Some("#nullable") && words.next() == Some(wanted)
        })
    };
    let project = index.settings.get("Nullable");
    !said("disable") && (said("enable") || project.is_some_and(|v| v == "enable"))
}

fn is_function(kind: SymbolKind) -> bool {
    use SymbolKind::{Class, Enum, EnumMember, Field, File, Interface, Property, Record, Struct};
    !matches!(
        kind,
        Class | Record | Struct | Interface | Enum | EnumMember | Field | File | Property
    )
}

impl<'a, 't> File<'a, 't> {
    /// The declaration of a symbol of this file. A symbol of another file has
    /// none here, though its byte range may match a node.
    pub(super) fn node(&self, symbol: &Symbol) -> Option<Node<'t>> {
        self.is_here(symbol).then(|| self.nodes.of(symbol))?
    }

    fn is_here(&self, symbol: &Symbol) -> bool {
        symbol
            .id
            .0
            .split_once('#')
            .is_some_and(|(path, _)| path == self.source.path)
    }

    /// Whether nullable reference types are on: what the file says, else what
    /// the project says.
    pub(super) fn nullable_on(&self) -> bool {
        self.nullable
    }

    pub(super) fn note(&mut self, code: &str, message: String, symbol: &Symbol) {
        let mut diagnostic = Diagnostic::coded(code, message);
        diagnostic.location = Some(Location {
            path: self.source.path.clone(),
            line: symbol.span.start_line,
            column: 1,
        });
        diagnostic.symbol = Some(symbol.id.clone());
        self.diagnostics.push(diagnostic);
    }

    /// Types of the project named anywhere in this file.
    fn named_types(&self) -> Vec<SymbolId> {
        let words: BTreeSet<&str> = self
            .source
            .text
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .collect();
        self.project
            .files
            .iter()
            .flat_map(|f| &f.symbols)
            .filter(|s| is_type(s.kind) && words.contains(s.name.as_str()))
            .filter(|s| !matches!(self.project.kind(s), Kind::Interface))
            // Only what is written as an item, and in another file: a type of
            // this file is written with its path.
            .filter(|s| {
                let layout = &self.project.layout;
                layout.writes_struct(&s.id)
                    && layout
                        .placed(&s.id)
                        .is_some_and(|p| p.output_path != self.output)
            })
            .map(|s| s.id.clone())
            .collect()
    }

    /// The written files, cut so that any item of them can be replaced.
    fn files(&mut self, plan: &Plan) -> Vec<OutputFile> {
        let mut files = self.written(plan);
        for file in &mut files {
            let origins = fallback::origins(plan, &file.path);
            fallback::split(file, &self.source.path, &origins);
        }
        files
    }

    fn written(&mut self, plan: &Plan) -> Vec<OutputFile> {
        let named = self.named_types();
        self.uses = self
            .project
            .layout
            .uses(&self.output, &named)
            .into_iter()
            .collect();
        let index = self.index;
        let mut root = Module::default();
        let mut top = Vec::new();
        for symbol in &index.symbols {
            conv_core::stop::point();
            if is_type(symbol.kind) {
                self.type_item(symbol, &mut root);
            } else if symbol.kind == SymbolKind::Endpoint {
                self.endpoint(symbol);
            } else if symbol.parent.is_none() && is_function(symbol.kind) {
                top.push(self.loose(symbol));
            }
        }
        let mut head: Vec<String> = vec![RUNTIME_USE.into()];
        if root_uses_status(&root) {
            head.push(STATUS_USE.into());
        }
        let mut inner = head.clone();
        inner.extend(self.uses.iter().cloned());
        let mut text = String::new();
        for line in &inner {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str(&self.project.layout.mod_lines(&self.output));
        text.push('\n');
        let mut parts = vec![Part::fixed(text)];
        if !self.entry {
            parts.extend(top);
            root.write(&inner, &mut parts);
            return vec![OutputFile {
                path: self.output.clone(),
                parts,
            }];
        }
        let mut files = Vec::new();
        root.write(&inner, &mut parts);
        if self.output != MAIN {
            files.push(OutputFile {
                path: self.output.clone(),
                parts,
            });
        }
        // The template of `main.rs` stays; its functions get their source.
        let main = scaffold(plan).value.into_iter().find(|f| f.path == MAIN);
        if let Some(mut main) = main {
            for part in top {
                match main.parts.iter_mut().find(|p| p.symbol == part.symbol) {
                    Some(old) => *old = part,
                    None => main.parts.push(part),
                }
            }
            files.push(main);
        }
        super::wiring::name_unwired(self);
        let (router, routes) = routes::file(self, plan);
        self.routes = routes;
        files.push(router);
        files
    }

    /// A route mapping: `router_file` writes its handler, which is its part.
    fn endpoint(&mut self, symbol: &Symbol) {
        let code = if has(symbol, "#else") {
            "BE-X015"
        } else {
            "BE-X013"
        };
        self.result(symbol, Status::Manual, vec![code]);
        if let Some(last) = self.functions.last_mut() {
            last.output_path = "src/conv_routes.rs".into();
        }
    }

    // ---- types ----

    fn type_item(&mut self, symbol: &'a Symbol, root: &mut Module) {
        let Some(placed) = self.project.layout.placed(&symbol.id).cloned() else {
            return;
        };
        let kind = self.project.kind(symbol);
        let members: Vec<&'a Symbol> = self
            .project
            .members(&symbol.id)
            .iter()
            .copied()
            .filter(|m| is_function(m.kind))
            // A base's method is written once, with the base.
            .filter(|m| !self.project.inherited.has(&symbol.id, &m.id))
            .collect();
        let written = self.project.layout.writes_struct(&symbol.id);
        let home = self.project.layout.is_home(&symbol.id);
        if let Kind::Unsupported(code) = kind
            && !schema::schema_type(self, symbol)
        {
            let message = if code == BASED_CONTROLLER && symbol.name.ends_with("Controller") {
                format!(
                    "{}: a controller with a base class of the project is not converted; no route is written",
                    symbol.name
                )
            } else {
                match self.project.inherited.refused(&symbol.id, true) {
                    Some(why) => format!("{}: its base is not converted: {why}", symbol.name),
                    None => format!("{}: no rule writes this type", symbol.name),
                }
            };
            self.note(code, message, symbol);
        }
        if kind == Kind::Interface && written {
            self.trait_item(symbol, &placed.name, &members, root.at(&placed.module));
            return;
        }
        if written && matches!(kind, Kind::Data | Kind::Controller) {
            self.split_fields(symbol, home);
        }
        if written && home {
            let text = match kind {
                Kind::Enum => self.enum_item(symbol, &placed.name),
                Kind::Data | Kind::Controller => self.struct_item(symbol, &placed.name),
                _ => unit_struct(&placed.name),
            };
            let module = root.at(&placed.module);
            module.parts.push(Part::fixed(text));
        }
        if matches!(kind, Kind::Data | Kind::Controller | Kind::Static) {
            let statics = self.statics(symbol, &members);
            root.at(&placed.module).parts.push(Part::fixed(statics));
        }

        let mut traits = self.implemented(symbol, &members);
        let mut own = Vec::new();
        let mut in_traits: BTreeMap<SymbolId, Vec<Part>> = BTreeMap::new();
        let mutating = body::mutating(self, symbol, &members);
        for member in &members {
            if member.kind == SymbolKind::Endpoint {
                continue;
            }
            let part = match traits.remove(&member.id) {
                Some((interface, sig)) => {
                    let part =
                        self.function(symbol, member, mutating.contains(&member.id), Some(sig));
                    in_traits.entry(interface).or_default().push(part);
                    continue;
                }
                None => self.function(symbol, member, mutating.contains(&member.id), None),
            };
            own.push(part);
        }
        let target = if written && home {
            placed.name.clone()
        } else {
            self.project
                .layout
                .type_path(&symbol.id)
                .unwrap_or_else(|| placed.name.clone())
        };
        let helpers = self.helpers(symbol, kind, &members);
        let written_parts: Vec<(&SymbolId, &str)> = own
            .iter()
            .filter_map(|p| Some((p.symbol.as_ref()?, p.text.as_str())))
            .collect();
        let forwards = super::inherit::forwards(self, symbol, &written_parts);
        let sends = super::dispatch::methods(self, symbol);
        if !written {
            // Loose parts: no struct to hold them.
            root.parts.extend(own);
            return;
        }
        let module = root.at(&placed.module);
        if !own.is_empty() || !helpers.is_empty() {
            module
                .parts
                .push(Part::fixed(format!("impl {target} {{\n{helpers}")));
            module.parts.extend(own);
            module.parts.push(Part::fixed("}\n"));
        }
        if !forwards.is_empty() {
            module.parts.push(Part::fixed(forwards));
        }
        if !sends.is_empty() {
            module.parts.push(Part::fixed(sends));
        }
        for (interface, parts) in in_traits {
            let path = self
                .project
                .layout
                .type_path(&interface)
                .unwrap_or_default();
            module
                .parts
                .push(Part::fixed(format!("impl {path} for {target} {{\n")));
            module.parts.extend(parts);
            module.parts.push(Part::fixed("}\n"));
        }
    }

    /// Only the fields of the part in the type's home file reach the struct,
    /// so every other field is missing from it.
    fn split_fields(&mut self, symbol: &'a Symbol, home: bool) {
        if !has(symbol, "partial") {
            return;
        }
        let missing = |what: &str| format!("{what}: fields of another part are not in the struct");
        if !home {
            for field in self.project.fields(symbol) {
                let at = field.symbol.unwrap_or(symbol);
                let what = format!("{}.{}", symbol.name, field.source);
                self.note("BE-X007", missing(&what), at);
            }
        } else if self.project.files.iter().flat_map(|f| &f.symbols).any(|s| {
            s.id != symbol.id
                && is_type(s.kind)
                && qualified(&s.id) == qualified(&symbol.id)
                && s.namespace == symbol.namespace
                && !self.project.fields(s).is_empty()
        }) {
            self.note("BE-X007", missing(&symbol.name), symbol);
        }
    }

    fn struct_item(&mut self, symbol: &'a Symbol, name: &str) -> String {
        let fields = self.project.fields(symbol);
        let serial = self.project.serialisable(&Ty::Class(symbol.id.clone()));
        let around = self.index.settings.get(super::path::AROUND);
        let inputs = super::path::read(around.map(String::as_str)).inputs;
        let reads = |class: &Symbol| super::inputs::reads_itself(self, &inputs, class);
        // What holds a class with setters is read from a body and never written.
        let read_only = !serial
            && !reads(symbol)
            && self
                .project
                .deserialisable(&Ty::Class(symbol.id.clone()), &reads);
        // Computed members are in the answer: `Serialize` is written out.
        let getters = match serial {
            true => self.project.getters(symbol).unwrap_or_default(),
            false => Vec::new(),
        };
        let record = symbol.kind == SymbolKind::Record;
        let mut text = String::new();
        let mut defaults = String::new();
        if let Some(allow) = allow_type_lint(name) {
            text.push_str(allow);
        }
        if fields.iter().any(|f| allow_lint(&f.name).is_some()) {
            text.push_str("#[allow(non_snake_case)]\n");
        }
        text.push_str("#[derive(Debug, Clone");
        // C# compares a list in a record by reference.
        if record
            && fields
                .iter()
                .all(|f| f.ty.as_ref().is_some_and(Ty::is_value))
        {
            text.push_str(", PartialEq");
        }
        if serial && getters.is_empty() {
            text.push_str(", serde::Serialize, serde::Deserialize");
        } else if read_only {
            text.push_str(", serde::Deserialize");
        }
        text.push_str(&format!(")]\npub struct {name} {{\n"));
        for field in &fields {
            let at = field.symbol.unwrap_or(symbol);
            let Some(ty) = &field.ty else {
                let message = format!(
                    "{}.{}: type `{}` has no mapping",
                    symbol.name, field.source, field.written
                );
                self.note("BE-X008", message, at);
                text.push_str(&format!(
                    "    // BE-X008: field {} is not converted\n",
                    field.name
                ));
                continue;
            };
            self.field_warnings(symbol, field, ty);
            let names = attribute_names(&field.attributes);
            if names.iter().any(|a| VALIDATION.contains(&a.as_str())) {
                let message = format!("{}.{}: input is not validated", symbol.name, field.source);
                self.note("BE-X011", message, at);
            }
            if names.iter().any(|a| a == "JsonConverter") {
                let message = format!("{}.{}: custom converter", symbol.name, field.source);
                self.note("BE-X012", message, at);
            }
            if serial || read_only {
                let mut own = String::new();
                let line = self.serde_line(name, symbol, field, ty, &mut own);
                if getters.is_empty() {
                    text.push_str(&line);
                    defaults.push_str(&own);
                }
            }
            // A private field stays private to the file.
            let private = field.symbol.is_some_and(|s| {
                s.kind == SymbolKind::Field
                    && !["public", "internal", "protected"]
                        .iter()
                        .any(|m| has(s, m))
            });
            let visible = if private { "pub(crate) " } else { "pub " };
            text.push_str(&format!(
                "    {visible}{}: {},\n",
                field.name,
                self.field_type(ty, &symbol.id)
            ));
        }
        if !record && !symbol.params.is_empty() && !super::wiring::all_given(&self.project, symbol)
        {
            text.push_str("    // BE-X003: primary constructor parameters are not converted\n");
        }
        text.push_str("}\n");
        if !defaults.is_empty() {
            text.push_str(&format!("impl {name} {{\n{defaults}}}\n"));
        }
        if !getters.is_empty() {
            text.push_str(&self.written_json(symbol, name, &fields, &getters));
        }
        if !serial {
            let types = |ty: &Ty| self.field_type(ty, &symbol.id);
            text.extend(super::inputs::reader(self, &inputs, symbol, name, types));
        }
        text
    }

    /// `Serialize` of a class with computed members, in the order the C#
    /// declares them (.NET writes properties in that order). Such a class is
    /// only written, never read.
    fn written_json(
        &self,
        symbol: &'a Symbol,
        name: &str,
        fields: &[Field<'a>],
        getters: &[(&'a Symbol, &'a Symbol)],
    ) -> String {
        let key = |attributes: &[String], source: &str| {
            attribute_list(attributes)
                .into_iter()
                .find(|(n, _)| n == "JsonPropertyName")
                .and_then(|(_, a)| a.into_iter().next()?.value)
                .unwrap_or_else(|| camel_case(source))
        };
        let member = |key: &str, value: String, omit: bool| {
            if omit {
                format!(
                    "        if let Some(conv_value) = &{value} {{ serde::ser::SerializeStruct::serialize_field(&mut conv_out, {key:?}, conv_value)?; }}\n"
                )
            } else {
                format!(
                    "        serde::ser::SerializeStruct::serialize_field(&mut conv_out, {key:?}, &{value})?;\n"
                )
            }
        };
        let mut lines = String::new();
        // Parameters of a record stand before what its body declares.
        for field in fields
            .iter()
            .filter(|f| f.symbol.is_none() && !not_in_json(f))
        {
            lines.push_str(&member(
                &key(&field.attributes, &field.source),
                format!("self.{}", field.name),
                false,
            ));
        }
        for declared in self.project.members(&symbol.id) {
            if let Some(field) = fields
                .iter()
                .find(|f| f.symbol.is_some_and(|s| s.id == declared.id))
            {
                if !not_in_json(field) {
                    let omit = ignore_condition(field).as_deref() == Some("WhenWritingNull")
                        && matches!(field.ty, Some(Ty::Option(_)));
                    lines.push_str(&member(
                        &key(&field.attributes, &field.source),
                        format!("self.{}", field.name),
                        omit,
                    ));
                }
            } else if let Some((property, getter)) =
                getters.iter().find(|(p, _)| p.id == declared.id)
            {
                if attribute_names(&property.attributes)
                    .iter()
                    .any(|a| a == "JsonIgnore")
                {
                    continue;
                }
                let method = self
                    .project
                    .layout
                    .placed(&getter.id)
                    .map_or_else(|| ident(&property.name), |p| p.name.clone());
                lines.push_str(&member(
                    &key(&property.attributes, &property.name),
                    format!(
                        "self.{method}().map_err(|_| serde::ser::Error::custom({:?}))?",
                        property.name
                    ),
                    false,
                ));
            }
        }
        // Not 0: `serde_json` closes the object at once for that.
        let count = lines.lines().count();
        format!(
            "impl serde::Serialize for {name} {{\n    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {{\n        let mut conv_out = serializer.serialize_struct({name:?}, {count})?;\n{lines}        serde::ser::SerializeStruct::end(conv_out)\n    }}\n}}\nimpl<'de> serde::Deserialize<'de> for {name} {{\n    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {{\n        Err(serde::de::Error::custom(\"a value with computed members is not read\"))\n    }}\n}}\n"
        )
    }

    /// The written type of a field of `owner`. A value that holds its owner
    /// by value again, directly or through others, goes in a `Box`: Rust
    /// needs the size. A list or a map is on the heap already.
    fn field_type(&self, ty: &Ty, owner: &SymbolId) -> String {
        match ty {
            Ty::Option(inner) => format!("Option<{}>", self.field_type(inner, owner)),
            Ty::Class(id) if self.holds_by_value(id, owner) => {
                format!("Box<{}>", self.project.rust(ty, &self.uses))
            }
            _ => self.project.rust(ty, &self.uses),
        }
    }

    fn holds_by_value(&self, class: &SymbolId, wanted: &SymbolId) -> bool {
        let mut seen = BTreeSet::new();
        let mut work = vec![class.clone()];
        while let Some(id) = work.pop() {
            if &id == wanted {
                return true;
            }
            let Some(symbol) = self.project.symbol(&id) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            for field in self.project.fields(symbol) {
                let mut ty = field.ty.as_ref();
                while let Some(Ty::Option(inner)) = ty {
                    ty = Some(&**inner);
                }
                if let Some(Ty::Class(next)) = ty {
                    work.push(next.clone());
                }
            }
        }
        false
    }

    /// What a value in this field does differently (W007, W008, W009, W013,
    /// W014).
    fn field_warnings(&mut self, owner: &'a Symbol, field: &Field<'a>, ty: &Ty) {
        let at = field.symbol.unwrap_or(owner);
        let what = format!("{}.{}", owner.name, field.source);
        let mut codes = BTreeSet::new();
        self.project.carried(ty, &mut codes);
        // Very large numbers print differently in JSON.
        if self.project.holds(ty, |t| matches!(t, Ty::Float(_))) {
            codes.insert("BE-W009");
        }
        if !self.nullable_on() && ty.is_reference() {
            codes.insert("BE-W013");
        }
        for code in codes {
            self.note(code, format!("{what}: the value behaves differently"), at);
        }
        // A record parameter is `init`.
        if field.symbol.is_none_or(|s| self.narrow_setter(s)) {
            self.note("BE-W014", format!("{what}: became a public field"), at);
        }
    }

    /// The code of the `get` of a property, without spaces.
    pub(super) fn getter_body(&self, property: &Symbol) -> Option<String> {
        let list = self.node(property)?.child_by_field_name("accessors")?;
        body::children(list).into_iter().find_map(|a| {
            let written: String = body::text(self, a).split_whitespace().collect();
            written.strip_prefix("get").map(str::to_owned)
        })
    }

    /// `{ get; }`, `private set`, `protected set` or `init`.
    fn narrow_setter(&self, property: &Symbol) -> bool {
        if property.kind != SymbolKind::Property {
            return false;
        }
        let Some(list) = self
            .node(property)
            .and_then(|n| n.child_by_field_name("accessors"))
        else {
            return false;
        };
        !body::children(list).into_iter().any(|a| {
            let written = body::text(self, a);
            let words: Vec<&str> = written.trim_end_matches(';').split_whitespace().collect();
            words == ["set"] || words == ["public", "set"]
        })
    }

    /// A property .NET never sets from JSON: no public `set` or `init`.
    fn read_only(&self, field: &Field<'a>) -> bool {
        let Some(property) = field.symbol.filter(|s| s.kind == SymbolKind::Property) else {
            return false;
        };
        let included = attribute_names(&field.attributes)
            .iter()
            .any(|a| a == "JsonInclude");
        let init = self
            .node(property)
            .and_then(|n| n.child_by_field_name("accessors"))
            .is_some_and(|list| {
                body::children(list).into_iter().any(|a| {
                    let written = body::text(self, a);
                    let words: Vec<&str> =
                        written.trim_end_matches(';').split_whitespace().collect();
                    words == ["init"] || words == ["public", "init"]
                })
            });
        !included && !init && self.narrow_setter(property)
    }

    fn serde_line(
        &mut self,
        owner: &str,
        symbol: &'a Symbol,
        field: &Field<'a>,
        ty: &Ty,
        defaults: &mut String,
    ) -> String {
        let hidden = not_in_json(field);
        let condition = ignore_condition(field);
        if !matches!(
            condition.as_deref(),
            None | Some("Always" | "Never" | "WhenWritingNull")
        ) || field.attributes.iter().any(|a| {
            ["JsonExtensionData", "JsonNumberHandling"]
                .iter()
                .any(|w| a.contains(w))
        }) {
            let message = format!("{}.{}: JSON setting", symbol.name, field.source);
            self.note("BE-X012", message, field.symbol.unwrap_or(symbol));
        }
        let json = attribute_list(&field.attributes)
            .into_iter()
            .find(|(name, _)| name == "JsonPropertyName")
            .and_then(|(_, arguments)| arguments.into_iter().next()?.value)
            .unwrap_or_else(|| camel_case(&field.source));
        let mut args = vec![if hidden {
            "skip".to_owned()
        } else {
            format!("rename = {json:?}")
        }];
        let at = field.symbol.unwrap_or(symbol);
        // A record parameter has its default in the index.
        // A field of a base is read from the base's declaration, not here.
        let taken = field
            .symbol
            .filter(|s| self.project.inherited.has(&symbol.id, &s.id));
        let made = taken.is_some() && super::inherit::made(&self.project, symbol);
        let written = field.default.is_some()
            || field.symbol.is_some_and(|s| body::has_initialiser(self, s))
            || taken.is_some_and(|s| made || super::inherit::starts(s));
        let initial = match (&field.default, field.symbol) {
            (Some(default), _) => body::literal(default, ty).map(|code| body::Initial {
                is_default: body::plain_default(ty).as_ref() == Some(&code),
                code,
                codes: Vec::new(),
            }),
            (None, Some(s)) if taken.is_some() => (!made && written)
                .then(|| super::inherit::start(s, ty))
                .flatten()
                .map(|code| body::Initial {
                    is_default: body::plain_default(ty).as_ref() == Some(&code),
                    code,
                    codes: Vec::new(),
                }),
            (None, Some(s)) => body::initialiser(self, symbol, s, ty),
            (None, None) => None,
        };
        // `= ""` makes a string optional in the input.
        let empty_text = field.symbol.is_some_and(|s| body::is_empty_text(self, s));
        if written && initial.is_none() {
            let message = format!(
                "{}.{}: the initialiser is not converted",
                symbol.name, field.source
            );
            self.note("BE-X007", message, at);
        }
        let read_only = !hidden && self.read_only(field);
        let unknown = written && initial.is_none();
        // Missing input must not get a value C# would not give it.
        let required = !hidden
            && !read_only
            && (unknown
                || field.symbol.is_some_and(|s| has(s, "required"))
                || attribute_names(&field.attributes)
                    .iter()
                    .any(|a| a == "JsonRequired"));
        if read_only {
            args.push("skip_deserializing".into());
        }
        if condition.as_deref() == Some("WhenWritingNull") && matches!(ty, Ty::Option(_)) {
            args.push("skip_serializing_if = \"Option::is_none\"".into());
        }
        // A value nothing sends and no rule knows: fail, never make one up.
        let unmade = (hidden || read_only)
            && (unknown
                || (read_only && !written && matches!(ty, Ty::Class(_) | Ty::DateTimeOffset)));
        let start = initial
            .filter(|i| !i.is_default && !required)
            .map(|initial| {
                for code in initial.codes {
                    let message =
                        format!("{}.{}: the start value differs", symbol.name, field.source);
                    self.note(code, message, at);
                }
                initial.code
            })
            .or_else(|| {
                unmade.then(|| {
                    let why = format!(
                        "BE-X007: {}.{} has no start value",
                        symbol.name, field.source
                    );
                    // Braces are doubled: the message is a format string.
                    let why = syntax::rust_string(&why)
                        .replace('{', "{{")
                        .replace('}', "}}");
                    format!("unimplemented!({why})")
                })
            })
            .map(|code| {
                let function = format!("default_{}", field.name.trim_start_matches("r#"));
                defaults.push_str(&format!(
                    "    #[allow(non_snake_case)]\n    pub fn {function}() -> {} {{\n        {code}\n    }}\n",
                    self.project.rust(ty, &self.uses),
                ));
                format!("default = \"{owner}::{function}\"")
            });
        let has_start = start.is_some();
        args.extend(start);
        let read = !hidden && !read_only;
        match ty {
            Ty::DateTime => {
                if !has_start && !required {
                    args.push("default = \"crate::conv_runtime::datetime_min\"".into());
                }
                if read {
                    args.push("deserialize_with = \"crate::conv_runtime::utc\"".into());
                }
            }
            Ty::Option(inner) if **inner == Ty::DateTime => {
                if !has_start && read && !required {
                    args.push("default".into());
                }
                if read {
                    args.push("deserialize_with = \"crate::conv_runtime::utc_opt\"".into());
                }
            }
            // Without the helper serde takes a missing `Option` for `None`.
            Ty::Option(_) if required => {
                args.push("deserialize_with = \"serde::Deserialize::deserialize\"".into());
            }
            _ if has_start || hidden || read_only || required => {}
            Ty::Str if empty_text || field.default.is_some() => args.push("default".into()),
            Ty::Str | Ty::DateTimeOffset | Ty::Option(_) | Ty::Class(_) => {}
            Ty::Date => args.push("default = \"crate::conv_runtime::date_min\"".into()),
            Ty::Vec(_) | Ty::Map(..) | Ty::Set(_) => {
                if written {
                    args.push("default".into());
                }
            }
            _ => args.push("default".into()),
        }
        format!("    #[serde({})]\n", args.join(", "))
    }

    fn enum_item(&mut self, symbol: &'a Symbol, name: &str) -> String {
        let mut members = Vec::new();
        let mut next = 0i64;
        for member in self.project.members(&symbol.id).to_vec() {
            if member.kind != SymbolKind::EnumMember {
                continue;
            }
            // Values are only in the enum's own file.
            let written = self
                .node(member)
                .and_then(|n| n.child_by_field_name("value"));
            let value = match written {
                Some(node) => self.number(node),
                None => Some(next),
            };
            let value = value
                .filter(|v| i32::try_from(*v).is_ok())
                .unwrap_or_else(|| {
                    let message = format!("{name}.{}: value is not a plain number", member.name);
                    self.note("BE-X007", message, member);
                    next
                });
            if members.iter().any(|(_, v)| *v == value) {
                let message = format!("{name}.{}: a second name for one value", member.name);
                self.note("BE-X007", message, member);
                continue;
            }
            next = value + 1;
            members.push((ident(&member.name), value));
        }
        let mut text = String::new();
        if let Some(allow) = allow_type_lint(name) {
            text.push_str(allow);
        }
        if members.iter().any(|(n, _)| allow_type_lint(n).is_some()) {
            text.push_str("#[allow(non_camel_case_types, clippy::upper_case_acronyms)]\n");
        }
        if members.is_empty() {
            return format!("{text}#[derive(Debug, Clone, Copy)]\npub enum {name} {{}}\n");
        }
        let names = super::inputs::enum_by_name(&symbol.attributes) == Some(true);
        text.push_str(
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]\n",
        );
        if !names {
            text.push_str("#[serde(into = \"i32\", try_from = \"i32\")]\n");
        }
        text.push_str(&format!("pub enum {name} {{\n"));
        let default = members
            .iter()
            .position(|(_, v)| *v == 0)
            .unwrap_or_else(|| {
                let message = format!("{name}: no member has the value 0");
                self.note("BE-X008", message, symbol);
                0
            });
        for (i, (member, value)) in members.iter().enumerate() {
            if i == default {
                text.push_str("    #[default]\n");
            }
            text.push_str(&format!("    {member} = {value},\n"));
        }
        text.push_str("}\n");
        if !names {
            let arms: String = members
                .iter()
                .map(|(m, v)| format!("            {v} => Ok(Self::{m}),\n"))
                .collect();
            text.push_str(&format!(
                "impl From<{name}> for i32 {{\n    fn from(value: {name}) -> i32 {{\n        value as i32\n    }}\n}}\n\
                 impl TryFrom<i32> for {name} {{\n    type Error = &'static str;\n    fn try_from(value: i32) -> std::result::Result<Self, &'static str> {{\n        match value {{\n{arms}            _ => Err(\"unknown {name} value\"),\n        }}\n    }}\n}}\n"
            ));
        }
        // An enum bound from route or query: name ignoring case, or number.
        let by_name: String = members
            .iter()
            .map(|(m, v)| {
                let plain = m.trim_start_matches("r#");
                format!("        if value.eq_ignore_ascii_case({plain:?}) || value == \"{v}\" {{\n            return Ok(Self::{m});\n        }}\n")
            })
            .collect();
        text.push_str(&format!(
            "impl std::str::FromStr for {name} {{\n    type Err = &'static str;\n    fn from_str(value: &str) -> std::result::Result<Self, &'static str> {{\n{by_name}        Err(\"unknown {name} value\")\n    }}\n}}\n"
        ));
        text
    }

    /// The value of `12` or `-12`.
    fn number(&self, node: Node<'t>) -> Option<i64> {
        let (sign, node) = match node.kind() {
            "prefix_unary_expression" if syntax::operator_token(node) == "-" => {
                ("-", node.named_child(0)?)
            }
            _ => ("", node),
        };
        let digits = body::text(self, node).replace('_', "");
        (node.kind() == "integer_literal").then(|| format!("{sign}{digits}").parse().ok())?
    }

    /// `const` and private static collections (rule 3.5). What is left out is
    /// reported; functions that name it become stubs.
    fn statics(&mut self, symbol: &'a Symbol, _members: &[&'a Symbol]) -> String {
        let mut text = String::new();
        let mut consts = String::new();
        for member in self.project.members(&symbol.id).to_vec() {
            let constant = has(member, "const");
            if member.kind != SymbolKind::Field || !(constant || has(member, "static")) {
                continue;
            }
            match body::static_item(self, symbol, member) {
                Some(item) if constant => consts.push_str(&item),
                Some(item) => {
                    if item.contains("std::sync::Mutex") {
                        let message = format!("{}.{}: behind a Mutex", symbol.name, member.name);
                        self.note("BE-W019", message, member);
                    }
                    text.push_str(&item);
                }
                None => {
                    let message =
                        format!("{}.{}: static data with no rule", symbol.name, member.name);
                    self.note("BE-X007", message, member);
                }
            }
        }
        if !consts.is_empty()
            && let Some(placed) = self.project.layout.placed(&symbol.id)
        {
            text.push_str(&format!("impl {} {{\n{consts}}}\n", placed.name));
        }
        text
    }

    /// `conv_new` and the query defaults of a controller: what `conv_routes.rs`
    /// cannot know from the index. `conv_make` of a class that is injected.
    fn helpers(&mut self, symbol: &'a Symbol, kind: Kind, members: &[&'a Symbol]) -> String {
        if kind != Kind::Controller {
            return if kind == Kind::Data && super::wiring::is_made(&self.project, symbol) {
                super::wiring::maker(self, symbol)
            } else {
                String::new()
            };
        }
        if !super::wiring::all_given(&self.project, symbol) {
            return String::new();
        }
        let mut text = super::wiring::maker(self, symbol);
        for member in members {
            if member.kind == SymbolKind::Method {
                text.push_str(&routes::defaults(self, symbol, member));
            }
        }
        text
    }

    // ---- interfaces ----

    /// The signature an interface gives its method.
    fn trait_sig(&self, interface: &Symbol, method: &Symbol) -> Option<Sig> {
        if has(method, "static") || !method.type_params.is_empty() {
            return None;
        }
        let placed = self.project.layout.placed(&method.id)?;
        let (is_async, ret) = self.project.returns(method, Some(interface))?;
        let mut params = Vec::new();
        for param in &method.params {
            if param.type_name == "CancellationToken" {
                continue;
            }
            let ty = self.project.ty(&param.type_name, Some(interface))?;
            params.push((ident(&param.name), ty, false));
        }
        Some(Sig {
            name: placed.name.clone(),
            is_pub: "",
            is_async,
            of_trait: true,
            this: "&self",
            params,
            ret,
            codes: Vec::new(),
        })
    }

    /// Methods of `class` that go into `impl Interface for Class`: only for
    /// an interface whose every method the class has.
    fn implemented(
        &mut self,
        class: &'a Symbol,
        members: &[&'a Symbol],
    ) -> HashMap<SymbolId, (SymbolId, Sig)> {
        let mut found = HashMap::new();
        for base in class.bases.clone() {
            let Some(interface) = self
                .project
                .find(&base, Some(class))
                .filter(|s| s.kind == SymbolKind::Interface)
            else {
                continue;
            };
            let mut matched = Vec::new();
            let mut whole = true;
            for method in self.project.members(&interface.id) {
                if method.kind != SymbolKind::Method {
                    whole = false;
                    continue;
                }
                let same = |m: &&&Symbol| {
                    m.kind == SymbolKind::Method
                        && m.name == method.name
                        && m.params.len() == method.params.len()
                        && m.params
                            .iter()
                            .zip(&method.params)
                            .all(|(a, b)| a.type_name == b.type_name)
                };
                match (members.iter().find(same), self.trait_sig(interface, method)) {
                    // One method is written once: in the first trait.
                    (Some(member), Some(sig)) if !found.contains_key(&member.id) => {
                        matched.push((member.id.clone(), sig));
                    }
                    _ => whole = false,
                }
            }
            if whole {
                for (member, sig) in matched {
                    found.insert(member, (interface.id.clone(), sig));
                }
            } else {
                let message = format!(
                    "{}: not every member of {base} can be written; the trait is not implemented",
                    class.name
                );
                self.note("BE-X007", message, class);
            }
        }
        found
    }

    fn trait_item(
        &mut self,
        symbol: &'a Symbol,
        name: &str,
        members: &[&'a Symbol],
        module: &mut Module,
    ) {
        let mut head = String::new();
        if let Some(allow) = allow_type_lint(name) {
            head.push_str(allow);
        }
        head.push_str(&format!("pub trait {name}: Send + Sync {{\n"));
        module.parts.push(Part::fixed(head));
        for member in members {
            let has_body = self
                .node(member)
                .is_some_and(|n| n.child_by_field_name("body").is_some());
            let part = match self.trait_sig(symbol, member) {
                Some(sig) if !has_body && member.kind == SymbolKind::Method => {
                    let text = format!("{};\n", self.signature(&sig, "    "));
                    let mut codes = sig.codes.clone();
                    codes.extend(self.signature_codes(symbol, member, &sig));
                    self.result(member, Status::Converted, codes);
                    Part::function(member.id.clone(), text.clone(), text)
                }
                sig => {
                    let code = if sig.is_some() { "BE-X007" } else { "BE-X008" };
                    let signature = match &sig {
                        Some(sig) => self.signature(sig, "    "),
                        None => {
                            let this = if has(member, "static") { "" } else { "&self" };
                            let mut own = self.stub_sig(Some(symbol), member, this, false);
                            own.of_trait = true;
                            self.signature(&own, "    ")
                        }
                    };
                    self.stubbed(member, code, &signature)
                }
            };
            module.parts.push(part);
        }
        module.parts.push(Part::fixed("}\n"));
    }

    // ---- functions ----

    /// The signature text with its attribute line, without `{` or `;`.
    pub(super) fn signature(&self, sig: &Sig, pad: &str) -> String {
        let mut params: Vec<String> = Vec::new();
        if !sig.this.is_empty() {
            let boxed = sig.of_trait && sig.is_async;
            params.push(if boxed {
                sig.this.replacen('&', "&'a ", 1)
            } else {
                sig.this.into()
            });
        }
        for (name, ty, by_ref) in &sig.params {
            let by_ref = if *by_ref { "&mut " } else { "" };
            params.push(format!(
                "{name}: {by_ref}{}",
                self.project.rust(ty, &self.uses)
            ));
        }
        let allow = allow_lint(&sig.name)
            .map(|a| a.to_owned())
            .or_else(|| {
                sig.params
                    .iter()
                    .any(|(n, ..)| allow_lint(n).is_some())
                    .then(|| "#[allow(non_snake_case)]\n".to_owned())
            })
            .map(|a| format!("{pad}{a}"))
            .unwrap_or_default();
        let value = if sig.ret == Ty::Unit {
            "()".to_owned()
        } else {
            self.project.rust(&sig.ret, &self.uses)
        };
        let name = &sig.name;
        let list = params.join(", ");
        if sig.of_trait && sig.is_async {
            return format!(
                "{allow}{pad}{}fn {name}<'a>({list}) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<{value}>> + Send + 'a>>",
                sig.is_pub
            );
        }
        format!(
            "{allow}{pad}{}{}fn {name}({list}) -> AppResult<{value}>",
            sig.is_pub,
            if sig.is_async { "async " } else { "" },
        )
    }

    /// The signature of a stub that no rule signature covers: every parameter
    /// and the return type, with a placeholder for a type that has no mapping,
    /// which is then named in the report. `this` is `""` where there is none.
    fn stub_sig(
        &mut self,
        scope: Option<&'a Symbol>,
        member: &'a Symbol,
        this: &'static str,
        quiet: bool,
    ) -> Sig {
        let name = self
            .project
            .layout
            .placed(&member.id)
            .map_or_else(|| ident(&member.name), |p| p.name.clone());
        let generics: Vec<&str> = scope
            .into_iter()
            .flat_map(|s| &s.type_params)
            .chain(&member.type_params)
            .map(String::as_str)
            .collect();
        let scope = scope.or(Some(member));
        let mut unmapped = Vec::new();
        let mut map = |file: &Self, written: &str, what: String| {
            let (ty, mapped) = file.project.ty_of_stub(written, scope, &generics);
            if !mapped {
                let why = file.project.why_unmapped(written, scope);
                unmapped.push(format!("{}: {what}: {why}", qualified(&member.id)));
            }
            ty
        };
        let written = member.type_name.as_deref().unwrap_or("void").trim();
        let accessor = member.kind == SymbolKind::Accessor;
        let set = accessor && member.name == "set";
        let mut params = Vec::new();
        for param in &member.params {
            // Dropped everywhere (rule 2.8).
            if param.type_name != "CancellationToken" {
                let what = format!("parameter `{}`", param.name);
                let ty = map(self, &param.type_name, what);
                params.push((ident(&param.name), ty, false));
            }
        }
        if set {
            let ty = map(self, written, "parameter `value`".into());
            params.push(("value".to_owned(), ty, false));
        }
        let head = written.split('<').next().unwrap_or(written);
        let task = !accessor && matches!(head, "Task" | "ValueTask");
        let inner = written
            .strip_prefix(head)
            .and_then(|rest| rest.strip_prefix('<')?.strip_suffix('>'));
        let ret = if set || member.kind == SymbolKind::Constructor {
            Ty::Unit
        } else if let Some((_, ty)) = (!accessor)
            .then(|| self.project.returns(member, scope))
            .flatten()
            .filter(|_| generics.is_empty())
        {
            ty
        } else if task && inner.is_none() {
            Ty::Unit
        } else {
            let value = inner.filter(|_| task).unwrap_or(written);
            let (ty, mapped) = self.project.ty_of_stub(value, scope, &generics);
            if !mapped {
                let why = self.project.why_unmapped(written, scope);
                unmapped.push(format!("{}: return type: {why}", qualified(&member.id)));
            }
            ty
        };
        if !quiet {
            for message in unmapped {
                self.note("BE-X008", message, member);
            }
        }
        Sig {
            name,
            is_pub: "",
            is_async: !accessor && (task || has(member, "async")),
            of_trait: false,
            this,
            params,
            ret,
            codes: Vec::new(),
        }
    }

    /// The text of [`Self::stub_sig`] for a function outside any type.
    fn own_signature(&mut self, symbol: &'a Symbol, is_pub: &'static str) -> String {
        let mut sig = self.stub_sig(None, symbol, "", false);
        sig.is_pub = is_pub;
        self.signature(&sig, "    ")
    }

    /// The text of [`Self::stub_sig`] for a member of `owner`.
    fn member_signature(
        &mut self,
        owner: &'a Symbol,
        member: &'a Symbol,
        mutates: bool,
        quiet: bool,
    ) -> String {
        // Loose parts have no type to be a member of.
        let written = self.project.layout.writes_struct(&owner.id);
        let constructor = member.kind == SymbolKind::Constructor;
        let this = if !written
            || constructor
            || has(member, "static")
            || self.project.kind(owner) == Kind::Static
        {
            ""
        } else if mutates || (member.kind == SymbolKind::Accessor && member.name == "set") {
            "&mut self"
        } else {
            "&self"
        };
        let mut sig = self.stub_sig(Some(owner), member, this, quiet);
        sig.is_pub = body::visibility(owner, member);
        let text = self.signature(&sig, "    ");
        if !constructor || !written {
            return text;
        }
        let made = if self.project.kind(owner) == Kind::Exception {
            "-> AppError"
        } else {
            "-> AppResult<Self>"
        };
        text.replace("-> AppResult<()>", made)
    }

    /// Says what is lost where C# shares an object and the output copies it.
    fn copied(&mut self, member: &Symbol) {
        if let Some(found) = self.copies.returned.get(&member.id).cloned() {
            let list = |names: &BTreeSet<String>| {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                names.join(", ")
            };
            let mut message = format!(
                "{} returns a copy of a stored object, where C# returns the object itself. ",
                found.name
            );
            message.push_str(&if found.changes.is_empty() {
                "No caller was found that changes the result.".to_owned()
            } else {
                format!(
                    "These change the result and are not converted: {}.",
                    list(&found.changes)
                )
            });
            if !found.unclear.is_empty() {
                message.push_str(&format!(
                    " Not told whether these change it: {}.",
                    list(&found.unclear)
                ));
            }
            self.note("BE-W005", message, member);
        }
        for from in self
            .copies
            .changers
            .get(&member.id)
            .cloned()
            .into_iter()
            .flatten()
        {
            let message = format!(
                "{}: changes what {from} returns; the Rust {from} returns a copy, so the change \
                 would be lost. Not converted.",
                qualified(&member.id)
            );
            self.note("BE-W005", message, member);
        }
    }

    /// The stub of a symbol under `signature`, which may be indented already.
    pub(super) fn stub_text(&self, symbol: &Symbol, code: &str, signature: &str) -> String {
        let signature: Vec<&str> = signature.lines().map(str::trim_start).collect();
        let what = qualified(&symbol.id);
        // The comment of a stub holds no text of the source.
        let path = &self.source.path;
        let span = symbol.span.start_byte..symbol.span.end_byte;
        let body = self
            .node(symbol)
            .and_then(|node| {
                literals::for_comment(&self.source.text, self.reading.as_ref(), node, span, path)
            })
            .unwrap_or_else(|| {
                format!(
                    "<not shown, see {path}:{}-{}>",
                    symbol.span.start_line, symbol.span.end_line
                )
            });
        stub(
            code,
            &signature.join("\n"),
            what,
            self.source,
            &symbol.span,
            &body,
            4,
        )
    }

    fn result(&mut self, symbol: &Symbol, status: Status, codes: Vec<&'static str>) {
        let mut all: BTreeSet<&str> = codes.iter().copied().collect();
        let renamed = self
            .project
            .layout
            .placed(&symbol.id)
            .is_some_and(|p| p.renamed);
        if renamed {
            all.insert("BE-W001");
        }
        let status = match status {
            Status::Converted if all.iter().any(|c| c.starts_with("BE-W")) => Status::NeedsReview,
            other => other,
        };
        self.functions.push(FunctionResult {
            symbol: symbol.id.clone(),
            source_path: self.source.path.clone(),
            output_path: self.output.clone(),
            status,
            checked: false,
            codes: all.into_iter().map(Code::new).collect(),
            llm_model: None,
            account: None,
            reach: None,
        });
    }

    /// Puts the account of a rule-written body on the result just made. A
    /// statement with no line would be one the rules left out without a word.
    fn accounted(&mut self, account: Account) {
        if let Some(function) = self.functions.last_mut() {
            if !account.accounted() {
                function.status = function.status.max(Status::NeedsReview);
                for problem in &account.missing {
                    let mut d =
                        Diagnostic::new(conv_core::model::Severity::Warning, problem.clone());
                    d.symbol = Some(function.symbol.clone());
                    self.diagnostics.push(d);
                }
            }
            function.account = Some(account);
        }
    }

    /// What the signature of a converted function carries with it.
    fn signature_codes(&self, owner: &Symbol, member: &Symbol, sig: &Sig) -> Vec<&'static str> {
        let mut codes = BTreeSet::new();
        let project = &self.project;
        let constructor = member.kind == SymbolKind::Constructor;
        for (_, ty, _) in &sig.params {
            project.carried(ty, &mut codes);
            if !self.nullable_on() && ty.is_reference() {
                codes.insert("BE-W013");
            }
        }
        project.carried(&sig.ret, &mut codes);
        if project.holds(&sig.ret, |t| matches!(t, Ty::Float(_))) {
            codes.insert("BE-W009");
        }
        // A constructor makes every field, also those it does not name.
        if constructor && project.kind(owner) != Kind::Exception {
            project.carried(&Ty::Class(owner.id.clone()), &mut codes);
        }
        if member
            .params
            .iter()
            .any(|p| p.type_name == "CancellationToken")
        {
            codes.insert("BE-W011");
        }
        if matches!(member.name.as_str(), "Dispose" | "DisposeAsync") && member.params.is_empty() {
            codes.insert("BE-W015");
        }
        // Input with an enum: a value that is not declared is refused.
        let action = project.kind(owner) == Kind::Controller && has(member, "public");
        if action
            && sig
                .params
                .iter()
                .any(|(_, t, _)| project.holds(t, |t| matches!(t, Ty::Enum(_))))
        {
            codes.insert("BE-W012");
        }
        codes.into_iter().collect()
    }

    /// The stub that takes the place of code the safety check refuses.
    fn refused(&mut self, symbol: &Symbol, text: &str, signature: &str) -> Option<Part> {
        let why = accept::generated(text).err()?;
        let message = format!(
            "{}: the written code is refused: {why}",
            qualified(&symbol.id)
        );
        self.note("BE-X016", message, symbol);
        Some(self.stubbed(symbol, "BE-X016", signature))
    }

    /// A function no LLM can write: it needs something the output has not.
    pub(super) fn stubbed(&mut self, symbol: &Symbol, code: &'static str, signature: &str) -> Part {
        let text = self.stub_text(symbol, code, signature);
        self.result(symbol, Status::Manual, vec![code]);
        Part::function(symbol.id.clone(), text.clone(), text)
    }

    /// Top-level local functions, endpoints and what has no type around it.
    fn loose(&mut self, symbol: &'a Symbol) -> Part {
        let code = match symbol.kind {
            _ if has(symbol, "#else") || has(symbol, "extension") => "BE-X015",
            SymbolKind::Function => "BE-X014",
            _ => "BE-X007",
        };
        // `main.rs` is the template and has no `use` for anything.
        let uses = self.entry.then(|| std::mem::take(&mut self.uses));
        let mut signature = self.own_signature(symbol, "pub ");
        if let Some(uses) = uses {
            self.uses = uses;
            signature = signature.replace("-> AppResult<", "-> crate::conv_runtime::AppResult<");
        }
        self.stubbed(symbol, code, &signature)
    }

    fn function(
        &mut self,
        owner: &'a Symbol,
        member: &'a Symbol,
        mutates: bool,
        in_trait: Option<Sig>,
    ) -> Part {
        conv_core::stop::point();
        self.copied(member);
        let trait_signature = in_trait.as_ref().map(|s| self.signature(s, "    "));
        if schema::schema_type(self, owner) || schema::initialiser(self, owner, member) {
            let signature = trait_signature
                .unwrap_or_else(|| self.member_signature(owner, member, mutates, true));
            let text = self.stub_text(member, NOT_NEEDED, &signature);
            self.result(member, Status::NotNeeded, vec![NOT_NEEDED]);
            return Part::function(member.id.clone(), text.clone(), text);
        }
        // Members of a type keep the loose forms of their kind.
        let marked = has(member, "#else") || has(member, "extension");
        let fixed_code = match member.kind {
            SymbolKind::Method | SymbolKind::Constructor => marked.then_some("BE-X015"),
            SymbolKind::Accessor => marked.then_some("BE-X015"),
            SymbolKind::Function => Some("BE-X014"),
            _ if marked => Some("BE-X015"),
            _ => Some("BE-X007"),
        };
        if let Some(code) = fixed_code {
            let signature = trait_signature
                .unwrap_or_else(|| self.member_signature(owner, member, mutates, false));
            return self.stubbed(member, code, &signature);
        }
        if member.kind == SymbolKind::Constructor && validators::target(owner).is_some() {
            return self.validator(owner, member);
        }
        match body::function(self, owner, member, mutates, in_trait) {
            Body::Rule {
                mut sig,
                lines,
                account,
            } => {
                sig.codes.extend(self.signature_codes(owner, member, &sig));
                let signature = self.signature(&sig, "    ");
                let lines = if sig.of_trait && sig.is_async {
                    format!("        Box::pin(async move {{\n{lines}        }})\n")
                } else {
                    lines
                };
                let text = format!("{signature} {{\n{lines}    }}\n");
                if let Some(part) = self.refused(member, &text, &signature) {
                    return part;
                }
                let stub = self.stub_text(member, "BE-X001", &signature);
                self.result(member, Status::Converted, sig.codes.clone());
                self.accounted(account);
                Part::function(member.id.clone(), text, stub)
            }
            Body::Text {
                signature,
                text,
                mut codes,
                account,
            } => {
                if let Ok(sig) = body::signature(self, owner, member, false) {
                    codes.extend(self.signature_codes(owner, member, &sig));
                }
                if let Some(part) = self.refused(member, &text, &signature) {
                    return part;
                }
                let stub = self.stub_text(member, "BE-X001", &signature);
                self.result(member, Status::Converted, codes);
                self.accounted(account);
                Part::function(member.id.clone(), text, stub)
            }
            Body::Hole {
                signature,
                context,
                keep,
                codes,
            } => {
                let stub = self.stub_text(member, "BE-X001", &signature);
                // Comments can hold anything and translate nothing. Where
                // the literals are is read from the tree; `None` keeps the
                // function from being sent anywhere.
                let span = member.span.start_byte..member.span.end_byte;
                let read = self.node(member).and_then(|node| {
                    literals::of(&self.source.text, self.reading.as_ref(), node, span)
                });
                let (source, literals) = match read {
                    Some((source, literals)) => (source, Some(literals)),
                    None => (String::new(), None),
                };
                self.holes.push(Hole {
                    symbol: member.id.clone(),
                    source_path: self.source.path.clone(),
                    output_path: self.output.clone(),
                    language: "csharp".into(),
                    source,
                    signature: signature.trim().to_owned(),
                    context,
                    keep_names: keep,
                    rules: body::HOLE_RULES.iter().map(|r| (*r).to_owned()).collect(),
                    literals,
                    facts: self
                        .node(member)
                        .map(|node| constructs::of(self, owner, node))
                        .unwrap_or_default(),
                });
                self.result(member, Status::Manual, codes);
                Part::function(member.id.clone(), stub.clone(), stub)
            }
            Body::Stub { code, signature } => {
                let signature = signature
                    .or(trait_signature)
                    .unwrap_or_else(|| self.member_signature(owner, member, mutates, false));
                self.stubbed(member, code, &signature)
            }
        }
    }

    /// The constructor of a validator, written with what validates.
    fn validator(&mut self, owner: &'a Symbol, member: &'a Symbol) -> Part {
        let signature = "    pub fn new() -> AppResult<Self>";
        let text = match validators::write(self, owner) {
            Ok(text) => text,
            Err(why) => {
                self.note("BE-X007", why, member);
                return self.stubbed(member, "BE-X007", signature);
            }
        };
        if let Some(part) = self.refused(member, &text, signature) {
            return part;
        }
        let stub = self.stub_text(member, "BE-X001", signature);
        self.result(member, Status::Converted, vec!["BE-W022"]);
        Part::function(member.id.clone(), text, stub)
    }
}

pub(super) const VALIDATION: &[&str] = &[
    "AllowedValues",
    "DeniedValues",
    "Base64String",
    "FileExtensions",
    "Required",
    "Range",
    "StringLength",
    "MinLength",
    "MaxLength",
    "RegularExpression",
    "EmailAddress",
    "Phone",
    "Url",
    "Compare",
    "CreditCard",
    "Length",
];

fn unit_struct(name: &str) -> String {
    let allow = allow_type_lint(name).unwrap_or("");
    format!("{allow}pub struct {name};\n")
}

/// The JSON name .NET gives a property: the leading capitals become small.
pub(super) fn camel_case(name: &str) -> String {
    let mut chars: Vec<char> = name.chars().collect();
    for i in 0..chars.len() {
        let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_lowercase());
        if !chars[i].is_uppercase() || (i > 0 && next_is_lower) {
            break;
        }
        chars[i] = chars[i].to_lowercase().next().unwrap_or(chars[i]);
    }
    chars.into_iter().collect()
}

fn root_uses_status(module: &Module) -> bool {
    module.parts.iter().any(|p| p.text.contains("StatusCode::"))
        || module.below.values().any(root_uses_status)
}
