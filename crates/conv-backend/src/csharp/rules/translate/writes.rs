//! Writes of a `DbContext` (row 2920): what EF tracks is written out, statement
//! by statement. Only a body where every tracked object can be followed is
//! taken; anything else gives `None` and the old app serves it.

use crate::csharp::syntax;
use std::collections::BTreeSet;

use tree_sitter::Node;

use super::{Tx, Ty, children, operator, text, walk};
use crate::csharp::data::Dialect;
use crate::csharp::data::query::{self, Field, Table};
use crate::csharp::data::writes::Writes;
use crate::csharp::rules::body;
use crate::csharp::rules::types::{Kind, has};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Made here and not added.
    Made,
    Added,
    Loaded,
    Removed,
}

/// Table, write facts and the class's fields.
type Entity = (Table, Writes, Vec<(String, String, Ty)>);

struct Tracked {
    source: String,
    name: String,
    state: State,
    table: Table,
    writes: Writes,
    /// Properties and Rust fields, as the class has them.
    fields: Vec<(String, String, Ty)>,
    /// Columns the body assigns anywhere.
    assigned: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct Unit {
    tracked: Vec<Tracked>,
    /// The code of the one context, once a write names it.
    context: Option<(String, String)>,
    /// The name of the open transaction.
    transaction: Option<String>,
    saves: u32,
    /// A row read `OrDefault` whose guard has not been passed yet.
    awaited_guard: Option<String>,
}

const UPDATE_FAILED: &str = ".map_err(|_| AppError::internal(\"DbUpdateException\"))?";
const FAILED: &str = ".map_err(|_| AppError::internal(\"DbException\"))?";
const CONCURRENCY: &str = "return Err(AppError::internal(\"DbUpdateConcurrencyException\"));";

/// `await X` as `X`.
fn awaited(node: Node<'_>) -> Option<Node<'_>> {
    (node.kind() == "await_expression")
        .then(|| node.named_child(0))
        .flatten()
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// Whether the function saves: only then are its objects followed.
    pub(in crate::csharp::rules) fn saves(&self) -> bool {
        walk(self.function).into_iter().any(|n| {
            n.kind() == "member_access_expression"
                && n.child_by_field_name("name")
                    .is_some_and(|c| text(self.file, c) == "SaveChangesAsync")
        })
    }

    /// Whether every object the body changes is one the writes follow, so
    /// that no copy of it stands anywhere else.
    pub(in crate::csharp::rules) fn writes_only(&self) -> bool {
        if !self.saves() {
            return false;
        }
        let changed: BTreeSet<&str> = body::changed(self.file, self.function)
            .into_iter()
            .filter(|p| p.kind() != "identifier")
            .map(|p| body::root_name(self.file, p))
            .collect();
        walk(self.function).into_iter().all(|node| {
            if node.kind() != "identifier" || !changed.contains(text(self.file, node)) {
                return true;
            }
            node.parent().is_some_and(|parent| match parent.kind() {
                "variable_declarator" | "return_statement" | "member_access_expression" => true,
                _ if self.tests_null(parent) => true,
                "argument" => parent
                    .parent()
                    .and_then(|list| list.parent())
                    .and_then(|call| self.method_call(call))
                    .is_some_and(|(holder, name, _)| {
                        matches!(name, "Add" | "AddRange" | "Remove")
                            && holder.kind() == "member_access_expression"
                    }),
                _ => false,
            })
        })
    }

    /// `x is null`, `x == null` or `x != null`: the object is only asked about.
    fn tests_null(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "is_pattern_expression" => node
                .child_by_field_name("pattern")
                .is_some_and(|p| text(self.file, p) == "null"),
            "binary_expression" => {
                matches!(operator(self.file, node), "==" | "!=")
                    && node
                        .child_by_field_name("right")
                        .is_some_and(|r| r.kind() == "null_literal")
            }
            _ => false,
        }
    }

    /// Whether a change of `target` is one EF may store and this body does
    /// not write: a stored property of an object that may be tracked, in this
    /// request, by whatever function saves next. The Rust app has a copy per
    /// read, so only an object a save of this body follows may be changed.
    pub(in crate::csharp::rules) fn lost_change(&mut self, target: Node<'t>) -> bool {
        // A new object is not tracked while it is made.
        if self.function.kind() == "constructor_declaration" {
            return false;
        }
        match target.kind() {
            "identifier" => {
                let name = text(self.file, target);
                !self.locals.contains_key(name)
                    && self.stored_property(&self.owner.name.clone(), name)
            }
            "member_access_expression" => {
                let (Some(holder), Some(member)) = (
                    target.child_by_field_name("expression"),
                    target.child_by_field_name("name"),
                ) else {
                    return true;
                };
                let member = text(self.file, member);
                if matches!(holder.kind(), "this_expression" | "this") {
                    return self.stored_property(&self.owner.name.clone(), member);
                }
                let Some((_, ty)) = self.place(holder) else {
                    return true;
                };
                let ty = match ty {
                    Ty::Option(inner) => *inner,
                    other => other,
                };
                let (Ty::Class(id) | Ty::Shared(id)) = ty else {
                    return false;
                };
                let Some(class) = self.file.project.symbol(&id).map(|s| s.name.clone()) else {
                    return true;
                };
                self.stored_property(&class, member) && !self.kept_here(holder, target)
            }
            _ => false,
        }
    }

    /// `x.Items.Add(..)`: the same of a collection navigation.
    pub(in crate::csharp::rules) fn lost_from_list(&mut self, call: Node<'t>) -> bool {
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        let (Some(list), Some(name)) = (
            function.child_by_field_name("expression"),
            function.child_by_field_name("name"),
        ) else {
            return false;
        };
        matches!(
            text(self.file, name),
            "Add"
                | "AddRange"
                | "Clear"
                | "Insert"
                | "InsertRange"
                | "Remove"
                | "RemoveAll"
                | "RemoveAt"
        ) && list.kind() == "member_access_expression"
            && self.lost_change(list)
    }

    /// Whether EF stores `class.property`, in a project that saves.
    pub(super) fn stored_property(&self, class: &str, property: &str) -> bool {
        self.file.project.facts().is_some_and(|facts| {
            facts.saves
                && facts.tables.iter().filter(|t| t.class == class).any(|t| {
                    t.fields.iter().any(|f| f.property == property)
                        || t.links.iter().any(|l| l.property == property)
                })
        })
    }

    /// An object whose change this body stores itself, or that EF never
    /// tracked: made here, read without tracking, or followed and saved by a
    /// later statement that nothing leaves before.
    fn kept_here(&self, holder: Node<'t>, change: Node<'t>) -> bool {
        if holder.kind() != "identifier" {
            return false;
        }
        let source = text(self.file, holder);
        let fresh = walk(self.function).into_iter().any(|n| {
            n.kind() == "variable_declarator"
                && n.child_by_field_name("name")
                    .is_some_and(|c| text(self.file, c) == source)
                && children(n).into_iter().nth(1).is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "object_creation_expression" | "implicit_object_creation_expression"
                    ) || self.made_by_mapper(value)
                        || walk(value).into_iter().any(|n| {
                            n.kind() == "member_access_expression"
                                && n.child_by_field_name("name")
                                    .is_some_and(|c| text(self.file, c) == "AsNoTracking")
                        })
                })
        });
        if fresh {
            return true;
        }
        if !self.unit.tracked.iter().any(|t| t.source == source) {
            return false;
        }
        let nodes = walk(self.function);
        let saved = nodes
            .iter()
            .filter(|n| n.start_byte() > change.end_byte())
            .filter(|n| {
                n.kind() == "member_access_expression"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == "SaveChangesAsync")
            })
            .map(Node::start_byte)
            .min();
        let refusals_end = self.refusals_end();
        saved.is_some_and(|save| {
            !nodes.iter().any(|n| {
                (n.kind() == "return_statement"
                    || !refusals_end && matches!(n.kind(), "throw_statement" | "throw_expression"))
                    && n.start_byte() > change.end_byte()
                    && n.end_byte() < save
            })
        })
    }

    pub(super) fn is_entity(&self, class: &str) -> bool {
        self.file
            .project
            .facts()
            .is_some_and(|f| f.table(class).is_ok())
    }

    /// `H.M(..)` as `(H, M, arguments)`, a token left out.
    pub(super) fn method_call(&self, node: Node<'t>) -> Option<(Node<'t>, &'f str, Vec<Node<'t>>)> {
        (node.kind() == "invocation_expression").then_some(())?;
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let holder = function.child_by_field_name("expression")?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let mut arguments = self.arguments(node)?;
        if arguments.last().is_some_and(|a| self.is_token(*a)) {
            arguments.pop();
        }
        Some((holder, name, arguments))
    }

    /// The code and class of the context a name holds.
    fn context_of(&mut self, holder: Node<'t>) -> Option<(String, String)> {
        let (code, Ty::Shared(id)) = self.named(holder)? else {
            return None;
        };
        self.file.project.is_context(&id).then_some(())?;
        Some((code, self.file.project.symbol(&id)?.name.clone()))
    }

    fn only_context(&mut self, holder: Node<'t>) -> Option<String> {
        let found = self.context_of(holder)?;
        match &self.unit.context {
            Some(known) => (*known == found).then_some(())?,
            None => self.unit.context = Some(found.clone()),
        }
        Some(found.0)
    }

    /// Only a statement of the body itself runs exactly once, in order.
    fn at_top(&self, statement: Node<'t>) -> Option<()> {
        let block = statement.parent()?;
        let owner = block.parent()?;
        (block.kind() == "block" && owner.id() == self.function.id()).then_some(())
    }

    /// Nothing else may reach the context: another method could save or add.
    pub(super) fn alone(&mut self) -> Option<()> {
        for node in walk(self.function) {
            // `(a ?? []).Distinct(..)` of a loop read whole.
            // Nor a helper written out in place (`rows.rs`).
            if node.kind() != "invocation_expression"
                || self.walked_by_a_loop(node)
                || self.rows_call(node)
            {
                continue;
            }
            let function = node.child_by_field_name("function")?;
            (function.kind() == "member_access_expression").then_some(())?;
            let root = body::root_name(self.file, function);
            let name = text(self.file, function.child_by_field_name("name")?);
            let holds_context = self.named_field(root);
            let is_context = holds_context
                .as_ref()
                .is_some_and(|t| matches!(t, Ty::Shared(id) if self.file.project.is_context(id)));
            let tx = matches!(name, "CommitAsync" | "RollbackAsync");
            // A static class: a capital name that is no field and no local.
            let static_class = holds_context.is_none()
                && !self.locals.contains_key(root)
                && root.starts_with(|c: char| c.is_ascii_uppercase());
            let apart = holds_context
                .as_ref()
                .is_some_and(|t| self.cannot_reach(t, name));
            // An extension method on an array made here is as a static call.
            let listed = (self.session.is_some() || self.after_tracked_save(node))
                && function
                    .named_child(0)
                    .is_some_and(|n| n.kind() == "implicit_array_creation_expression");
            let reads = !apart && self.reads_after_save(holds_context.as_ref(), name, node);
            // What it is called on is no field: a list of the body.
            let step = holds_context.is_none() && self.linq_step(name);
            (is_context
                || self.rule_written(holds_context.as_ref(), root)
                || step
                // `string.X(..)` is the language's own type.
                || root == "string" && self.edit_open()
                || tx
                || static_class
                || apart
                || reads
                || listed
                || self.locals.contains_key(root))
            .then_some(())?;
            // The context handed on is out of sight.
            let handed = walk(node.child_by_field_name("arguments")?)
                .into_iter()
                .any(|a| {
                    a.kind() == "identifier"
                        && a.parent().is_some_and(|p| p.kind() == "argument")
                        && self.named_field(text(self.file, a)).is_some_and(
                            |t| matches!(&t, Ty::Shared(id) if self.file.project.is_context(id)),
                        )
                });
            (!handed).then_some(())?;
        }
        Some(())
    }

    /// A call of a tracked session that stands after its save and only reads
    /// through the same context.
    fn reads_after_save(&self, ty: Option<&Ty>, method: &str, call: Node<'t>) -> bool {
        let (Some(ty), Some(holder)) = (ty, self.session_context()) else {
            return false;
        };
        let after = walk(self.function)
            .into_iter()
            .filter(|n| {
                n.kind() == "member_access_expression"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == "SaveChangesAsync")
            })
            .all(|save| save.end_byte() < call.start_byte());
        after && self.reads_only(ty, method, &holder)
    }

    fn named_field(&self, name: &str) -> Option<Ty> {
        (!self.locals.contains_key(name))
            .then(|| self.field(name))
            .flatten()
            .map(|(_, ty)| ty)
    }

    /// Lifts "a date with no kind" from the columns of an object whose dates
    /// are never shown: a body that saves, which neither returns the object
    /// nor reads them.
    pub(super) fn unshown_dates(&self, source: &str, table: &mut Table) {
        let dates: Vec<&str> = table
            .fields
            .iter()
            .filter(|f| f.cs == "DateTime")
            .map(|f| f.property.as_str())
            .collect();
        let shown = walk(self.function).into_iter().any(|n| {
            if n.kind() != "identifier" || text(self.file, n) != source {
                return false;
            }
            let Some(parent) = n.parent() else {
                return true;
            };
            match parent.kind() {
                "return_statement" => true,
                "member_access_expression" => {
                    parent
                        .child_by_field_name("name")
                        .is_some_and(|m| m != n && dates.contains(&text(self.file, m)))
                        && parent.parent().is_none_or(|a| {
                            a.kind() != "assignment_expression"
                                || a.child_by_field_name("left") != Some(parent)
                        })
                }
                _ => false,
            }
        });
        if self.saves() && !shown {
            for field in &mut table.fields {
                let kindless = field
                    .refused
                    .as_ref()
                    .is_some_and(|w| w.ends_with("with no kind"));
                if field.cs == "DateTime" && kindless {
                    field.refused = None;
                }
            }
        }
    }

    /// The table, the write facts and the fields of an entity object.
    fn entity_of(&mut self, source: &str, ty: &Ty) -> Option<Entity> {
        let Ty::Class(id) = ty else { return None };
        let project = &self.file.project;
        let symbol = project.symbol(id)?;
        let facts = project.facts()?;
        let mut table = facts.table(&symbol.name).ok()?.clone();
        self.unshown_dates(source, &mut table);
        let writes = facts
            .writes
            .iter()
            .find(|w| w.class == table.class && w.context == table.context)?
            .clone();
        writes.refused.is_none().then_some(())?;
        let fields: Vec<(String, String, Ty)> = project
            .fields(symbol)
            .iter()
            .filter_map(|f| Some((f.source.clone(), f.name.clone(), f.ty.clone()?)))
            .collect();
        // A column with no property (a shadow key) would be left out.
        for column in &table.fields {
            column.refused.is_none().then_some(())?;
            let (_, _, ty) = fields.iter().find(|f| f.0 == column.property)?;
            variant(column, ty)?;
        }
        Some((table, writes, fields))
    }

    /// The value assigned to a date column: the database takes a proven UTC
    /// time only, and SQLite keeps the text, so any is kept.
    pub(super) fn known_date(&self, value: Node<'t>) -> bool {
        if self.dialect() == Some(Dialect::Sqlite) {
            return true;
        }
        let written = syntax::canonical(value, &self.file.source.text);
        written == "DateTime.UtcNow"
            || (value.kind() == "object_creation_expression"
                && value
                    .child_by_field_name("type")
                    .is_some_and(|t| text(self.file, t) == "DateTime")
                && written.ends_with(",DateTimeKind.Utc)"))
    }

    fn dialect(&self) -> Option<Dialect> {
        Some(self.file.project.facts()?.dialect())
    }

    /// Every use of the object's name is one that is followed. Gives the
    /// columns assigned to.
    fn followed(&self, source: &str, table: &Table, writes: &Writes) -> Option<BTreeSet<String>> {
        let mut assigned = BTreeSet::new();
        for node in walk(self.function) {
            if node.kind() != "identifier" || text(self.file, node) != source {
                continue;
            }
            let parent = node.parent()?;
            match parent.kind() {
                "variable_declarator" | "return_statement" => {}
                _ if self.tests_null(parent) => {}
                "member_access_expression" => {
                    if parent.child_by_field_name("name") == Some(node) {
                        continue;
                    }
                    let member = text(self.file, parent.child_by_field_name("name")?);
                    let column = table.fields.iter().find(|f| f.property == member)?;
                    let above = parent.parent()?;
                    let set = above.kind() == "assignment_expression"
                        && above.child_by_field_name("left") == Some(parent);
                    let stepped = matches!(
                        above.kind(),
                        "postfix_unary_expression" | "prefix_unary_expression"
                    );
                    if set || stepped {
                        (!table.key.contains(&column.column)).then_some(())?;
                        if writes.dates.contains(&column.property) {
                            (set && operator(self.file, above) == "=").then_some(())?;
                            self.known_date(above.child_by_field_name("right")?)
                                .then_some(())?;
                        }
                        assigned.insert(column.property.clone());
                    }
                }
                "argument" => {
                    let call = parent.parent()?.parent()?;
                    // A converted mapper only reads what it is given.
                    if self.file.project.accounts() && self.made_by_mapper(call) {
                        continue;
                    }
                    let (holder, name, arguments) = self.method_call(call)?;
                    ((matches!(name, "Add" | "Remove") && arguments.len() == 1
                        || name == "AddRange"
                        || name == "AddAsync" && self.file.project.accounts())
                        && holder.kind() == "member_access_expression")
                        .then_some(())?;
                }
                _ => return None,
            }
        }
        Some(assigned)
    }

    /// A local just declared from `value`: a new object, or a tracked row.
    pub(super) fn note_local(&mut self, source: &str, ty: &Ty, value: Node<'t>) -> Option<()> {
        let made = matches!(
            value.kind(),
            "object_creation_expression" | "implicit_object_creation_expression"
        );
        let loaded = std::mem::take(&mut self.loaded);
        // A row of the change tracker is not followed here as well.
        if self.graph.is_some() || self.session.is_some() {
            return Some(());
        }
        if loaded && matches!(ty, Ty::Option(inner) if matches!(**inner, Ty::Class(_))) {
            self.unit.awaited_guard = Some(source.to_owned());
            return Some(());
        }
        if !self.saves() || !(made || loaded) || !matches!(ty, Ty::Class(_)) {
            return Some(());
        }
        let Some((table, writes, fields)) = self.entity_of(source, ty) else {
            // A tracked row that cannot be written ends the body; an object
            // that is no entity is no business of the context.
            return (!loaded).then_some(());
        };
        if made {
            self.made_fits(value, &table, &writes)?;
        }
        let assigned = self.followed(source, &table, &writes)?;
        let name = self.locals.get(source)?.name.clone();
        self.unit.tracked.push(Tracked {
            source: source.to_owned(),
            name,
            state: if made { State::Made } else { State::Loaded },
            table,
            writes,
            fields,
            assigned,
        });
        Some(())
    }

    /// The guard of an `OrDefault` row is passed: the row is there.
    pub(in crate::csharp::rules) fn guard_passed(
        &mut self,
        source: &str,
        ty: &Ty,
        at: Node<'t>,
        indent: usize,
    ) -> Option<String> {
        if self.unit.awaited_guard.as_deref() != Some(source) {
            return Some(String::new());
        }
        self.unit.awaited_guard = None;
        self.loaded = true;
        self.note_local(source, ty, at)?;
        Some(self.loaded_copy(source, indent))
    }

    /// The local the one row of a read goes into, when it is there afterwards:
    /// `First`/`Single`, or `OrDefault` with `?? throw` or a throw on null as
    /// the next statement.
    pub(super) fn row_read(&self, call: Node<'t>, or_default: bool) -> Option<Node<'t>> {
        let mut up = call.parent()?;
        let or_throw = |n: Node<'t>| {
            n.kind() == "binary_expression"
                && operator(self.file, n) == "??"
                && n.child_by_field_name("right")
                    .is_some_and(|r| r.kind() == "throw_expression")
        };
        // `await a ?? throw`, parsed either way round.
        let thrown = if or_throw(up) {
            up = up.parent()?;
            (up.kind() == "await_expression").then_some(())?;
            up = up.parent()?;
            true
        } else {
            (up.kind() == "await_expression").then_some(())?;
            up = up.parent()?;
            let wrapped = or_throw(up);
            if wrapped {
                up = up.parent()?;
            }
            wrapped
        };
        (up.kind() == "variable_declarator").then_some(())?;
        let name = up.child_by_field_name("name")?;
        if !or_default || thrown {
            return Some(name);
        }
        let statement = up.parent()?.parent()?;
        let guard = statement.next_named_sibling()?;
        (guard.kind() == "if_statement" && guard.child_by_field_name("alternative").is_none())
            .then_some(())?;
        let tested = syntax::canonical(
            guard.child_by_field_name("condition")?,
            &self.file.source.text,
        );
        let row = text(self.file, name);
        (tested == format!("{row} is null") || tested == format!("{row}==null")).then_some(())?;
        let mut leaves = guard.child_by_field_name("consequence")?;
        if leaves.kind() == "block" {
            (leaves.named_child_count() == 1).then_some(())?;
            leaves = leaves.named_child(0)?;
        }
        (leaves.kind() == "throw_statement").then_some(name)
    }

    /// `a ?? throw e` as `(a, e, awaited)`. The grammar reads
    /// `await a ?? throw e` as an await around the whole, where C# awaits `a`.
    pub(in crate::csharp::rules) fn or_thrown(
        &self,
        value: Node<'t>,
    ) -> Option<(Node<'t>, Node<'t>, bool)> {
        let (both, waited) = match awaited(value) {
            Some(inner) => (inner, true),
            None => (value, false),
        };
        (both.kind() == "binary_expression" && operator(self.file, both) == "??").then_some(())?;
        let right = both.child_by_field_name("right")?;
        (right.kind() == "throw_expression").then_some(())?;
        // Only a read's own value: a place would be moved out of.
        let left = both.child_by_field_name("left")?;
        let error = right.named_child(0)?;
        // Or a row asked of a list of the change tracker's graph.
        let listed = self.graph.is_some() && left.kind() == "invocation_expression";
        (waited || listed || left.kind() == "await_expression").then_some((left, error, waited))
    }

    /// The initializer sets columns only, leaves the numbered key to the
    /// database and gives every date a value that can be stored.
    fn made_fits(&self, value: Node<'t>, table: &Table, writes: &Writes) -> Option<()> {
        let mut set = Vec::new();
        if let Some(list) = value.child_by_field_name("initializer") {
            for entry in children(list) {
                (entry.kind() == "assignment_expression").then_some(())?;
                let left = text(self.file, entry.child_by_field_name("left")?);
                let column = table.fields.iter().find(|f| f.property == left)?;
                (writes.identity.as_deref() != Some(column.column.as_str())).then_some(())?;
                if writes.dates.contains(&column.property) {
                    self.known_date(entry.child_by_field_name("right")?)
                        .then_some(())?;
                }
                set.push(left.to_owned());
            }
        }
        // `default(DateTime)` is a time of no kind, and not the Rust default.
        table
            .fields
            .iter()
            .filter(|f| writes.dates.contains(&f.property) && !f.nullable)
            .all(|f| set.contains(&f.property))
            .then_some(())
    }

    /// `context.Set.Add(x)`, `context.Set.Remove(x)`.
    fn add_or_remove(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let (set, name, arguments) = self.method_call(node)?;
        self.only_context(set.child_by_field_name("expression")?)?;
        // `AddRange(a, b)` of named objects is `Add` of each, in order.
        if name == "AddRange" {
            for argument in &arguments {
                (argument.kind() == "identifier").then_some(())?;
                self.add_one(set, "Add", *argument, indent)?;
            }
            return (!arguments.is_empty()).then(String::new);
        }
        let [argument] = arguments.as_slice() else {
            return None;
        };
        self.add_one(set, name, *argument, indent)
    }

    fn add_one(
        &mut self,
        set: Node<'t>,
        name: &str,
        argument: Node<'t>,
        indent: usize,
    ) -> Option<String> {
        let holder = set.child_by_field_name("expression")?;
        let written = text(self.file, set.child_by_field_name("name")?);
        let (_, class) = self.context_of(holder)?;
        let mut lines = String::new();
        let mut source = text(self.file, argument).to_owned();
        // `Add(new T { .. })`: the object has no name, and nothing reads it.
        if matches!(
            argument.kind(),
            "object_creation_expression" | "implicit_object_creation_expression"
        ) {
            (name == "Add").then_some(())?;
            let (code, ty) = self.expr(argument, None)?;
            let (table, writes, fields) = self.entity_of("", &ty)?;
            self.made_fits(argument, &table, &writes)?;
            source = format!("conv_new_{}", argument.start_byte());
            lines = format!("{}let mut {source} = {code};\n", " ".repeat(indent));
            self.unit.tracked.push(Tracked {
                source: source.clone(),
                name: source.clone(),
                state: State::Made,
                table,
                writes,
                fields,
                assigned: BTreeSet::new(),
            });
        }
        let at = self.unit.tracked.iter().position(|t| t.source == source)?;
        let Some((_, Ty::Shared(id))) = self.named(holder) else {
            return None;
        };
        let element = self
            .file
            .project
            .members(&id)
            .iter()
            .find(|m| m.name == written)?
            .type_name
            .clone()?;
        let entry = &self.unit.tracked[at];
        let element = element.strip_prefix("DbSet<")?.strip_suffix('>')?;
        (element.rsplit('.').next() == Some(entry.table.class.as_str())
            && entry.table.context == class)
            .then_some(())?;
        let mut entry = self.unit.tracked.remove(at);
        let key_is_given = entry.writes.identity.is_none();
        for other in &self.unit.tracked {
            if other.state == State::Made {
                continue;
            }
            let same = other.table.class == entry.table.class;
            match name {
                // EF's identity map: two objects of one key, or a key removed
                // and added again, are not two statements.
                "Add" => {
                    (!(same && (key_is_given || other.state == State::Removed))).then_some(())?;
                    (!(other.state == State::Removed
                        && entry.writes.parents.contains(&other.table.class)))
                    .then_some(())?;
                }
                // EF also deletes or unlinks what it tracks below the row.
                _ => {
                    (!(same && other.state == State::Added)).then_some(())?;
                    (!other.writes.parents.contains(&entry.table.class)).then_some(())?;
                }
            }
        }
        entry.state = match (name, entry.state) {
            ("Add", State::Made) => State::Added,
            ("Remove", State::Loaded) => State::Removed,
            _ => return None,
        };
        self.unit.tracked.push(entry);
        Some(lines)
    }

    /// A statement that writes, or `None` in the outer `Option` if it is none.
    pub(super) fn write_statement(
        &mut self,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        if !self.saves() {
            return None;
        }
        let (declared, value) = match node.kind() {
            "return_statement" => return self.return_saved(node, indent),
            "expression_statement" => (None, node.named_child(0)?),
            "local_declaration_statement" => {
                let declaration = children(node)
                    .into_iter()
                    .find(|c| c.kind() == "variable_declaration")?;
                let mut declarators = children(declaration)
                    .into_iter()
                    .filter(|c| c.kind() == "variable_declarator");
                let (first, None) = (declarators.next()?, declarators.next()) else {
                    return None;
                };
                let name = text(self.file, first.child_by_field_name("name")?);
                (Some(name), children(first).into_iter().nth(1)?)
            }
            _ => return None,
        };
        if value.kind() == "invocation_expression" {
            let (set, name, _) = self.method_call(value)?;
            if !(matches!(name, "Add" | "AddRange" | "Remove")
                && set.kind() == "member_access_expression")
            {
                return None;
            }
            let holder = set.child_by_field_name("expression")?;
            self.context_of(holder)?;
            return Some(
                self.at_top(node)
                    .and_then(|()| self.add_or_remove(value, indent)),
            );
        }
        let (holder, name, arguments) = self.method_call(awaited(value)?)?;
        if declared.is_none()
            && let Some(line) = self.static_task(holder, name, &arguments, indent)
        {
            return Some(Some(line));
        }
        match name {
            "SaveChangesAsync" => Some(
                (arguments.is_empty())
                    .then_some(())
                    .and_then(|()| self.at_top(node).or_else(|| self.last_branch(node, holder)))
                    .and_then(|()| self.save(holder, declared, indent)),
            ),
            "AddAsync" if declared.is_none() && self.file.project.accounts() => {
                let row = self.added_alone(&arguments)?;
                Some(
                    self.at_top(node)
                        .and_then(|()| self.add_one(holder, "Add", row, indent)),
                )
            }
            "BeginTransactionAsync" => Some(self.begin(node, holder, declared, &arguments, indent)),
            "CommitAsync" | "RollbackAsync"
                if self.unit.transaction.as_deref() == Some(text(self.file, holder)) =>
            {
                Some(self.end(node, name, indent))
            }
            _ => None,
        }
    }

    fn returns_task(&self, member: &conv_core::model::Symbol) -> bool {
        self.file.node(member).is_some_and(|n| {
            n.child_by_field_name("returns")
                .or_else(|| n.child_by_field_name("type"))
                .is_some_and(|t| text(self.file, t) == "Task")
        })
    }

    /// `new DateTime(2001, 3, 4[, 5, 6, 7][, DateTimeKind.Utc])` given to a
    /// column that `made_fits` accepts: the numbers only.
    pub(super) fn date_written(&self, node: Node<'t>) -> Option<String> {
        (node.kind() == "object_creation_expression"
            && text(self.file, node.child_by_field_name("type")?) == "DateTime")
            .then_some(())?;
        let mut arguments = self.arguments(node)?;
        if arguments
            .last()
            .is_some_and(|a| text(self.file, *a) == "DateTimeKind.Utc")
        {
            arguments.pop();
        }
        let numbers: Vec<u32> = arguments
            .iter()
            .map(|a| text(self.file, *a).parse().ok())
            .collect::<Option<_>>()?;
        let [year, month, day, rest @ ..] = numbers.as_slice() else {
            return None;
        };
        let (hour, minute, second) = match rest {
            [] => (0, 0, 0),
            [h, m, s] => (*h, *m, *s),
            _ => return None,
        };
        // Days past the 28th are left to a person: not every month has them.
        ((1..=9999).contains(year)
            && (1..=12).contains(month)
            && (1..=28).contains(day)
            && hour < 24
            && minute < 60
            && second < 60)
            .then(|| {
                format!(
                    "chrono::NaiveDate::from_ymd_opt({year}, {month}, {day}).and_then(|d| d.and_hms_opt({hour}, {minute}, {second})).map(|d| d.and_utc()).ok_or_else(|| AppError::internal(\"ArgumentOutOfRangeException\"))?"
                )
            })
    }

    /// `await T.M("..")`: a static method of another class of the project that
    /// is given text only, so it reaches nothing this body tracks.
    fn static_task(
        &mut self,
        holder: Node<'t>,
        method: &str,
        arguments: &[Node<'t>],
        indent: usize,
    ) -> Option<String> {
        let written = text(self.file, holder);
        (holder.kind() == "identifier"
            && !self.locals.contains_key(written)
            && self.field(written).is_none())
        .then_some(())?;
        let class = self.file.project.find(written, Some(self.owner))?;
        let ty = Ty::Class(class.id.clone());
        let mut found = self
            .file
            .project
            .members(&class.id)
            .iter()
            .filter(|m| m.name == method);
        let member = *found.next()?;
        (found.next().is_none()
            && has(class, "static")
            && has(member, "static")
            && self.returns_task(member)
            && member.params.len() == arguments.len()
            && member.params.iter().all(|p| p.type_name == "string"))
        .then_some(())?;
        let mut values = Vec::new();
        for argument in arguments {
            values.push(self.typed(*argument, &Ty::Str)?);
        }
        let pad = " ".repeat(indent);
        Some(format!(
            "{pad}{}::{}({}).await?;\n",
            self.rust(&ty),
            crate::rustgen::ident(method),
            values.join(", ")
        ))
    }

    /// `return await context.SaveChangesAsync();`
    fn return_saved(&mut self, node: Node<'t>, indent: usize) -> Option<Option<String>> {
        let (holder, name, arguments) = self.method_call(awaited(node.named_child(0)?)?)?;
        (name == "SaveChangesAsync").then_some(())?;
        let done = (arguments.is_empty() && self.ret == Ty::Int("i32"))
            .then_some(())
            .and_then(|()| self.at_top(node))
            .and_then(|()| self.save(holder, None, indent))
            .map(|lines| {
                let total = format!("conv_saved_{}", self.unit.saves);
                let pad = " ".repeat(indent);
                lines.replace(
                    &format!("{pad}let _ = {total};\n"),
                    &format!("{pad}return Ok({total});\n"),
                )
            });
        Some(done)
    }

    fn begin(
        &mut self,
        node: Node<'t>,
        holder: Node<'t>,
        declared: Option<&str>,
        arguments: &[Node<'t>],
        indent: usize,
    ) -> Option<String> {
        self.at_top(node)?;
        let name = declared?;
        (holder.kind() == "member_access_expression"
            && text(self.file, holder.child_by_field_name("name")?) == "Database"
            && (text(self.file, node).starts_with("await using ")
                || text(self.file, node).starts_with("using "))
            && self.unit.transaction.is_none())
        .then_some(())?;
        let context = self.only_context(holder.child_by_field_name("expression")?)?;
        let asked = match arguments {
            [] => "",
            [level] => text(self.file, *level).trim_start_matches("System.Data."),
            _ => return None,
        };
        let serializable = match asked {
            // Microsoft.Data.Sqlite begins every transaction as serializable.
            "IsolationLevel.Serializable" => true,
            "" | "IsolationLevel.ReadCommitted" => self.dialect() == Some(Dialect::Sqlite),
            _ => return None,
        };
        self.ends(node, name)?;
        self.unit.transaction = Some(name.to_owned());
        let pad = " ".repeat(indent);
        Some(format!(
            "{pad}{context}.begin({serializable}).await{FAILED};\n"
        ))
    }

    /// Every way out after the transaction begins has ended it, or is a throw.
    fn ends(&self, begin: Node<'t>, name: &str) -> Option<()> {
        let body = begin.parent()?;
        let later: Vec<Node<'t>> = children(body)
            .into_iter()
            .filter(|s| s.start_byte() >= begin.end_byte())
            .collect();
        let ended = later
            .iter()
            .find(|s| {
                s.named_child(0).and_then(awaited).is_some_and(|call| {
                    self.method_call(call).is_some_and(|(holder, method, _)| {
                        text(self.file, holder) == name
                            && matches!(method, "CommitAsync" | "RollbackAsync")
                    })
                })
            })
            .map(Node::start_byte);
        let leaves = walk(body).into_iter().any(|n| {
            n.kind() == "return_statement"
                && n.start_byte() >= begin.end_byte()
                && ended.is_none_or(|end| n.start_byte() < end)
        });
        let throws = later.last().is_some_and(|s| s.kind() == "throw_statement");
        (!leaves && (ended.is_some() || throws)).then_some(())
    }

    fn end(&mut self, node: Node<'t>, name: &str, indent: usize) -> Option<String> {
        self.at_top(node)?;
        let (context, _) = self.unit.context.clone()?;
        let how = if name == "CommitAsync" {
            "commit"
        } else {
            "rollback"
        };
        let pad = " ".repeat(indent);
        Some(format!("{pad}{context}.{how}().await{FAILED};\n"))
    }

    /// The statements of one `SaveChanges`, parents before children.
    fn save(&mut self, holder: Node<'t>, declared: Option<&str>, indent: usize) -> Option<String> {
        self.alone()?;
        // A row read and not followed may be one EF would act on.
        self.unit.awaited_guard.is_none().then_some(())?;
        let context = self.only_context(holder)?;
        let dialect = self.dialect()?;
        // A body that tracks nothing and changes nothing saves what was
        // changed somewhere else (a unit of work): not followed here.
        let own_change = body::changed(self.file, self.function)
            .iter()
            .any(|p| p.kind() != "identifier");
        (!self.unit.tracked.is_empty() || self.unit.saves > 0 || own_change).then_some(())?;
        let order = order(&self.unit.tracked)?;
        let hook = self.save_failed(dialect)?;
        self.unit.saves += 1;
        let pad = " ".repeat(indent);
        let number = self.unit.saves;
        let mut body = String::new();
        for at in order {
            let entry = &self.unit.tracked[at];
            body.push_str(&match entry.state {
                State::Added => insert(dialect, entry, &context, indent + 4)?,
                State::Removed => delete(dialect, entry, &context, indent + 4)?,
                _ => update(dialect, entry, &context, indent + 4)?,
            });
        }
        if let Some(hook) = hook.filter(|_| !body.is_empty()) {
            body = body.replace(UPDATE_FAILED, ".map_err(conv_failed)?");
            body.insert_str(0, &hook);
        }
        let total = format!("conv_saved_{number}");
        let mut out = if body.is_empty() {
            format!("{pad}let {total}: i32 = 0;\n")
        } else {
            format!(
                "{pad}let {total}: i32 = {{\n{pad}    let conv_began = {context}.begin_save().await{FAILED};\n{pad}    let mut conv_count = 0;\n{body}{pad}    if conv_began {{\n{pad}        {context}.commit().await{UPDATE_FAILED};\n{pad}    }}\n{pad}    conv_count\n{pad}}};\n"
            )
        };
        if let Some(name) = declared {
            let rust = crate::rustgen::ident(name);
            out.push_str(&format!("{pad}let mut {rust}: i32 = {total};\n"));
            self.declare(name, rust, Ty::Int("i32"), true);
        } else {
            out.push_str(&format!("{pad}let _ = {total};\n"));
        }
        // What is stored now is what the next save compares with.
        self.unit.tracked.retain(|t| t.state != State::Removed);
        for entry in &mut self.unit.tracked {
            if entry.state == State::Added {
                entry.state = State::Loaded;
            }
            if entry.state == State::Loaded && !entry.assigned.is_empty() {
                out.push_str(&snapshot(&entry.name, &pad));
            }
        }
        Some(out)
    }

    /// What the context's own override makes of a failed statement, as a
    /// closure. PostgreSQL's error is none of those it looks at.
    fn save_failed(&mut self, dialect: Dialect) -> Option<Option<String>> {
        let (_, class) = self.unit.context.clone()?;
        self.save_failed_of(&class, dialect)
    }

    pub(super) fn save_failed_of(
        &mut self,
        class: &str,
        dialect: Dialect,
    ) -> Option<Option<String>> {
        let facts = self.file.project.facts()?;
        let Some(hook) = facts
            .writes
            .iter()
            .find(|w| w.context == class)
            .and_then(|w| w.conflict.clone())
        else {
            return Some(None);
        };
        if dialect == Dialect::Postgres {
            return Some(None);
        }
        let exception = self.file.project.find(&hook.exception, Some(self.owner))?;
        (self.file.project.kind(exception) == Kind::Exception).then_some(())?;
        let ty = Ty::Class(exception.id.clone());
        let status = body::status_of(&format!("HttpStatusCode.{}", hook.status))?;
        let tests: Vec<String> = hook
            .prefixes
            .iter()
            .map(|p| format!("conv_detail.contains(&format!(\"{p}{{conv_name}}\"))"))
            .collect();
        Some(Some(format!(
            "let conv_failed = |conv_error: crate::conv_db::DbError| {{\n    let crate::conv_db::DbError::Unique(conv_detail) = &conv_error else {{\n        return AppError::internal(\"DbUpdateException\");\n    }};\n    match {:?}.into_iter().find(|conv_name| {}) {{\n        Some(conv_field) => {}::new(axum::http::StatusCode::{status}, conv_field.to_lowercase(), {:?}.to_owned()),\n        None => AppError::internal(\"DbUpdateException\"),\n    }}\n}};\n",
            hook.fields,
            tests.join(" || "),
            self.rust(&ty),
            hook.message,
        )))
    }

    /// The copy a tracked row is compared with, made right after it is read.
    pub(super) fn loaded_copy(&self, source: &str, indent: usize) -> String {
        self.unit
            .tracked
            .iter()
            .find(|t| t.source == source && t.state == State::Loaded && !t.assigned.is_empty())
            .map_or_else(String::new, |t| snapshot(&t.name, &" ".repeat(indent)))
    }
}

fn snapshot(name: &str, pad: &str) -> String {
    let bare = name.trim_start_matches("r#");
    format!("{pad}let conv_was_{bare} = {name}.clone();\n")
}

/// The `Val` variant of a column held in a field of type `ty`.
pub(super) fn variant(column: &Field, ty: &Ty) -> Option<&'static str> {
    let plain = match ty {
        Ty::Option(inner) => inner,
        other => other,
    };
    match (column.cs.as_str(), plain) {
        ("int", Ty::Int("i32")) => Some("Int"),
        ("long", Ty::Int("i64")) => Some("Long"),
        ("bool", Ty::Bool) => Some("Bool"),
        ("string", Ty::Str) => Some("Text"),
        ("double", Ty::Float("f64")) => Some("Double"),
        ("decimal", Ty::Decimal) => Some("Dec"),
        ("DateTime", Ty::DateTime) => Some("Utc"),
        ("Guid", Ty::Guid) => Some("Guid"),
        ("byte[]", Ty::Vec(item)) if **item == Ty::Int("u8") => Some("Blob"),
        _ => None,
    }
}

fn field_of<'e>(entry: &'e Tracked, column: &Field) -> Option<(&'e str, &'e Ty)> {
    entry
        .fields
        .iter()
        .find(|f| f.0 == column.property)
        .map(|f| (f.1.as_str(), &f.2))
}

fn value(entry: &Tracked, column: &Field) -> Option<String> {
    let (field, ty) = field_of(entry, column)?;
    let val = variant(column, ty)?;
    let optional = matches!(ty, Ty::Option(_));
    let copy = if ty.is_copy() { "" } else { ".clone()" };
    let read = format!("{}.{field}{copy}", entry.name);
    Some(if optional {
        format!("crate::conv_db::Val::{val}({read})")
    } else {
        format!("crate::conv_db::Val::{val}(Some({read}))")
    })
}

fn kind(column: &Field) -> &'static str {
    if column.varchar { "Varchar" } else { "Plain" }
}

fn param(dialect: Dialect, n: usize, column: &Field) -> String {
    match dialect {
        Dialect::Sqlite => "?".to_owned(),
        Dialect::Postgres => format!("${n}"),
        Dialect::SqlServer if column.varchar => format!("CAST(@P{n} AS varchar(8000))"),
        Dialect::SqlServer => format!("@P{n}"),
    }
}

/// `WHERE` over the key, its parameters after `before` others.
fn keyed(dialect: Dialect, entry: &Tracked, before: usize) -> Option<(String, Vec<String>)> {
    let mut conditions = Vec::new();
    let mut values = Vec::new();
    for (at, key) in entry.table.key.iter().enumerate() {
        let column = entry.table.fields.iter().find(|f| f.column == *key)?;
        conditions.push(format!(
            "{} = {}",
            query::quoted(dialect, key),
            param(dialect, before + at + 1, column)
        ));
        values.push(value(entry, column)?);
    }
    (!conditions.is_empty()).then(|| (conditions.join(" AND "), values))
}

fn insert(dialect: Dialect, entry: &Tracked, context: &str, indent: usize) -> Option<String> {
    let pad = " ".repeat(indent);
    let identity = entry.writes.identity.as_deref();
    let mut columns = Vec::new();
    let mut params = Vec::new();
    let mut values = Vec::new();
    for column in &entry.table.fields {
        if identity == Some(column.column.as_str()) {
            continue;
        }
        columns.push(query::quoted(dialect, &column.column));
        params.push(param(dialect, columns.len(), column));
        values.push(value(entry, column)?);
    }
    let table = query::from_table(dialect, &entry.table);
    let back = identity.map(|c| query::quoted(dialect, c));
    let mut sql = format!("INSERT INTO {table}");
    if !columns.is_empty() {
        sql.push_str(&format!(" ({})", columns.join(", ")));
    }
    if let (Dialect::SqlServer, Some(back)) = (dialect, &back) {
        sql.push_str(&format!(" OUTPUT INSERTED.{back}"));
    }
    if columns.is_empty() {
        sql.push_str(" DEFAULT VALUES");
    } else {
        sql.push_str(&format!(" VALUES ({})", params.join(", ")));
    }
    if let (false, Some(back)) = (dialect == Dialect::SqlServer, &back) {
        sql.push_str(&format!(" RETURNING {back}"));
    }
    let values = values.join(", ");
    let run = match identity {
        Some(key) => {
            let column = entry.table.fields.iter().find(|f| f.column == key)?;
            let (field, ty) = field_of(entry, column)?;
            let reader = match ty {
                Ty::Int("i32") => "int",
                Ty::Int("i64") => "long",
                _ => return None,
            };
            format!(
                "{pad}let conv_rows = {context}.fetch({sql:?}, &[{values}]).await{UPDATE_FAILED};\n{pad}let conv_row = conv_rows.first().ok_or_else(|| AppError::internal(\"DbUpdateException\"))?;\n{pad}{}.{field} = crate::conv_db::required(conv_row.{reader}(0){FAILED}, 0){FAILED};\n",
                entry.name
            )
        }
        None => format!(
            "{pad}if {context}.execute({sql:?}, &[{values}]).await{UPDATE_FAILED} != 1 {{\n{pad}    {CONCURRENCY}\n{pad}}}\n"
        ),
    };
    Some(format!("{run}{pad}conv_count += 1;\n"))
}

/// As EF writes an update and a delete on SQL Server, which refuses it on a
/// table with a trigger the model does not name: the old app fails there too.
fn one_row(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::SqlServer => " OUTPUT 1",
        _ => "",
    }
}

fn delete(dialect: Dialect, entry: &Tracked, context: &str, indent: usize) -> Option<String> {
    let pad = " ".repeat(indent);
    let (conditions, values) = keyed(dialect, entry, 0)?;
    let sql = format!(
        "DELETE FROM {}{} WHERE {conditions}",
        query::from_table(dialect, &entry.table),
        one_row(dialect)
    );
    Some(format!(
        "{pad}if {context}.execute({sql:?}, &[{}]).await{UPDATE_FAILED} != 1 {{\n{pad}    {CONCURRENCY}\n{pad}}}\n{pad}conv_count += 1;\n",
        values.join(", ")
    ))
}

/// Only the columns that differ from what was read; none, no statement.
fn update(dialect: Dialect, entry: &Tracked, context: &str, indent: usize) -> Option<String> {
    if entry.assigned.is_empty() {
        return Some(String::new());
    }
    let pad = " ".repeat(indent);
    let was = format!("conv_was_{}", entry.name.trim_start_matches("r#"));
    let mut tests = String::new();
    for column in &entry.table.fields {
        if !entry.assigned.contains(&column.property) {
            continue;
        }
        let (field, ty) = field_of(entry, column)?;
        let now = format!("{}.{field}", entry.name);
        let before = format!("{was}.{field}");
        // `double.Equals`: NaN is NaN.
        let test = match ty {
            Ty::Float(_) => format!("{now}.to_bits() != {before}.to_bits()"),
            Ty::Option(inner) if matches!(**inner, Ty::Float(_)) => {
                format!("{now}.map(f64::to_bits) != {before}.map(f64::to_bits)")
            }
            _ => format!("{now} != {before}"),
        };
        let name = format!("{} = ", query::quoted(dialect, &column.column));
        tests.push_str(&format!(
            "{pad}    if {test} {{\n{pad}        conv_set.push(({name:?}, crate::conv_db::Kind::{}));\n{pad}        conv_values.push({});\n{pad}    }}\n",
            kind(column),
            value(entry, column)?
        ));
    }
    let mut keys = String::new();
    for (at, key) in entry.table.key.iter().enumerate() {
        let column = entry.table.fields.iter().find(|f| f.column == *key)?;
        let name = format!(
            "{}{} = ",
            match (at, dialect) {
                (0, Dialect::SqlServer) => " OUTPUT 1 WHERE ",
                (0, _) => " WHERE ",
                _ => " AND ",
            },
            query::quoted(dialect, key)
        );
        keys.push_str(&format!(
            "{pad}        conv_values.push({});\n{pad}        conv_sql.push_str({name:?});\n{pad}        conv_sql.push_str(&crate::conv_db::param(conv_values.len(), crate::conv_db::Kind::{}));\n",
            value(entry, column)?,
            kind(column)
        ));
    }
    let start = format!("UPDATE {} SET ", query::from_table(dialect, &entry.table));
    Some(format!(
        "{pad}{{\n{pad}    let mut conv_set: Vec<(&str, crate::conv_db::Kind)> = Vec::new();\n{pad}    let mut conv_values: Vec<crate::conv_db::Val> = Vec::new();\n{tests}{pad}    if !conv_set.is_empty() {{\n{pad}        let mut conv_sql = String::from({start:?});\n{pad}        for (conv_at, (conv_name, conv_kind)) in conv_set.iter().enumerate() {{\n{pad}            if conv_at > 0 {{\n{pad}                conv_sql.push_str(\", \");\n{pad}            }}\n{pad}            conv_sql.push_str(conv_name);\n{pad}            conv_sql.push_str(&crate::conv_db::param(conv_at + 1, *conv_kind));\n{pad}        }}\n{keys}{pad}        if {context}.execute(&conv_sql, &conv_values).await{UPDATE_FAILED} != 1 {{\n{pad}            {CONCURRENCY}\n{pad}        }}\n{pad}        conv_count += 1;\n{pad}    }}\n{pad}}}\n"
    ))
}

/// EF's order of the statements: what a foreign key needs first, else by
/// table, then removed, changed and added, then the order of adding.
fn order(tracked: &[Tracked]) -> Option<Vec<usize>> {
    let rank = |t: &Tracked| match t.state {
        State::Removed => 0,
        State::Loaded => 1,
        _ => 2,
    };
    let before = |a: &Tracked, b: &Tracked| match (a.state, b.state) {
        (State::Added, State::Added | State::Loaded) => b.writes.parents.contains(&a.table.class),
        (State::Removed | State::Loaded, State::Removed) => {
            a.writes.parents.contains(&b.table.class)
        }
        _ => false,
    };
    let mut left: Vec<usize> = (0..tracked.len())
        .filter(|at| tracked[*at].state != State::Made)
        .collect();
    let mut sorted = Vec::new();
    while !left.is_empty() {
        let next = *left
            .iter()
            .filter(|&&b| {
                !left
                    .iter()
                    .any(|&a| a != b && before(&tracked[a], &tracked[b]))
            })
            .min_by_key(|&&at| {
                let t = &tracked[at];
                (t.table.name.clone(), rank(t), at)
            })?;
        left.retain(|&at| at != next);
        sorted.push(next);
    }
    Some(sorted)
}

#[cfg(test)]
#[path = "writes_tests.rs"]
mod tests;
