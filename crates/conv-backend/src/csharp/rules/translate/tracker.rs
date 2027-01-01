//! Removes through the change tracker of `conv_db` (row 2920, slice 1 of
//! `docs/plan/SAVING-DESIGN.md`): one tracked query with `Include`, `Remove` of
//! rows it gave, one `SaveChangesAsync`, and nothing after it but the answer.
//! Everything else gives `None`; the old writes stay with what they take.

use std::collections::BTreeSet;

use tree_sitter::Node;

use conv_core::model::SymbolId;

use super::loops::Looped;
use super::queries::Included;
use super::rows::{Loaded, Rows};
use super::{Tx, Ty, children, operator, text, walk};
use crate::csharp::data::query::{self, Table};

/// What a service a saving body calls may be given.
const HELD: &[&str] = &["IHttpContextAccessor"];

/// One entity of the graph the query gave.
#[derive(Clone)]
pub(super) struct Entity {
    pub(super) class: Ty,
    /// The `&Model` of `conv_db`.
    pub(super) model: String,
    /// (Rust field, `Val` variant) of each key column.
    pub(super) key: Vec<(String, &'static str, bool)>,
}

/// The graph one query read into the tracker.
#[derive(Clone)]
pub(super) struct Graph {
    /// The context as the source names it, and its code.
    pub(super) holder: String,
    pub(super) context: String,
    /// The local the query is read into.
    pub(super) root: String,
    pub(super) entities: Vec<Entity>,
    /// The table and model of the root, where its columns are assigned.
    pub(super) assigned: Option<(Table, Vec<String>, String)>,
    /// The table names of the query, and the context class they are of.
    pub(super) tables: BTreeSet<String>,
    pub(super) of_context: String,
    /// Rows that differ in a string key are added: DECISIONS 24.
    pub(super) ordinal: bool,
    /// (class, class it points to, cascade) for the loaded rows.
    pub(super) held: Vec<(Ty, Ty, bool)>,
    /// The collections of the root the query filled.
    pub(super) loaded: Vec<Loaded>,
    /// The lists of rows of them the body made (`rows.rs`).
    pub(super) rows: Vec<Rows>,
}

pub(super) fn variant(cs: &str) -> Option<(&'static str, &'static str)> {
    match cs {
        "int" => Some(("Int", "int")),
        "long" => Some(("Long", "long")),
        "string" => Some(("Text", "text")),
        "Guid" => Some(("Guid", "guid")),
        _ => None,
    }
}

pub(super) fn plain(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Class(id) | Ty::Shared(id) => Some(Ty::Class(id.clone())),
        _ => None,
    }
}

pub(super) fn name_of(dialect: crate::csharp::data::Dialect, table: &Table) -> String {
    match &table.schema {
        Some(schema) => format!(
            "{}.{}",
            query::quoted(dialect, schema),
            query::quoted(dialect, &table.name)
        ),
        None => query::quoted(dialect, &table.name),
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// Whether a service called in a saving body cannot reach the context:
    /// the registered class of the type is one `data/writes.rs::apart` read,
    /// and all it is given is named in `HELD`.
    pub(super) fn cannot_reach(&self, ty: &Ty, method: &str) -> bool {
        let (Ty::Class(id) | Ty::Shared(id)) = ty else {
            return false;
        };
        let project = &self.file.project;
        let id = project.wired().get(id).map_or(id, |(made, _)| made);
        let Some(class) = project.symbol(id) else {
            return false;
        };
        let held = |written: &str| {
            let written = written.trim_end_matches('?');
            HELD.contains(&written.rsplit('.').next().unwrap_or(written))
        };
        project
            .facts()
            .is_some_and(|f| f.apart.contains(&class.name))
            && project.members(id).iter().any(|m| m.name == method)
            && class.params.iter().all(|p| held(&p.type_name))
            && project.members(id).iter().all(|m| match m.kind {
                conv_core::model::SymbolKind::Constructor => {
                    m.params.iter().all(|p| held(&p.type_name))
                }
                conv_core::model::SymbolKind::Field | conv_core::model::SymbolKind::Property => {
                    m.type_name.as_deref().is_some_and(held)
                }
                _ => true,
            })
    }

    /// Whether a service called after the save only reads, all of it
    /// converted, through the context `holder` names (`data/reader.rs`).
    pub(super) fn reads_only(&self, ty: &Ty, method: &str, holder: &Ty) -> bool {
        self.reads(ty, method, holder).is_some()
    }

    fn reads(&self, ty: &Ty, method: &str, holder: &Ty) -> Option<()> {
        let project = &self.file.project;
        let served = |ty: &Ty| -> Option<SymbolId> {
            let (Ty::Class(id) | Ty::Shared(id)) = ty else {
                return None;
            };
            Some(project.wired().get(id).map_or(id, |(made, _)| made).clone())
        };
        let facts = project.facts()?;
        let id = served(ty)?;
        let class = project.symbol(&id)?;
        let reader = facts.readers.iter().find(|r| r.class == class.name)?;
        project.ready.contains(&class.name).then_some(())?;
        project
            .members(&id)
            .iter()
            .any(|m| m.name == method)
            .then_some(())?;
        let (Ty::Class(context) | Ty::Shared(context)) = holder else {
            return None;
        };
        (project.symbol(context)?.name == reader.context).then_some(())?;
        for field in project.fields(class).iter() {
            let held = field.ty.as_ref()?;
            if matches!(held, Ty::Shared(id) if project.is_context(id)) {
                (served(held)? == *context).then_some(())?;
                continue;
            }
            let given = served(held)?;
            let name = &project.symbol(&given)?.name;
            let mapper = facts.mappers.contains(name);
            for (_, called) in reader.calls.iter().filter(|(on, _)| *on == field.source) {
                let ready = project.ready.contains(name);
                let apart = mapper || self.cannot_reach(held, called);
                (ready && apart).then_some(())?;
            }
        }
        // Every name it calls on is one of those.
        reader
            .calls
            .iter()
            .all(|(on, _)| project.fields(class).iter().any(|f| f.source == *on))
            .then_some(())
    }

    /// `row.Navigation?.Number` of a row the tracker holds.
    pub(super) fn through(&mut self, node: Node<'t>) -> Option<(String, Ty)> {
        self.graph.as_ref()?;
        let target = node.named_child(0)?;
        let binding = node.named_child(1)?;
        (binding.kind() == "member_binding_expression").then_some(())?;
        let name = text(self.file, binding.child_by_field_name("name")?);
        let (code, Ty::Option(inner)) = self.place(target)? else {
            return None;
        };
        let (Ty::Class(id) | Ty::Shared(id)) = *inner else {
            return None;
        };
        let project = &self.file.project;
        let field = project
            .fields(project.symbol(&id)?)
            .iter()
            .find(|f| f.source == name)
            .map(|f| (f.name.clone(), f.ty.clone()))?;
        let (field, Some(ty @ Ty::Int(_))) = field else {
            return None;
        };
        Some((
            format!("{code}.as_ref().map(|conv_row| conv_row.{field})"),
            Ty::Option(Box::new(ty)),
        ))
    }

    /// `list.FirstOrDefault(x => x.Number == value)` of a list of the graph.
    pub(super) fn first_of(&mut self, node: Node<'t>) -> Option<(String, Ty)> {
        self.graph.as_ref()?;
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        (text(self.file, function.child_by_field_name("name")?) == "FirstOrDefault")
            .then_some(())?;
        let (list, Ty::Vec(item)) = self.place(function.child_by_field_name("expression")?)? else {
            return None;
        };
        let [only] = children(node.child_by_field_name("arguments")?)[..] else {
            return None;
        };
        let (of, body) = self.lambda(only.named_child(0)?)?;
        (body.kind() == "binary_expression" && operator(self.file, body) == "==").then_some(())?;
        let left = body.child_by_field_name("left")?;
        let right = body.child_by_field_name("right")?;
        (left.kind() == "member_access_expression"
            && text(self.file, left.child_by_field_name("expression")?) == of)
            .then_some(())?;
        let name = text(self.file, left.child_by_field_name("name")?);
        // The other side is of the body, not of the row asked.
        (!walk(right)
            .into_iter()
            .any(|n| n.kind() == "identifier" && text(self.file, n) == of))
        .then_some(())?;
        let (Ty::Class(id) | Ty::Shared(id)) = &*item else {
            return None;
        };
        let project = &self.file.project;
        let (field, ty) = project
            .fields(project.symbol(id)?)
            .iter()
            .find(|f| f.source == name)
            .map(|f| (f.name.clone(), f.ty.clone()))?;
        let ty @ Ty::Int(_) = ty? else {
            return None;
        };
        let (value, given) = self.expr(right, Some(&ty))?;
        (given == ty).then_some(())?;
        Some((
            format!("{list}.iter().find(|conv_row| conv_row.{field} == {value}).cloned()"),
            Ty::Option(item),
        ))
    }

    /// Whether the whole function is of the one shape taken: every use of the
    /// context is this query, a `Remove` or the one save, and after the save
    /// only a constant is answered.
    fn removes_only(&self, holder: &str, root: &str, query: Node<'t>) -> Option<()> {
        let body = self.function.child_by_field_name("body")?;
        let statements = children(body);
        (body.kind() == "block").then_some(())?;
        // The one loop taken asks a query until it says no (`loops.rs`).
        let mut asking = Vec::new();
        for n in walk(self.function) {
            match n.kind() {
                "for_statement" => {
                    let Some(Looped::Until { test, .. }) = self.looped(holder, n) else {
                        return None;
                    };
                    asking.push((test, n.end_byte()));
                }
                "try_statement"
                | "foreach_statement"
                | "while_statement"
                | "do_statement"
                | "local_function_statement"
                | "using_statement" => return None,
                _ => {}
            }
        }
        let mut saves = None;
        let mut written_last = 0;
        let mut asked = 0;
        for use_ in walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && text(self.file, *n) == holder)
        {
            let within = |n: Node<'t>| n.byte_range().contains(&use_.start_byte());
            if within(query) || asking.iter().any(|(test, _)| within(*test)) {
                continue;
            }
            // `holder.Set.Remove(x);` or `holder.SaveChangesAsync(..)`.
            let member = use_
                .parent()
                .filter(|p| p.kind() == "member_access_expression")?;
            if self.edit_open() && self.only_reads(member) {
                continue;
            }
            let named = text(self.file, member.child_by_field_name("name")?);
            // A question of the change tracker writes nothing.
            if named == "ChangeTracker" {
                let mut above = member.parent()?;
                while self.state_asked(above, holder).is_none() {
                    above = above.parent()?;
                }
                asked = asked.max(above.end_byte());
                continue;
            }
            let (call, statement) = if named == "SaveChangesAsync" {
                let call = member.parent()?;
                let mut statement = call;
                while statement.parent()?.id() != body.id() {
                    statement = statement.parent()?;
                }
                (call, statement)
            } else {
                let remove = member
                    .parent()
                    .filter(|p| p.kind() == "member_access_expression")?;
                let written = text(self.file, remove.child_by_field_name("name")?);
                (matches!(written, "Remove" | "AddRange" | "AddRangeAsync")
                    || written == "RemoveRange" && self.edit_open())
                .then_some(())?;
                let call = remove.parent()?;
                let mut statement = call.parent()?;
                if written == "AddRangeAsync" {
                    (statement.kind() == "await_expression").then_some(())?;
                    statement = statement.parent()?;
                }
                (statement.kind() == "expression_statement"
                    && statement.parent()?.id() == body.id())
                .then_some(())?;
                (call, statement)
            };
            (call.kind() == "invocation_expression").then_some(())?;
            let at = statements.iter().position(|s| s.id() == statement.id())?;
            if named == "SaveChangesAsync" {
                saves.is_none().then_some(())?;
                saves = Some(at);
            } else {
                written_last = written_last.max(at);
            }
        }
        // After the save every row is unchanged again.
        // A write after the save would never be written.
        (written_last <= saves?).then_some(())?;
        let save = statements[saves?].start_byte();
        (asked <= save && asking.iter().all(|(_, end)| *end <= save)).then_some(())?;
        // Or the root is read again first: what is answered then is what the
        // database gave, not an object the save may have changed.
        let after = &statements[saves? + 1..];
        if self.edit_open() && after.first().is_some_and(|s| self.read_again(*s, root)) {
            return Some(());
        }
        after
            .iter()
            .all(|s| {
                s.kind() == "return_statement"
                    && s.named_child(0).is_some_and(|v| {
                        v.kind().ends_with("_literal") || text(self.file, v) == "Unit.Value"
                    })
            })
            .then_some(())
    }

    /// `holder.Set..ReadAsync(..)`: a chain of query steps that ends in a
    /// read. Whether it tracks is judged where it is written: a tracked query
    /// in a body with a graph is refused there.
    fn only_reads(&self, set: Node<'t>) -> bool {
        const STEPS: &[&str] = &["Where", "Select", "Include", "ThenInclude", "AsNoTracking"];
        const ENDS: &[&str] = &[
            "AnyAsync",
            "FirstAsync",
            "FirstOrDefaultAsync",
            "SingleAsync",
            "SingleOrDefaultAsync",
            "ToListAsync",
            "ToHashSetAsync",
        ];
        let mut at = set;
        loop {
            let Some(member) = at
                .parent()
                .filter(|p| p.kind() == "member_access_expression")
                .filter(|p| p.child_by_field_name("expression") == Some(at))
            else {
                return false;
            };
            let Some(call) = member
                .parent()
                .filter(|p| p.kind() == "invocation_expression")
            else {
                return false;
            };
            let Some(name) = member.child_by_field_name("name") else {
                return false;
            };
            let name = text(self.file, name);
            if ENDS.contains(&name) {
                return call.parent().is_some_and(|p| {
                    p.kind() == "await_expression" || p.kind() == "binary_expression"
                });
            }
            // A method of the project that only asks a query of the set.
            let own = self
                .file
                .project
                .files
                .iter()
                .any(|f| f.symbols.iter().any(|s| s.name == name));
            if !STEPS.contains(&name) && !own {
                return false;
            }
            at = call;
        }
    }

    /// The columns of the row of `table` at `start`, as `Val`s of `conv_row`.
    pub(super) fn values(
        table: &Table,
        columns: &[String],
        start: usize,
        wanted: &[String],
        failed: &str,
    ) -> Option<String> {
        let values: Option<Vec<String>> = wanted
            .iter()
            .map(|name| {
                let at = start + columns.iter().position(|c| c == name)?;
                let field = table.fields.iter().find(|f| &f.column == name)?;
                let (val, reader) = variant(&field.cs)?;
                Some(format!(
                    "crate::conv_db::Val::{val}(conv_row.{reader}({at}){failed})"
                ))
            })
            .collect();
        Some(format!("vec![{}]", values?.join(", ")))
    }

    /// Takes the graph of a tracked query with `Include` into the tracker and
    /// gives the lines that attach its rows. `rows` is (class, table, columns)
    /// in the order their columns stand in the row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn attach_graph(
        &mut self,
        root: (&Ty, &Table, &[String]),
        included: &[Included],
        holder: &str,
        context: &str,
        local: &str,
        query: Node<'t>,
        failed: &str,
    ) -> Option<String> {
        self.graph.is_none().then_some(())?;
        self.removes_only(holder, local, query)?;
        let project = &self.file.project;
        let facts = project.facts()?;
        let dialect = facts.dialect();
        // One tracker serves the whole context: all of it must be known.
        let of_context = &root.1.context;
        facts
            .tables
            .iter()
            .filter(|t| &t.context == of_context)
            .all(|t| t.refused.is_none())
            .then_some(())?;
        facts
            .writes
            .iter()
            .filter(|w| &w.context == of_context)
            .all(|w| w.refused.is_none() && w.unknown.is_none())
            .then_some(())?;

        let mut rows: Vec<(&Ty, &Table, &[String])> = vec![root];
        for one in included.iter().filter(|i| !i.link.many) {
            one.then.is_empty().then_some(())?;
            rows.push((&one.class, &one.table, &one.columns));
        }
        for one in included.iter().filter(|i| i.link.many) {
            rows.push((&one.class, &one.table, &one.columns));
            for two in &one.then {
                rows.push((&two.class, &two.table, &two.columns));
            }
        }

        let classes: BTreeSet<&str> = rows.iter().map(|r| r.1.class.as_str()).collect();
        let types_of: Vec<&str> = rows.iter().map(|r| r.1.name.as_str()).collect();
        let mut entities = Vec::new();
        let mut lines = String::new();
        let mut start = 0;
        let mut held = Vec::new();
        let types: Vec<(&str, &Ty)> = rows.iter().map(|r| (r.1.class.as_str(), r.0)).collect();
        // A root that is changed is updated: its columns are part of the model.
        let assigned = match self.assigns(local) {
            false => None,
            true => {
                let model = self.whole_model(root.1, root.2)?;
                Some((root.1.clone(), root.2.to_vec(), model))
            }
        };
        for (class, table, columns) in rows {
            // The order of two tables of two schemas is not proven.
            table.schema.is_none().then_some(())?;
            // The order of two tables of two schemas is not proven.
            for parent in &table.parents {
                if let Some((_, of)) = types.iter().find(|t| t.0 == parent.class) {
                    held.push((plain(class)?, plain(of)?, parent.cascade));
                }
            }
            let quoted: Vec<String> = table
                .key
                .iter()
                .map(|k| format!("{:?}", query::quoted(dialect, k)))
                .collect();
            let mut parents = Vec::new();
            let mut refs = Vec::new();
            // A foreign key to a class that is not loaded matches no row here.
            for parent in table
                .parents
                .iter()
                .filter(|p| classes.contains(p.class.as_str()))
            {
                let of = facts.table(&parent.class).ok()?;
                let rule = if parent.cascade { "Cascade" } else { "Refused" };
                parents.push(format!(
                    "crate::conv_db::Parent {{ table: {:?}, rule: crate::conv_db::Rule::{rule}, at: &[] }}",
                    name_of(dialect, of)
                ));
                refs.push(Self::values(
                    table,
                    columns,
                    start,
                    &parent.columns,
                    failed,
                )?);
            }
            let model = match &assigned {
                Some((_, _, model)) if start == 0 => model.clone(),
                _ => format!(
                    "&crate::conv_db::Model {{ table: {:?}, key: &[{}], parents: &[{}], columns: &[] }}",
                    name_of(dialect, table),
                    quoted.join(", "),
                    parents.join(", ")
                ),
            };
            let key = Self::values(table, columns, start, &table.key, failed)?;
            lines.push_str(&format!(
                "conv_tracked.attach({model}, {key}, vec![{}]); ",
                refs.join(", ")
            ));
            start += columns.len();

            let (Ty::Class(id) | Ty::Shared(id)) = class else {
                return None;
            };
            let symbol = project.symbol(id)?;
            let fields = project.fields(symbol);
            let key: Option<Vec<_>> = table
                .key
                .iter()
                .map(|name| {
                    let column = table.fields.iter().find(|f| &f.column == name)?;
                    let field = fields.iter().find(|f| f.source == column.property)?;
                    let (val, _) = variant(&column.cs)?;
                    let optional = matches!(field.ty, Some(Ty::Option(_)));
                    Some((field.name.clone(), val, optional))
                })
                .collect();
            // A key with no property cannot be handed to `Remove`.
            if let Some(key) = key {
                entities.push(Entity {
                    class: Ty::Class(id.clone()),
                    model,
                    key,
                });
            }
        }
        let tables = types_of.iter().map(|t| (*t).to_owned()).collect();
        let loaded = included
            .iter()
            .filter(|i| i.link.many)
            .map(|i| Loaded {
                property: i.link.property.clone(),
                class: i.class.clone(),
                table: i.table.clone(),
                on: i.link.on.clone(),
                inverse: i.link.inverse.clone(),
            })
            .collect();
        self.graph = Some(Graph {
            loaded,
            rows: Vec::new(),
            tables,
            of_context: of_context.clone(),
            ordinal: false,
            holder: holder.to_owned(),
            context: context.to_owned(),
            root: local.to_owned(),
            entities,
            assigned,
            held,
        });
        Some(format!(
            "{{ let mut conv_tracked = {context}.tracker(); for conv_row in &conv_rows {{ {lines}}} }} "
        ))
    }

    /// Whether `name` holds a row of the graph: the local of the query, or
    /// `root.List.First*(..)` of it.
    fn row_of(&self, graph: &Graph, name: &str) -> bool {
        if name == graph.root {
            return true;
        }
        let found = walk(self.function).into_iter().find(|n| {
            n.kind() == "variable_declarator"
                && n.child_by_field_name("name")
                    .is_some_and(|c| text(self.file, c) == name)
        });
        let Some(value) = found.and_then(|d| children(d).into_iter().nth(1)) else {
            return false;
        };
        let value = self.or_thrown(value).map_or(value, |t| t.0);
        // The outermost call is the read, on a list of the root itself.
        let named = |n: Node<'t>, field: &str| n.child_by_field_name(field);
        value.kind() == "invocation_expression"
            && named(value, "function")
                .filter(|f| f.kind() == "member_access_expression")
                .is_some_and(|f| {
                    let read = named(f, "name").is_some_and(|n| {
                        ["First", "FirstOrDefault", "Single", "SingleOrDefault"]
                            .contains(&text(self.file, n))
                    });
                    read && named(f, "expression")
                        .filter(|list| list.kind() == "member_access_expression")
                        .and_then(|list| named(list, "expression"))
                        .is_some_and(|root| text(self.file, root) == graph.root)
                })
    }

    /// The save of `context`'s tracker, its errors named as EF's.
    pub(super) fn saving(&mut self, context: &str) -> Option<String> {
        self.save_call(context, "save")
    }

    /// The same where rows that differ in a string key may be written in
    /// ordinal order (DECISIONS 24).
    pub(super) fn saving_ordinal(&mut self, context: &str) -> Option<String> {
        self.save_call(context, "save_ordinal")
    }

    fn save_call(&mut self, context: &str, save: &str) -> Option<String> {
        let named = "match conv_error { crate::conv_db::SaveError::Concurrency => \"DbUpdateConcurrencyException\", crate::conv_db::SaveError::Update => \"DbUpdateException\" }";
        // The context's own answer to a unique index, for every save.
        let holder = match &self.graph {
            Some(graph) => self.field(&graph.holder).map(|(_, ty)| ty),
            None => self.session_context(),
        };
        let Some(Ty::Shared(id)) = holder else {
            return None;
        };
        let class = self.file.project.symbol(&id)?.name.clone();
        let dialect = self.file.project.facts()?.dialect();
        Some(match self.save_failed_of(&class, dialect)? {
            None => format!(
                "{context}.{save}().await.map_err(|conv_error| AppError::internal({named}))?"
            ),
            Some(failed) => format!(
                "{{ {failed}match {context}.{save}().await {{ Ok(conv_saved) => conv_saved, Err(conv_error) => {{ let conv_unique = {context}.tracker().take_unique(); return Err(match conv_unique {{ Some(conv_detail) => conv_failed(crate::conv_db::DbError::Unique(conv_detail)), None => AppError::internal({named}) }}) }} }} }}"
            ),
        })
    }

    /// `Remove` and the save of a body whose graph is tracked. The outer
    /// `None`: not one of the two.
    pub(super) fn tracked_statement(
        &mut self,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        let graph = self.graph.clone()?;
        if let Some(written) = self.rows_declared(&graph, node, indent) {
            return Some(written);
        }
        if let Some(written) = self.reread(&graph, node, indent) {
            return Some(written);
        }
        if let Some(written) = self.edit_statement(&graph, node, indent) {
            return Some(written);
        }
        if node.kind() == "for_statement" {
            let looped = self.looped(&graph.holder, node)?;
            return Some(self.loop_statement(&looped, indent));
        }
        let value = match node.kind() {
            "return_statement" | "expression_statement" => node.named_child(0)?,
            _ => return None,
        };
        let returned = node.kind() == "return_statement";
        let pad = " ".repeat(indent);
        let waited = (value.kind() == "await_expression")
            .then(|| value.named_child(0))
            .flatten();
        let call = waited.unwrap_or(value);
        (call.kind() == "invocation_expression").then_some(())?;
        let function = call.child_by_field_name("function")?;
        let target = function.child_by_field_name("expression")?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let arguments = children(call.child_by_field_name("arguments")?);
        if waited.is_some() && name == "SaveChangesAsync" && text(self.file, target) == graph.holder
        {
            let saved = if graph.ordinal {
                self.saving_ordinal(&graph.context)?
            } else {
                self.saving(&graph.context)?
            };
            let plain = arguments
                .iter()
                .all(|a| a.named_child(0).is_some_and(|v| self.is_token(v)));
            let plain = plain && self.alone().is_some();
            return Some(plain.then(|| {
                if returned {
                    format!("{pad}return Ok({saved});\n")
                } else {
                    format!("{pad}{saved};\n")
                }
            }));
        }
        (target.kind() == "member_access_expression").then_some(())?;
        (text(self.file, target.child_by_field_name("expression")?) == graph.holder)
            .then_some(())?;
        if let Some(written) = self.rows_written(&graph, call, waited.is_some(), indent) {
            return Some(written);
        }
        if name
            == if waited.is_some() {
                "AddRangeAsync"
            } else {
                "AddRange"
            }
        {
            return Some(
                self.range_added(&graph, &arguments)
                    .map(|code| format!("{pad}{code}\n")),
            );
        }
        (name == "Remove").then_some(())?;
        Some(
            self.removed(&graph, &arguments)
                .map(|code| format!("{pad}{code}\n")),
        )
    }

    fn removed(&mut self, graph: &Graph, arguments: &[Node<'t>]) -> Option<String> {
        let [argument] = arguments else { return None };
        let argument = argument.named_child(0)?;
        (argument.kind() == "identifier").then_some(())?;
        let source = text(self.file, argument);
        self.row_of(graph, source).then_some(())?;
        // Only the name: the key is read from the local, nothing is moved.
        let local = self.locals.get(source)?;
        let (code, ty) = (local.name.clone(), plain(&local.ty)?);
        let entity = graph.entities.iter().find(|e| e.class == ty)?;
        // Every loaded row that goes with it must be one EF deletes too.
        let mut gone = vec![&ty];
        let mut at = 0;
        while let Some(class) = gone.get(at).copied() {
            for (child, parent, cascade) in &graph.held {
                if parent == class {
                    cascade.then_some(())?;
                    if !gone.contains(&child) {
                        gone.push(child);
                    }
                }
            }
            at += 1;
        }
        Some(format!(
            "{{ let conv_key = [{}]; {}.tracker().remove({}, &conv_key); }}",
            entity.key_of(&code),
            graph.context,
            entity.model
        ))
    }
}
