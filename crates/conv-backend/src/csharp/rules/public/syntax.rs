//! The allow list of syntax: every kind of node here has its handling below,
//! including what the language calls without naming it. Any other is `Unknown`.

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::state::sets_what_is_built;
use super::walk::{Level, Unit, Walk};
use super::world::{all, child, is_declaration, kids, text, written};
use super::{ATTRIBUTES, MOST_DEPTH, MOST_NODES, USER};

/// Node kinds that are read. A kind that is not here is never guessed at.
#[rustfmt::skip]
const ALLOWED: &[&str] = &[
    "accessor_declaration", "accessor_list", "alias_qualified_name", "and_pattern",
    "anonymous_object_creation_expression", "argument", "argument_list",
    "array_creation_expression", "array_rank_specifier", "array_type",
    "arrow_expression_clause", "as_expression", "assignment_expression", "attribute",
    "attribute_argument", "attribute_argument_list", "attribute_list",
    "attribute_target_specifier", "await_expression", "base_list", "binary_expression", "block",
    "boolean_literal", "bracketed_argument_list", "bracketed_parameter_list", "break_statement",
    "cast_expression", "catch_clause", "catch_declaration", "catch_filter_clause",
    "character_literal", "character_literal_content", "class_declaration", "collection_element",
    "collection_expression", "comment", "compilation_unit", "conditional_access_expression",
    "conditional_expression", "constant_pattern", "constructor_constraint",
    "constructor_declaration", "constructor_initializer", "continue_statement",
    "conversion_operator_declaration", "declaration_expression", "declaration_list",
    "declaration_pattern", "default_expression", "delegate_declaration", "discard",
    "do_statement", "documentation_comment", "element_access_expression", "element_binding_expression",
    "empty_statement", "enum_declaration", "enum_member_declaration",
    "enum_member_declaration_list", "escape_sequence", "event_declaration",
    "event_field_declaration", "explicit_interface_specifier", "expression_element",
    "expression_statement", "field_declaration", "file_scoped_namespace_declaration",
    "finally_clause", "for_statement", "foreach_statement", "from_clause", "generic_name",
    "group_clause", "identifier", "if_statement", "implicit_array_creation_expression",
    "implicit_object_creation_expression", "implicit_parameter", "implicit_type",
    "indexer_declaration", "initializer_expression", "integer_literal", "interface_declaration",
    "interpolated_string_expression", "interpolation", "interpolation_alignment_clause",
    "interpolation_brace", "interpolation_format_clause", "interpolation_quote",
    "interpolation_start", "invocation_expression", "is_expression", "is_pattern_expression",
    "join_clause", "join_into_clause", "lambda_expression", "let_clause", "list_pattern",
    "local_declaration_statement", "local_function_statement", "lock_statement",
    "member_access_expression", "member_binding_expression", "method_declaration", "modifier",
    "namespace_declaration", "negated_pattern", "null_literal", "nullable_type",
    "object_creation_expression", "operator_declaration", "or_pattern", "order_by_clause",
    "parameter", "parameter_list", "parenthesized_expression", "parenthesized_pattern",
    "parenthesized_variable_designation", "positional_pattern_clause",
    "postfix_unary_expression", "predefined_type", "prefix_unary_expression",
    "preproc_arg", "preproc_endregion", "preproc_nullable", "preproc_pragma", "preproc_region",
    "primary_constructor_base_type", "property_declaration", "property_pattern_clause",
    "qualified_name", "query_expression", "range_expression", "raw_string_content", "raw_string_end",
    "raw_string_literal", "raw_string_start", "real_literal", "record_declaration",
    "recursive_pattern", "relational_pattern", "return_statement", "select_clause",
    "slice_pattern", "spread_element", "string_content", "string_literal",
    "string_literal_content", "string_literal_encoding", "struct_declaration", "subpattern",
    "switch_body", "switch_expression", "switch_expression_arm", "switch_section",
    "switch_statement", "throw_expression", "throw_statement", "try_statement", "tuple_element",
    "tuple_expression", "tuple_pattern", "tuple_type", "type_argument_list", "type_parameter",
    "type_parameter_constraint", "type_parameter_constraints_clause", "type_parameter_list",
    "type_pattern", "typeof_expression", "using_directive", "using_statement", "var_pattern",
    "variable_declaration", "variable_declarator", "verbatim_string_literal", "when_clause",
    "where_clause", "while_statement", "with_element", "with_expression", "with_initializer",
    "yield_statement",
];

/// The kinds in a source that are not read.
#[cfg(test)]
pub(in super::super) fn kinds_outside(source: &str) -> BTreeSet<String> {
    let mut parser = tree_sitter::Parser::new();
    let ready = parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into());
    let Some(tree) = ready.ok().and_then(|()| parser.parse(source, None)) else {
        return BTreeSet::new();
    };
    all(tree.root_node())
        .into_iter()
        .filter(|n| n.is_named() && !ALLOWED.contains(&n.kind()))
        .map(|n| n.kind().to_owned())
        .collect()
}

#[rustfmt::skip]
const ENUMERATES: &[&str] = &[
    "GetEnumerator", "GetAsyncEnumerator", "MoveNext", "MoveNextAsync", "Current", "Dispose",
    "DisposeAsync",
];
#[rustfmt::skip]
const QUERIES: &[&str] = &[
    "Select", "Where", "SelectMany", "Join", "GroupJoin", "OrderBy", "OrderByDescending",
    "ThenBy", "ThenByDescending", "GroupBy", "Cast",
];
#[rustfmt::skip]
const AWAITS: &[&str] = &[
    "GetAwaiter", "GetResult", "IsCompleted", "OnCompleted", "UnsafeOnCompleted",
];
const COMPARES: &[&str] = &["ToString", "Equals", "GetHashCode"];
const MATCHES: &[&str] = &["Deconstruct", "Length", "Count", "Slice", "Equals"];

/// The members the language calls for a node, by name.
fn implicit(kind: &str) -> &'static [&'static str] {
    match kind {
        "foreach_statement" | "spread_element" | "from_clause" | "join_clause" => ENUMERATES,
        "query_expression" => QUERIES,
        "await_expression" => AWAITS,
        "using_statement" => &["Dispose", "DisposeAsync"],
        // `x[5..]` on a type that is no array or string calls these.
        "range_expression" => &["Slice", "Length", "Count"],
        "lock_statement" => &["EnterScope", "Dispose"],
        "collection_expression" | "initializer_expression" | "with_element" => &["Add"],
        "tuple_expression" | "tuple_pattern" | "parenthesized_variable_designation" => {
            &["Deconstruct"]
        }
        "interpolation" | "binary_expression" | "assignment_expression" => COMPARES,
        "is_pattern_expression" | "switch_expression" | "switch_statement" => MATCHES,
        _ => &[],
    }
}

impl<'w, 't> Walk<'w, 't> {
    /// What the language calls by itself: every project member of that name,
    /// an instance or an extension one.
    fn called(&mut self, u: usize, name: &str) {
        let world = self.world;
        for &m in world.methods.get(name).into_iter().flatten() {
            self.member(m, u);
        }
        for &m in world.values.get(name).into_iter().flatten() {
            if m.node.kind() != "parameter" {
                self.state(m, u, name);
                self.member(m, u);
            }
        }
    }

    fn indexers(&mut self, u: usize) {
        let world = self.world;
        for (t, ty) in world.types.iter().enumerate() {
            let body = ty.node.child_by_field_name("body");
            for m in body.map(kids).unwrap_or_default() {
                if m.kind() == "indexer_declaration" {
                    self.push(m, t, Some(u), false);
                }
            }
        }
    }

    fn attribute(&mut self, u: usize, n: Node<'t>) {
        let world = self.world;
        let unit: Unit<'t> = self.units[u];
        let file = world.types[unit.owner].file;
        let Some(name) = n.child_by_field_name("name") else {
            return;
        };
        let (name, _) = written(text(world, file, name));
        let name = name.strip_suffix("Attribute").unwrap_or(&name);
        let long = format!("{name}Attribute");
        // The project's own type first, whatever its name.
        let mut own = world.resolve(name, 0, Some(unit.owner));
        own.extend(world.resolve(&long, 0, Some(unit.owner)));
        if world.aliases.contains(name) || world.aliases.contains(&long) {
            self.found(Level::Unknown, Some(u), &format!("{name}, an alias"));
        }
        if USER.contains(&name) {
            self.found(Level::User, Some(u), name);
        } else if own.is_empty()
            && !ATTRIBUTES.contains(&name)
            && !(name == "Mapper" && world.mapper_class(unit.owner))
        {
            self.found(Level::Unknown, Some(u), name);
        }
        for t in own {
            self.whole(t, Some(u));
        }
    }

    /// `Send` or `Publish`: unless the value's own type is written there, any
    /// handler can run.
    fn sent(&mut self, u: usize, call: Node<'t>) {
        let world = self.world;
        let unit = self.units[u];
        let file = world.types[unit.owner].file;
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        let name = match function.kind() {
            "member_access_expression" | "member_binding_expression" => {
                function.child_by_field_name("name")
            }
            "conditional_access_expression" => child(function, "member_binding_expression")
                .and_then(|b| b.child_by_field_name("name")),
            _ => Some(function),
        };
        let Some(name) = name else { return };
        let (name, _) = written(text(world, file, name));
        if !["Send", "Publish", "CreateStream"].contains(&name.as_str()) {
            return;
        }
        let value = call
            .child_by_field_name("arguments")
            .and_then(|a| kids(a).first().copied())
            .and_then(|a| kids(a).last().copied());
        let made = value
            .filter(|v| v.kind() == "object_creation_expression")
            .and_then(|v| v.child_by_field_name("type"))
            .map(|ty| {
                let whole = text(world, file, ty);
                let head = whole.split('<').next().unwrap_or(whole);
                world.resolve(head, written(whole).1, Some(unit.owner))
            })
            .unwrap_or_default();
        // A parameter sent on: its declared type, where that is certain and
        // one handler takes it.
        let made = match value.filter(|v| made.is_empty() && v.kind() == "identifier") {
            Some(v) => world
                .request_of(unit.owner, v)
                .filter(|&t| world.handler_of(t).is_some())
                .into_iter()
                .collect(),
            None => made,
        };
        if made.is_empty() {
            self.every_handler(u);
            return;
        }
        for t in made {
            for base in world.above(t) {
                self.touch(base, Some(u), false);
            }
        }
        // A handler of something wider than one project type takes it too.
        for t in 0..world.types.len() {
            let wide = world.types[t].bases.iter().any(|(b, args)| {
                b.ends_with("NotificationHandler")
                    && args
                        .first()
                        .is_some_and(|a| !world.by_name.contains_key(&written(a).0))
            });
            if wide && name == "Publish" {
                self.whole(t, Some(u));
            }
        }
    }

    /// Whether every node of the unit is of a kind that is read.
    fn read_whole(&mut self, u: usize) -> bool {
        let unit = self.units[u];
        let mut work = vec![(unit.node, 0)];
        while let Some((n, depth)) = work.pop() {
            // Reading a name looks through every scope around it, so the time
            // grows with the square of the depth and more.
            if depth > MOST_DEPTH {
                self.found(Level::Unknown, Some(u), "code nested too deep to be read");
                return false;
            }
            if is_declaration(n.kind()) && n != unit.node {
                continue;
            }
            self.nodes += 1;
            if self.nodes > MOST_NODES {
                self.found(Level::Unknown, Some(u), "more code than is read");
                return false;
            }
            if n.is_named() && !ALLOWED.contains(&n.kind()) {
                self.found(Level::Unknown, Some(u), n.kind());
                return false;
            }
            work.extend(kids(n).into_iter().map(|k| (k, depth + 1)));
        }
        true
    }

    pub(super) fn visit(&mut self, u: usize) {
        let world = self.world;
        let unit = self.units[u];
        let file = world.types[unit.owner].file;
        if !self.read_whole(u) {
            return;
        }
        // A type's own parts are walked one by one.
        if !is_declaration(unit.node.kind()) {
            self.words(u);
        }
        let mut work = vec![unit.node];
        while let Some(n) = work.pop() {
            let kind = n.kind();
            if is_declaration(kind) && n != unit.node {
                continue;
            }
            for name in implicit(kind) {
                self.called(u, name);
            }
            match kind {
                "comment"
                | "modifier"
                | "explicit_interface_specifier"
                | "type_parameter_list"
                | "using_directive" => continue,
                "base_list" => {
                    for b in kids(n) {
                        match b.kind() {
                            "argument_list" => work.push(b),
                            "primary_constructor_base_type" => {
                                for c in kids(b) {
                                    if c.kind() == "argument_list" {
                                        work.push(c);
                                    } else {
                                        self.type_at(u, c, false);
                                    }
                                }
                            }
                            _ => self.type_at(u, b, false),
                        }
                    }
                    continue;
                }
                "attribute" => {
                    self.attribute(u, n);
                    work.extend(child(n, "attribute_argument_list"));
                    continue;
                }
                "local_declaration_statement" => {
                    let line = text(world, file, n);
                    if line.starts_with("using ") || line.starts_with("await using") {
                        for name in ["Dispose", "DisposeAsync"] {
                            self.called(u, name);
                        }
                    }
                }
                "element_access_expression" | "element_binding_expression" => self.indexers(u),
                "assignment_expression"
                | "postfix_unary_expression"
                | "prefix_unary_expression" => self.written_to(u, n),
                "member_access_expression" => {
                    let name = n.child_by_field_name("name");
                    let receiver = n.child_by_field_name("expression");
                    if let (Some(name), Some(receiver)) = (name, receiver) {
                        let call = n.parent().is_some_and(|p| {
                            p.kind() == "invocation_expression"
                                && p.child_by_field_name("function") == Some(n)
                        });
                        let locals = self.visible(unit, n);
                        let factory = unit.registration
                            && written(text(world, file, name)).0 == "GetRequiredService"
                            && locals.contains(text(world, file, receiver));
                        if !call && self.constant(unit, receiver, name) {
                            continue;
                        }
                        if factory {
                            for t in all(name) {
                                if t.kind() == "type_argument_list" {
                                    kids(t).into_iter().for_each(|t| self.type_at(u, t, true));
                                }
                            }
                        } else {
                            self.name(u, Some(receiver), name, call, &locals);
                            work.push(receiver);
                        }
                        continue;
                    }
                }
                "conditional_access_expression" => {
                    let receiver = n.child_by_field_name("condition").or(n.named_child(0));
                    let binding = child(n, "member_binding_expression");
                    if let (Some(receiver), Some(binding)) = (receiver, binding)
                        && let Some(name) = binding.child_by_field_name("name")
                    {
                        let call = n
                            .parent()
                            .is_some_and(|p| p.kind() == "invocation_expression");
                        let locals = self.visible(unit, n);
                        self.name(u, Some(receiver), name, call, &locals);
                        work.push(receiver);
                        continue;
                    }
                }
                // `a?.b.c`: the binding seen deeper down.
                "member_binding_expression" => {
                    if let Some(name) = n.child_by_field_name("name") {
                        let call = n
                            .parent()
                            .is_some_and(|p| p.kind() == "invocation_expression");
                        let locals = self.visible(unit, n);
                        self.name(u, Some(n), name, call, &locals);
                        continue;
                    }
                }
                "invocation_expression" => {
                    self.sent(u, n);
                    if let Some(f) = n.child_by_field_name("function")
                        && matches!(f.kind(), "identifier" | "generic_name")
                    {
                        let locals = self.visible(unit, n);
                        self.name(u, None, f, true, &locals);
                        work.extend(n.child_by_field_name("arguments"));
                        continue;
                    }
                }
                "initializer_expression" => {
                    for c in kids(n) {
                        // `Name = value` sets a member of what is built.
                        if c.kind() == "assignment_expression" && sets_what_is_built(c) {
                            work.extend(c.child_by_field_name("right"));
                        } else {
                            work.push(c);
                        }
                    }
                    continue;
                }
                // `x is { Name: .. }` reads `Name` of what is tested.
                "subpattern" => {
                    if let Some(name) = n.named_child(0).filter(|c| c.kind() == "identifier")
                        && n.named_child_count() > 1
                    {
                        let locals = self.visible(unit, n);
                        self.name(u, Some(n), name, false, &locals);
                        work.extend(kids(n).into_iter().skip(1));
                        continue;
                    }
                }
                "identifier" => {
                    let locals = self.visible(unit, n);
                    self.name(u, None, n, false, &locals);
                    continue;
                }
                "generic_name" => {
                    self.type_at(u, n, true);
                    continue;
                }
                "qualified_name"
                | "alias_qualified_name"
                | "predefined_type"
                | "implicit_type"
                | "nullable_type"
                | "array_type"
                | "tuple_type" => {
                    self.type_at(u, n, true);
                    continue;
                }
                _ => {}
            }
            let mut cursor = n.walk();
            if !cursor.goto_first_child() {
                continue;
            }
            loop {
                let c = cursor.node();
                match cursor.field_name() {
                    // The name being declared.
                    Some("name") if kind != "argument" => {}
                    Some("type" | "returns") => self.type_at(u, c, true),
                    Some("left") if kind == "foreach_statement" => {}
                    _ if c.is_named() => work.push(c),
                    _ => {}
                }
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
    }

    /// The names that are declared where `at` stands: those of the blocks,
    /// lambdas and functions around it, not of those beside it.
    pub(super) fn visible(&self, unit: Unit<'t>, at: Node<'t>) -> BTreeSet<&'t str> {
        let world = self.world;
        let file = world.types[unit.owner].file;
        let mut found = BTreeSet::new();
        let mut scope = Some(at);
        while let Some(s) = scope {
            if s.kind() == "accessor_declaration" {
                found.insert("value");
            }
            // What this scope declares, not looking into inner scopes.
            let mut work = vec![s];
            while let Some(n) = work.pop() {
                if n.kind() == "local_function_statement"
                    && let Some(name) = n.child_by_field_name("name")
                {
                    found.insert(text(world, file, name));
                }
                if n != s
                    && matches!(
                        n.kind(),
                        "block" | "lambda_expression" | "local_function_statement"
                    )
                {
                    continue;
                }
                // What these declare is gone after them.
                if n != s
                    && matches!(
                        n.kind(),
                        "for_statement"
                            | "foreach_statement"
                            | "using_statement"
                            | "while_statement"
                            | "catch_clause"
                            | "query_expression"
                            | "switch_statement"
                            | "switch_section"
                            | "switch_expression_arm"
                            | "fixed_statement"
                    )
                {
                    continue;
                }
                let named = match n.kind() {
                    "parameter"
                    | "variable_declarator"
                    | "declaration_pattern"
                    | "catch_declaration"
                    | "declaration_expression"
                    | "from_clause"
                    | "let_clause"
                    | "recursive_pattern"
                    | "var_pattern" => n.child_by_field_name("name").or_else(|| {
                        // Never the type that is written there.
                        let ty = n.child_by_field_name("type");
                        kids(n)
                            .into_iter()
                            .find(|c| c.kind() == "identifier" && Some(*c) != ty)
                    }),
                    "foreach_statement" => n.child_by_field_name("left"),
                    "implicit_parameter" => Some(n),
                    "parenthesized_variable_designation" | "tuple_pattern" => {
                        found.extend(kids(n).into_iter().map(|c| text(world, file, c)));
                        None
                    }
                    "lambda_expression" => n
                        .child_by_field_name("parameters")
                        .filter(|p| p.kind() != "parameter_list"),
                    _ => None,
                };
                if let Some(named) = named {
                    found.insert(text(world, file, named));
                }
                work.extend(kids(n));
            }
            if s == unit.node {
                break;
            }
            scope = s.parent();
        }
        found
    }

    /// Every name a piece of code declares anywhere.
    pub(super) fn locals(&self, unit: Unit<'t>) -> BTreeSet<&'t str> {
        all(unit.node)
            .into_iter()
            .flat_map(|n| self.visible(unit, n))
            .collect()
    }
}
