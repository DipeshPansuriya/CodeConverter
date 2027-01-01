//! The loops of a tracked session (row 2920, slice 3b): a `foreach` that finds
//! a row by its key or adds and saves it, and a `for` that asks a query until
//! it says no. Each is read whole; anything else in it gives `None`.

use tree_sitter::Node;

use super::session::Session;
use super::{Tx, Ty, children, operator, text, walk};
use crate::csharp::data::query::Table;
use crate::rustgen::ident;

/// `set.AddRange(list.Select(x => new T { .. }))` over the list of a loop.
#[derive(Clone)]
pub(super) struct Range<'t> {
    pub set: Node<'t>,
    list: String,
    item: String,
    made: Node<'t>,
}

impl Looped<'_> {
    /// Whether the node is the object this loop adds.
    pub(super) fn saves_into(&self, node: Node<'_>) -> bool {
        matches!(self, Looped::FindAdd { made, .. } if made.id() == node.id())
    }
}

#[derive(Clone)]
pub(super) enum Looped<'t> {
    /// `var t = await set.FindAsync([item]); if (t == null) { t = new ..; Add;
    /// Save } list.Add(t);`
    FindAdd {
        item: String,
        /// What the loop walks.
        listed: Node<'t>,
        /// `context.Set`.
        set: Node<'t>,
        found: String,
        made: Node<'t>,
        list: String,
    },
    /// `for (var i = n; await set.AnyAsync(..); i++) { x = ..; }`
    Until {
        counter: String,
        start: Node<'t>,
        test: Node<'t>,
        body: Node<'t>,
    },
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    fn same_text(&self, node: Node<'t>, wanted: &str) -> bool {
        crate::csharp::syntax::canonical(node, &self.file.source.text) == wanted
    }

    /// `[await] holder.Set.name(args)` as `(Set access, name, args)`, the
    /// token left out.
    fn on_set(&self, node: Node<'t>, holder: &str) -> Option<(Node<'t>, &'f str, Vec<Node<'t>>)> {
        let call = match node.kind() {
            "await_expression" => node.named_child(0)?,
            _ => node,
        };
        let (set, name, arguments) = self.method_call(call)?;
        (set.kind() == "member_access_expression"
            && set
                .child_by_field_name("expression")
                .map(|e| text(self.file, e))
                == Some(holder))
        .then_some((set, name, arguments))
    }

    /// Whether the node is what a `FindAdd` loop walks: it was read with it.
    pub(super) fn walked_by_a_loop(&self, node: Node<'t>) -> bool {
        node.parent().is_some_and(|p| {
            p.kind() == "foreach_statement"
                && p.child_by_field_name("right")
                    .is_some_and(|r| r.id() == node.id())
                && self.session_loop(p)
        })
    }

    /// The loop `node`, if it is one of the two shapes over `holder`.
    pub(super) fn looped(&self, holder: &str, node: Node<'t>) -> Option<Looped<'t>> {
        match node.kind() {
            "foreach_statement" => self.find_add(holder, node),
            "for_statement" => self.until(holder, node),
            _ => None,
        }
    }

    fn find_add(&self, holder: &str, node: Node<'t>) -> Option<Looped<'t>> {
        let item = node
            .child_by_field_name("left")
            .filter(|n| n.kind() == "identifier")?;
        let item = text(self.file, item);
        let kind = text(self.file, node.child_by_field_name("type")?);
        matches!(kind, "var" | "string").then_some(())?;
        let body = node
            .child_by_field_name("body")
            .filter(|b| b.kind() == "block")?;
        let [read, test, listed] = children(body)[..] else {
            return None;
        };
        // `var t = await holder.Set.FindAsync([item], token);`
        (read.kind() == "local_declaration_statement").then_some(())?;
        let declaration = children(read).into_iter().next()?;
        (declaration.kind() == "variable_declaration"
            && text(self.file, declaration.child_by_field_name("type")?) == "var")
            .then_some(())?;
        let declarators: Vec<Node<'t>> = children(declaration)
            .into_iter()
            .filter(|n| n.kind() == "variable_declarator")
            .collect();
        let [one] = declarators[..] else { return None };
        let found = text(self.file, one.child_by_field_name("name")?);
        let value = children(one).into_iter().nth(1)?;
        (value.kind() == "await_expression").then_some(())?;
        let (set, name, arguments) = self.on_set(value, holder)?;
        let [key] = arguments[..] else { return None };
        (name == "FindAsync"
            && [
                item.to_owned(),
                format!("[{item}]"),
                format!("new object[]{{{item}}}"),
            ]
            .iter()
            .any(|k| self.same_text(key, k)))
        .then_some(())?;
        // `if (t == null) { .. }`
        (test.kind() == "if_statement" && test.child_by_field_name("alternative").is_none())
            .then_some(())?;
        let condition = test.child_by_field_name("condition")?;
        (self.same_text(condition, &format!("{found}==null"))
            || self.same_text(condition, &format!("{found} is null")))
        .then_some(())?;
        let block = test
            .child_by_field_name("consequence")
            .filter(|b| b.kind() == "block")?;
        let [make, add, save] = children(block)[..] else {
            return None;
        };
        let call = |statement: Node<'t>| -> Option<Node<'t>> {
            (statement.kind() == "expression_statement")
                .then(|| statement.named_child(0))
                .flatten()
        };
        let make = call(make).filter(|n| n.kind() == "assignment_expression")?;
        (operator(self.file, make) == "="
            && text(self.file, make.child_by_field_name("left")?) == found)
            .then_some(())?;
        let made = make
            .child_by_field_name("right")
            .filter(|n| n.kind() == "object_creation_expression")?;
        // Only the key the row was asked for.
        let initial = children(made.child_by_field_name("initializer")?);
        let [only] = initial[..] else { return None };
        (only.kind() == "assignment_expression"
            && text(self.file, only.child_by_field_name("right")?) == item)
            .then_some(())?;
        let add = call(add)?;
        let waits = add.kind() == "await_expression";
        let (of, name, arguments) = self.on_set(add, holder)?;
        let [given] = arguments[..] else { return None };
        (text(self.file, of) == text(self.file, set)
            && name == if waits { "AddAsync" } else { "Add" }
            && text(self.file, given) == found)
            .then_some(())?;
        let save = call(save).filter(|n| n.kind() == "await_expression")?;
        let (on, name, arguments) = self.method_call(save.named_child(0)?)?;
        (text(self.file, on) == holder && name == "SaveChangesAsync" && arguments.is_empty())
            .then_some(())?;
        // `list.Add(t);`
        let push = call(listed).filter(|n| n.kind() == "invocation_expression")?;
        let (on, name, arguments) = self.method_call(push)?;
        let [given] = arguments[..] else { return None };
        (on.kind() == "identifier" && name == "Add" && text(self.file, given) == found)
            .then_some(())?;
        let list = text(self.file, on);
        self.only_filled(list, node)?;
        Some(Looped::FindAdd {
            item: item.to_owned(),
            listed: node.child_by_field_name("right")?,
            set,
            found: found.to_owned(),
            made,
            list: list.to_owned(),
        })
    }

    /// `var list = new List<T>();`, filled by the loop alone, and after it
    /// only asked for what `AddRange` takes.
    fn only_filled(&self, list: &str, filled: Node<'t>) -> Option<()> {
        let mut declared = false;
        for used in walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && text(self.file, *n) == list)
        {
            let up = used.parent()?;
            if up.kind() == "variable_declarator" {
                let value = children(up).into_iter().nth(1)?;
                let made = value.kind() == "object_creation_expression"
                    && value.child_by_field_name("initializer").is_none()
                    && value
                        .child_by_field_name("arguments")
                        .is_none_or(|a| children(a).is_empty())
                    && text(self.file, value.child_by_field_name("type")?).starts_with("List<");
                (made && up.start_byte() < filled.start_byte()).then_some(())?;
                declared = true;
                continue;
            }
            if filled.byte_range().contains(&used.start_byte()) {
                continue;
            }
            // `list.Select(..)`, itself an argument.
            (up.kind() == "member_access_expression"
                && text(self.file, up.child_by_field_name("name")?) == "Select"
                && up.parent()?.parent()?.kind() == "argument"
                && used.start_byte() > filled.start_byte())
            .then_some(())?;
        }
        declared.then_some(())
    }

    fn until(&self, holder: &str, node: Node<'t>) -> Option<Looped<'t>> {
        let declaration = node
            .child_by_field_name("initializer")
            .filter(|n| n.kind() == "variable_declaration")?;
        matches!(
            text(self.file, declaration.child_by_field_name("type")?),
            "var" | "int"
        )
        .then_some(())?;
        let declarators: Vec<Node<'t>> = children(declaration)
            .into_iter()
            .filter(|n| n.kind() == "variable_declarator")
            .collect();
        let [one] = declarators[..] else { return None };
        let counter = text(self.file, one.child_by_field_name("name")?);
        let start = children(one)
            .into_iter()
            .nth(1)
            .filter(|n| n.kind() == "integer_literal")?;
        let test = node.child_by_field_name("condition")?;
        (test.kind() == "await_expression").then_some(())?;
        let (_, name, _) = self.on_set(test, holder)?;
        (name == "AnyAsync").then_some(())?;
        let update = node.child_by_field_name("update")?;
        self.same_text(update, &format!("{counter}++"))
            .then_some(())?;
        let body = node
            .child_by_field_name("body")
            .filter(|b| b.kind() == "block")?;
        for statement in children(body) {
            let assigned = (statement.kind() == "expression_statement")
                .then(|| statement.named_child(0))
                .flatten()
                .filter(|n| n.kind() == "assignment_expression")?;
            let left = assigned.child_by_field_name("left")?;
            (operator(self.file, assigned) == "="
                && left.kind() == "identifier"
                && text(self.file, left) != counter
                && walk(assigned)
                    .into_iter()
                    .all(|n| !matches!(n.kind(), "invocation_expression" | "await_expression")))
            .then_some(())?;
        }
        Some(Looped::Until {
            counter: counter.to_owned(),
            start,
            test,
            body,
        })
    }

    /// The loop in Rust. The names it declares end with it.
    pub(super) fn loop_statement(&mut self, looped: &Looped<'t>, indent: usize) -> Option<String> {
        let outer = self.locals.clone();
        let written = match looped {
            Looped::FindAdd {
                item,
                listed,
                set,
                found,
                made,
                list,
            } => self.find_add_loop(item, *listed, *set, found, *made, list, indent),
            Looped::Until {
                counter,
                start,
                test,
                body,
            } => self.until_loop(counter, *start, *test, *body, indent),
        };
        self.locals = outer;
        written
    }

    /// The strings a `foreach` walks, `(a ?? []).Distinct(Ordinal)` included,
    /// and whether each is taken once.
    fn walked_strings(&mut self, listed: Node<'t>) -> Option<(String, bool)> {
        let mut source = listed;
        let mut once = false;
        if listed.kind() == "invocation_expression" {
            let (on, name, arguments) = self.method_call(listed)?;
            let ordinal = match arguments[..] {
                [] => true,
                [one] => text(self.file, one) == "StringComparer.Ordinal",
                _ => false,
            };
            (name == "Distinct" && ordinal).then_some(())?;
            (source, once) = (on, true);
        }
        while source.kind() == "parenthesized_expression" {
            source = source.named_child(0)?;
        }
        let empty = source.kind() == "binary_expression"
            && operator(self.file, source) == "??"
            && self.same_text(source.child_by_field_name("right")?, "[]");
        if empty {
            source = source.child_by_field_name("left")?;
        }
        let (code, ty) = self.place(source)?;
        let code = match ty {
            Ty::Option(inner) if empty && *inner == Ty::Vec(Box::new(Ty::Str)) => {
                format!("{code}.clone().unwrap_or_default()")
            }
            Ty::Vec(inner) if !empty && *inner == Ty::Str => format!("{code}.clone()"),
            _ => return None,
        };
        Some((code, once))
    }

    #[allow(clippy::too_many_arguments)]
    fn find_add_loop(
        &mut self,
        item: &str,
        listed: Node<'t>,
        set: Node<'t>,
        found: &str,
        made: Node<'t>,
        list: &str,
        indent: usize,
    ) -> Option<String> {
        let pad = " ".repeat(indent);
        let (walked, once) = self.walked_strings(listed)?;
        let set = self.dbset_of(set)?;
        let (table, context) = (set.table.clone(), set.context.clone());
        // One key, a string the program gives.
        let [key] = &table.key[..] else { return None };
        let column = table.fields.iter().find(|f| &f.column == key)?;
        let initial = children(made.child_by_field_name("initializer")?);
        let property = text(self.file, initial.first()?.child_by_field_name("left")?);
        (column.cs == "string" && column.property == property).then_some(())?;
        let kept = self.locals.get(list)?.clone();
        (kept.ty == Ty::Vec(Box::new(set.entity.clone()))).then_some(())?;

        let name = ident(item);
        self.declare(item, name.clone(), Ty::Str, false);
        let read = self.found_by_key(&set, &format!("{name}.clone()"))?;
        let local = ident(found);
        let class = self.rust(&set.entity);
        self.declare(
            found,
            local.clone(),
            Ty::Option(Box::new(set.entity.clone())),
            true,
        );
        let (value, ty) = self.expr(made, None)?;
        (ty == set.entity).then_some(())?;
        let add = self.added(found, made)?;
        self.alone()?;
        let save = self.saving(&context)?;
        let mut code = String::new();
        if once {
            code.push_str(&format!(
                "{pad}let mut conv_seen = std::collections::BTreeSet::<String>::new();\n"
            ));
        }
        code.push_str(&format!("{pad}for {name} in {walked} {{\n"));
        if once {
            code.push_str(&format!(
                "{pad}    if !conv_seen.insert({name}.clone()) {{ continue; }}\n"
            ));
        }
        code.push_str(&format!(
            "{pad}    let mut {local}: Option<{class}> = {read};\n\
             {pad}    if {local}.is_none() {{\n\
             {pad}        {local} = Some({value});\n\
             {pad}        {add}\n\
             {pad}        {save};\n\
             {pad}    }}\n\
             {pad}    let Some(conv_row) = &{local} else {{ return Err(AppError::internal(\"NullReferenceException\")) }};\n\
             {pad}    {list}.push(conv_row.clone());\n\
             {pad}}}\n",
            list = kept.name,
        ));
        Some(code)
    }

    fn until_loop(
        &mut self,
        counter: &str,
        start: Node<'t>,
        test: Node<'t>,
        body: Node<'t>,
        indent: usize,
    ) -> Option<String> {
        let pad = " ".repeat(indent);
        let name = ident(counter);
        let first = text(self.file, start).parse::<i32>().ok()?;
        self.declare(counter, name.clone(), Ty::Int("i32"), true);
        let test = self.typed(test, &Ty::Bool)?;
        let inner = self.block(body, indent + 8)?;
        Some(format!(
            "{pad}{{\n{pad}    let mut {name}: i32 = {first};\n{pad}    while {test} {{\n{inner}{pad}        {name} = {name}.wrapping_add(1);\n{pad}    }}\n{pad}}}\n"
        ))
    }

    /// The `AddRange` call, if it is that shape over the list of a loop.
    pub(super) fn range(&self, call: Node<'t>, session: &Session<'t>) -> Option<Range<'t>> {
        let (set, _, arguments) = self.method_call(call)?;
        let [rows] = arguments[..] else { return None };
        (rows.kind() == "invocation_expression").then_some(())?;
        let function = rows
            .child_by_field_name("function")
            .filter(|f| f.kind() == "member_access_expression")?;
        let list = function.child_by_field_name("expression")?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let [lambda] = children(rows.child_by_field_name("arguments")?)[..] else {
            return None;
        };
        let lambda = lambda
            .named_child(0)
            .filter(|n| n.kind() == "lambda_expression")?;
        let item = lambda.child_by_field_name("parameters")?;
        let made = lambda
            .child_by_field_name("body")
            .filter(|n| n.kind() == "object_creation_expression")?;
        let list = text(self.file, list);
        (name == "Select"
            && item.kind() == "implicit_parameter"
            && made
                .child_by_field_name("arguments")
                .is_none_or(|a| children(a).is_empty())
            && session.filled_by_a_loop(list))
        .then(|| Range {
            set,
            list: list.to_owned(),
            item: text(self.file, item).to_owned(),
            made,
        })
    }

    /// Nothing but `return x;` or `return new T(x);` follows the save.
    pub(super) fn only_the_answer(&self, body: Node<'t>, save: Node<'t>) -> Option<()> {
        (save.parent()?.id() == body.id()).then_some(())?;
        let after: Vec<Node<'t>> = children(body)
            .into_iter()
            .filter(|n| n.start_byte() >= save.end_byte())
            .collect();
        let [answer] = after[..] else { return None };
        let value = (answer.kind() == "return_statement")
            .then(|| answer.named_child(0))
            .flatten()?;
        let plain = match value.kind() {
            "identifier" => true,
            "object_creation_expression" => {
                value.child_by_field_name("initializer").is_none()
                    && children(value.child_by_field_name("arguments")?)
                        .iter()
                        .all(|a| a.named_child(0).is_some_and(|v| v.kind() == "identifier"))
            }
            _ => false,
        };
        plain.then_some(())
    }

    /// The `!many` navigations the new object sets: (property, what it is given).
    fn set_by(&self, made: Node<'t>) -> Option<Vec<(&'f str, &'f str)>> {
        children(made.child_by_field_name("initializer")?)
            .into_iter()
            .map(|one| {
                (one.kind() == "assignment_expression" && operator(self.file, one) == "=")
                    .then_some(())?;
                let right = one.child_by_field_name("right")?;
                (right.kind() == "identifier").then_some(())?;
                Some((
                    text(self.file, one.child_by_field_name("left")?),
                    text(self.file, right),
                ))
            })
            .collect()
    }

    /// The list of `parent` that the rows of the range hang on.
    pub(super) fn filled_list(
        &self,
        parent: &Table,
        child: &Table,
        range: &Range<'t>,
    ) -> Option<String> {
        let given = self.set_by(range.made)?;
        let to_parent = child.links.iter().find(|l| {
            !l.many
                && l.class == parent.class
                && given.iter().any(|g| g.0 == l.property && g.1 != range.item)
        })?;
        parent
            .links
            .iter()
            .find(|l| {
                l.many
                    && l.class == child.class
                    && l.on.len() == to_parent.on.len()
                    && l.on
                        .iter()
                        .all(|(there, here)| to_parent.on.contains(&(here.clone(), there.clone())))
            })
            .map(|l| l.property.clone())
    }

    /// The rows of an `AddRange`: each is added to the tracker and put into
    /// the list of the new row, in the order EF fills it.
    pub(super) fn ranged(&mut self, range: &Range<'t>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        let set = self.dbset_of(range.set)?;
        let (child, context) = (set.table.clone(), set.context.clone());
        self.context_known(&child.context)?;
        let written = self
            .file
            .project
            .facts()?
            .writes
            .iter()
            .find(|w| w.class == child.class && w.context == child.context)?;
        written.identity.is_none().then_some(())?;
        let Ty::Class(id) = &set.entity else {
            return None;
        };
        let symbol = self.file.project.symbol(id)?;
        (text(self.file, range.made.child_by_field_name("type")?) == child.class).then_some(())?;
        let fields = self.file.project.fields(symbol);
        let kept = self.locals.get(&range.list)?.clone();
        let Ty::Vec(item) = &kept.ty else { return None };
        let item = (**item).clone();
        let Ty::Class(item_id) = &item else {
            return None;
        };
        let item_class = self.file.project.symbol(item_id)?.name.clone();

        let (all, columns) = self.all_columns(&set.entity)?;
        let model = self.model_of(&all, &columns)?;
        let mut navs: Vec<Option<String>> = vec![None; child.parents.len()];
        let mut found = String::new();
        // (own column, field of the child, what it holds)
        let mut held: Vec<(String, String)> = Vec::new();
        let mut parent_row: Option<(String, Table)> = None;
        let mut patches = Vec::new();
        for (property, given) in self.set_by(range.made)? {
            let link = child
                .links
                .iter()
                .find(|l| l.property == property && !l.many)?;
            let at = child.parents.iter().position(|p| {
                p.class == link.class
                    && link.on.len() == p.columns.len()
                    && p.columns
                        .iter()
                        .all(|c| link.on.iter().any(|on| &on.0 == c))
            })?;
            navs[at].is_none().then_some(())?;
            let (table, of_row, row, id) = if given == range.item {
                (link.class == item_class).then_some(())?;
                let (_, of, key) = self.key_at(item.clone(), "conv_item")?;
                found.push_str(&format!(
                    "{pad}    let conv_nav{at} = {{ let conv_key = {key}; let conv_id = {context}.tracker().id({of}, &conv_key); conv_id }};\n"
                ));
                (
                    self.file.project.facts()?.table(&link.class).ok()?.clone(),
                    item.clone(),
                    None,
                    format!("conv_nav{at}"),
                )
            } else {
                // The one new row the database numbers, added before.
                let entry = self.numbered_entry(given)?;
                let entity = self.class_of(given, true)?;
                let Ty::Class(of) = &entity else { return None };
                let class = self.file.project.symbol(of)?.name.clone();
                (class == link.class && parent_row.is_none()).then_some(())?;
                let table = self.file.project.facts()?.table(&class).ok()?.clone();
                parent_row = Some((given.to_owned(), table.clone()));
                (
                    table,
                    entity,
                    Some(given.to_owned()),
                    format!("Some({entry})"),
                )
            };
            navs[at] = Some(id);
            // The columns of the key the child holds.
            let Ty::Class(principal) = &of_row else {
                return None;
            };
            let principal = self.file.project.symbol(principal)?;
            let theirs = self.file.project.fields(principal);
            for (own, other) in &link.on {
                let column = child.fields.iter().find(|f| &f.column == own);
                let Some(column) = column else {
                    // A shadow column: no property holds it.
                    continue;
                };
                let field = fields.iter().find(|f| f.source == column.property)?;
                let from = table.fields.iter().find(|f| &f.column == other)?;
                let from = theirs.iter().find(|f| f.source == from.property)?;
                (field.ty == from.ty).then_some(())?;
                match &row {
                    None => held.push((
                        field.name.clone(),
                        format!("conv_item.{}.clone()", from.name),
                    )),
                    Some(row) => {
                        let local = self.locals.get(row)?.name.clone();
                        held.push((field.name.clone(), format!("{local}.{}.clone()", from.name)));
                        patches.push((local, field.name.clone(), from.name.clone()));
                    }
                }
            }
        }
        // Every key the row holds is one of these.
        let navs: Option<Vec<String>> = navs
            .into_iter()
            .map(|n| n.map(|n| format!("Some({n})")))
            .collect();
        let navs = navs?;
        let values: Option<Vec<String>> = columns
            .iter()
            .map(|column| {
                child
                    .parents
                    .iter()
                    .any(|p| p.columns.contains(column))
                    .then_some(())?;
                let field = child.fields.iter().find(|f| &f.column == column);
                let (val, _) = super::tracker::variant(field.map_or("int", |f| f.cs.as_str()))?;
                Some(format!("crate::conv_db::Val::{val}(None)"))
            })
            .collect();

        let (row, parent) = parent_row?;
        let list = self.filled_list(&parent, &child, range)?;
        let entity = self.class_of(&row, true)?;
        let (ty, out_of_json) = self.navigation(&entity, &list)?;
        (out_of_json && ty == Ty::Vec(Box::new(set.entity.clone()))).then_some(())?;
        // A computed member of the parent may ask the new rows for their
        // columns only: their navigations are not filled.
        let asks = &self
            .file
            .project
            .facts()?
            .writes
            .iter()
            .find(|w| w.class == parent.class && w.context == child.context)?
            .asks;
        (!asks
            .iter()
            .any(|a| a == "*" || child.links.iter().any(|l| &l.property == a)))
        .then_some(())?;
        let Ty::Class(parent_id) = &entity else {
            return None;
        };
        let owner = self.file.project.symbol(parent_id)?;
        let list_field = self
            .file
            .project
            .fields(owner)
            .into_iter()
            .find(|f| f.source == list)?
            .name;
        let local = self.locals.get(&row)?.name.clone();

        let mut literal = Vec::new();
        for field in &fields {
            if let Some((_, value)) = held.iter().find(|h| h.0 == field.name) {
                literal.push(format!("{}: {value}", field.name));
                continue;
            }
            let link = child.links.iter().find(|l| l.property == field.source)?;
            let empty = match field.ty.as_ref()? {
                Ty::Vec(_) if link.many => "Vec::new()",
                Ty::Option(_) if !link.many => "None",
                _ => return None,
            };
            literal.push(format!("{}: {empty}", field.name));
        }
        // Keys that differ in a string are ordered by EF's culture.
        if child.key.iter().any(|k| {
            child
                .fields
                .iter()
                .any(|f| &f.column == k && f.cs == "string")
        }) {
            self.ordinal_proven(&child.context)?;
            self.session.as_mut()?.ordinal = true;
            self.codes.insert("BE-W023");
        }
        for (row, field, from) in patches {
            self.session
                .as_mut()?
                .patches
                .push((row, list_field.clone(), field, from));
        }
        let name = self.rust(&set.entity);
        Some(format!(
            "{pad}for conv_item in {walked}.iter() {{\n{found}{pad}    {context}.tracker().add({model}, vec![{values}], vec![{navs}]);\n{pad}    {local}.{list_field}.push({name} {{ {literal} }});\n{pad}}}\n",
            walked = kept.name,
            values = values?.join(", "),
            navs = navs.join(", "),
            literal = literal.join(", "),
        ))
    }

    /// Every write of this handler stands in one transaction, and nothing sees
    /// the order of its statements (DECISIONS 24).
    pub(super) fn ordinal_proven(&self, context: &str) -> Option<()> {
        self.file
            .project
            .facts()?
            .writes
            .iter()
            .any(|w| w.context == context && w.wrapped)
            .then_some(())?;
        // Run by the mediator, as a request the behaviour does not pass by.
        self.owner
            .bases
            .iter()
            .any(|b| b.starts_with("IRequestHandler<"))
            .then_some(())?;
        let parameters = self.function.child_by_field_name("parameters")?;
        let first = children(parameters).into_iter().next()?;
        let name = text(self.file, first.child_by_field_name("name")?);
        let Ty::Class(id) = &self.locals.get(name)?.ty else {
            return None;
        };
        let request = self.file.project.symbol(id)?;
        (!request.bases.is_empty()
            && request
                .bases
                .iter()
                .all(|b| b == "IRequest" || b.starts_with("IRequest<")))
        .then_some(())
    }
}
