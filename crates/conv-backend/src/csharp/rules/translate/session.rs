//! Several tracked reads of one row each, then `Add` or `Remove` and one save,
//! through the change tracker of `conv_db` (row 2920, slice 2 of
//! `docs/plan/SAVING-DESIGN.md`). The whole function is read first; anything
//! outside this shape gives `None`.
//!
//! A tracked local is only asked for its columns, or given to a navigation of a
//! new row, so what EF would fill into its navigations is never seen.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::loops::{Looped, Range};
use super::tracker::{name_of, variant};
use super::{Tx, Ty, children, operator, text, walk};
use crate::csharp::data::query::{self, Table};

/// What the function does with its context.
#[derive(Clone, Default)]
pub(super) struct Session<'t> {
    holder: String,
    /// The context's code, known from the first read on.
    context: String,
    /// The locals the tracked reads go into.
    rows: BTreeSet<String>,
    /// Each `Add` by its statement: the local and the object it is given.
    adds: BTreeMap<usize, (String, Node<'t>)>,
    /// The statements that make the object an `Add` takes.
    made: BTreeSet<usize>,
    /// The objects `var x = new T {..};` declares: the statement is written
    /// as it stands, and `Add` reads the local.
    declared: BTreeSet<String>,
    /// `row.List.Add(x)` by its statement: the object, the row and the list.
    links: BTreeMap<usize, (String, String, String)>,
    /// Each added row the database numbers, with what it gets back.
    numbered: Vec<(String, Vec<Given>)>,
    removes: BTreeMap<usize, String>,
    /// The loops read whole, by their statement.
    loops: BTreeMap<usize, Looped<'t>>,
    /// Each `AddRange` over the list a loop filled, by its statement.
    pub(super) ranges: BTreeMap<usize, Range<'t>>,
    /// The classes added so far in a body whose loop saves.
    added: BTreeSet<String>,
    /// The fields the new rows of a list get from the numbered row after the
    /// save: (the row, its list, the field, the row's field).
    pub(super) patches: Vec<(String, String, String, String)>,
    /// The last save writes rows that differ in a string key.
    pub(super) ordinal: bool,
    /// Statements of the body that give a tracked local a row read without
    /// tracking: from there on it is another object.
    replaced: BTreeMap<usize, (String, usize)>,
    save: usize,
    saved: bool,
}

/// A field of an added object the save fills: where its value stands among
/// the columns, the `Val` it is, its name and whether it is optional.
#[derive(Clone)]
struct Given {
    at: usize,
    val: &'static str,
    field: String,
    optional: bool,
}

/// The tracker's entry of an added object.
fn entry_of(name: &str) -> String {
    format!("conv_made_{}", name.trim_start_matches("r#"))
}

const KINDS: &[&str] = &[
    "try_statement",
    "for_statement",
    "foreach_statement",
    "while_statement",
    "do_statement",
    "switch_statement",
    "local_function_statement",
    "using_statement",
    "goto_statement",
];

/// The statement of `block` that holds `node`.
fn statement_in<'t>(block: Node<'t>, node: Node<'t>) -> Option<Node<'t>> {
    let mut at = node;
    while at.parent()?.id() != block.id() {
        at = at.parent()?;
    }
    Some(at)
}

fn statement_of(mut node: Node<'_>) -> Option<Node<'_>> {
    while node.kind() != "expression_statement" {
        node = node.parent()?;
    }
    Some(node)
}

fn is_null_test(file_text: &str) -> bool {
    matches!(file_text, "null" | "not null")
}

/// The model of the class of that name.
fn facts_table(tx: &Tx<'_, '_, '_>, class: &str) -> Option<Table> {
    tx.file.project.facts()?.table(class).ok().cloned()
}

impl Session<'_> {
    /// Whether `list` is the list a loop fills.
    pub(super) fn filled_by_a_loop(&self, list: &str) -> bool {
        self.loops
            .values()
            .any(|l| matches!(l, Looped::FindAdd { list: of, .. } if of == list))
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The plan of this function over `holder`, if it is of the one shape.
    fn plan(&self, holder: &str) -> Option<Session<'t>> {
        let body = self.function.child_by_field_name("body")?;
        (body.kind() == "block").then_some(())?;
        let mut session = Session {
            holder: holder.to_owned(),
            ..Session::default()
        };
        for statement in children(body) {
            if let Some(looped) = self.looped(holder, statement) {
                session.loops.insert(statement.id(), looped);
            }
        }
        // No other loop, and nothing that jumps.
        walk(self.function)
            .into_iter()
            .all(|n| !KINDS.contains(&n.kind()) || session.loops.contains_key(&n.id()))
            .then_some(())?;
        let mut writes: Vec<Node<'t>> = Vec::new();
        let mut reads: Vec<Node<'t>> = Vec::new();
        let mut declared: Vec<Node<'t>> = Vec::new();
        let mut save = None;
        for used in walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && text(self.file, *n) == holder)
        {
            // A loop read whole is written as one.
            if statement_in(body, used).is_some_and(|s| session.loops.contains_key(&s.id())) {
                continue;
            }
            let member = used
                .parent()
                .filter(|p| p.kind() == "member_access_expression")?;
            // Up to the end of the chain of calls.
            let mut chain = member;
            while let Some(up) = chain.parent().filter(|p| {
                matches!(
                    p.kind(),
                    "member_access_expression" | "invocation_expression"
                ) && p.named_child(0).is_some_and(|c| c.id() == chain.id())
            }) {
                chain = up;
            }
            (chain.kind() == "invocation_expression").then_some(())?;
            let awaited = chain.parent().filter(|p| p.kind() == "await_expression");
            let function = chain.child_by_field_name("function")?;
            let called = text(self.file, function.child_by_field_name("name")?);
            let target = function.child_by_field_name("expression")?;
            let arguments = children(chain.child_by_field_name("arguments")?);
            let given = || -> Option<&str> {
                let first = arguments.first()?.named_child(0)?;
                (first.kind() == "identifier").then(|| text(self.file, first))
            };
            match called {
                "SaveChangesAsync" if target.id() == used.id() => {
                    let statement = awaited?.parent()?;
                    (statement.kind() == "expression_statement" && save.is_none()).then_some(())?;
                    save = Some(statement);
                }
                "AddRange" | "AddRangeAsync" => {
                    let statement = if called == "AddRangeAsync" {
                        awaited?.parent()?
                    } else {
                        chain.parent()?
                    };
                    (statement.kind() == "expression_statement").then_some(())?;
                    let range = self.range(chain, &session)?;
                    session.ranges.insert(statement.id(), range);
                    writes.push(statement);
                }
                // `holder.Set.Add(x)`.
                "Add" | "AddAsync" | "Remove" => {
                    (target.kind() == "member_access_expression"
                        && target.named_child(0)?.id() == used.id())
                    .then_some(())?;
                    let statement = if called == "AddAsync" {
                        awaited?.parent()?
                    } else {
                        chain.parent()?
                    };
                    (statement.kind() == "expression_statement").then_some(())?;
                    writes.push(statement);
                    let name = given()?.to_owned();
                    if called == "Remove" {
                        session.removes.insert(statement.id(), name);
                    } else {
                        // The object is made in the statement before.
                        let before = statement.prev_named_sibling()?;
                        let value = if before.kind() == "local_declaration_statement" {
                            let declaration = children(before)
                                .into_iter()
                                .find(|n| n.kind() == "variable_declaration")?;
                            let declarators: Vec<Node<'t>> = children(declaration)
                                .into_iter()
                                .filter(|n| n.kind() == "variable_declarator")
                                .collect();
                            let [one] = declarators[..] else { return None };
                            (text(self.file, one.child_by_field_name("name")?) == name)
                                .then_some(())?;
                            session.declared.insert(name.clone());
                            declared.push(before);
                            children(one).into_iter().nth(1)?
                        } else {
                            let made = before
                                .named_child(0)
                                .filter(|n| n.kind() == "assignment_expression")?;
                            (before.kind() == "expression_statement"
                                && operator(self.file, made) == "="
                                && text(self.file, made.child_by_field_name("left")?) == name)
                                .then_some(())?;
                            session.made.insert(before.id());
                            made.child_by_field_name("right")?
                        };
                        (value.kind() == "object_creation_expression").then_some(())?;
                        session.adds.insert(statement.id(), (name, value));
                    }
                }
                _ => {
                    // A read without tracking is the queries' own business.
                    if self.untracked(chain) {
                        continue;
                    }
                    let awaited = awaited?;
                    let mut value = awaited;
                    // `await ..  ?? throw ..`.
                    if let Some(up) = value.parent().filter(|p| {
                        p.kind() == "binary_expression" && operator(self.file, *p) == "??"
                    }) {
                        value = up;
                    }
                    let declarator = value
                        .parent()
                        .filter(|p| p.kind() == "variable_declarator")?;
                    let statement = statement_in(body, declarator)?;
                    (statement.kind() == "local_declaration_statement").then_some(())?;
                    let name = declarator.child_by_field_name("name")?;
                    session.rows.insert(text(self.file, name).to_owned());
                    reads.push(statement);
                }
            }
        }
        // One read is the older rules' shape; they keep it.
        let saving_loop = session
            .loops
            .values()
            .any(|l| matches!(l, Looped::FindAdd { .. }));
        ((reads.len() > 1 || (saving_loop && !reads.is_empty())) && !writes.is_empty())
            .then_some(())?;
        let save = save?;
        session.save = save.id();
        // The new rows hang on their parent: only the answer may follow.
        if !session.ranges.is_empty() {
            self.only_the_answer(body, save)?;
        }
        // The rows of an included list are not taken into the tracker: enough
        // for an add, not for a remove.
        let included = reads.iter().any(|r| {
            walk(*r).into_iter().any(|n| {
                n.kind() == "member_access_expression"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == "Include")
            })
        });
        (!included || session.removes.is_empty()).then_some(())?;
        // The writes and the save stand together: in the body, or in one `if`
        // of the body with no `else`.
        let block = save.parent()?;
        self.list_adds(block, &mut session, &mut writes);
        writes
            .iter()
            .all(|w| {
                w.parent().is_some_and(|p| p.id() == block.id())
                    && w.start_byte() < save.start_byte()
            })
            .then_some(())?;
        // An object declared here is read at its `Add` and given its keys
        // after the save: nothing else stands between, and both are the body's.
        if let Some(first) = declared.iter().map(Node::start_byte).min() {
            (block.id() == body.id()).then_some(())?;
            children(block)
                .into_iter()
                .filter(|n| n.start_byte() >= first && n.start_byte() < save.start_byte())
                .all(|n| declared.iter().chain(&writes).any(|w| w.id() == n.id()))
                .then_some(())?;
        }
        let outer = if block.id() == body.id() {
            save
        } else {
            let branch = block.parent()?;
            (branch.kind() == "if_statement"
                && branch.child_by_field_name("alternative").is_none()
                && branch.parent()?.id() == body.id())
            .then_some(())?;
            branch
        };
        reads
            .iter()
            .all(|r| r.start_byte() < outer.start_byte())
            .then_some(())?;
        for statement in children(body) {
            let Some(assigned) = statement
                .named_child(0)
                .filter(|n| n.kind() == "assignment_expression")
            else {
                continue;
            };
            let left = assigned.child_by_field_name("left")?;
            let right = assigned.child_by_field_name("right")?;
            let name = text(self.file, left);
            if session.rows.contains(name)
                && operator(self.file, assigned) == "="
                && right.kind() == "await_expression"
                && self.untracked(right)
            {
                session
                    .replaced
                    .insert(statement.id(), (name.to_owned(), left.start_byte()));
            }
        }
        for name in &session.rows {
            self.only_columns(name, &session)?;
        }
        Some(session)
    }

    /// `row.List.Add(x);` of an object declared for an `Add`: EF finds it at
    /// the save and gives it the row's key.
    fn list_adds(&self, block: Node<'t>, session: &mut Session<'t>, writes: &mut Vec<Node<'t>>) {
        for statement in children(block) {
            let parts = || -> Option<(String, String, String)> {
                (statement.kind() == "expression_statement").then_some(())?;
                let call = statement
                    .named_child(0)
                    .filter(|n| n.kind() == "invocation_expression")?;
                let function = call.child_by_field_name("function")?;
                (function.kind() == "member_access_expression"
                    && text(self.file, function.child_by_field_name("name")?) == "Add")
                    .then_some(())?;
                let list = function
                    .child_by_field_name("expression")
                    .filter(|n| n.kind() == "member_access_expression")?;
                let row = text(self.file, list.child_by_field_name("expression")?);
                let property = text(self.file, list.child_by_field_name("name")?);
                let [argument] = children(call.child_by_field_name("arguments")?)[..] else {
                    return None;
                };
                let added = text(self.file, argument.named_child(0)?);
                (session.rows.contains(row) && session.declared.contains(added))
                    .then(|| (added.to_owned(), row.to_owned(), property.to_owned()))
            };
            if let Some(found) = parts() {
                session.links.insert(statement.id(), found);
                writes.push(statement);
            }
        }
    }

    /// Whether the chain of calls says `AsNoTracking`, itself or through a
    /// chain of the project.
    fn untracked(&self, chain: Node<'t>) -> bool {
        let chains = self.file.project.facts().map(|f| &f.chains);
        walk(chain).into_iter().any(|n| {
            if n.kind() != "member_access_expression" {
                return false;
            }
            let Some(name) = n.child_by_field_name("name").map(|c| text(self.file, c)) else {
                return false;
            };
            name == "AsNoTracking"
                || chains.is_some_and(|all| {
                    let mut named = all.iter().filter(|c| c.name == name).peekable();
                    named.peek().is_some()
                        && named.all(|c| c.steps.iter().any(|(step, _)| step == "AsNoTracking"))
                })
        })
    }

    /// Until `name` is given a row read without tracking, it is only asked for
    /// columns and null, or handed to a navigation, `Add` or `Remove`.
    fn only_columns(&self, name: &str, session: &Session<'t>) -> Option<()> {
        let uses: Vec<Node<'t>> = walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && text(self.file, *n) == name)
            .collect();
        let replaced = uses
            .iter()
            .filter_map(|n| {
                let up = n.parent().filter(|p| {
                    p.kind() == "assignment_expression"
                        && p.child_by_field_name("left")
                            .is_some_and(|l| l.id() == n.id())
                })?;
                let right = up.child_by_field_name("right")?;
                (right.kind() == "await_expression" && self.untracked(right))
                    .then(|| up.start_byte())
            })
            .min()
            .unwrap_or(usize::MAX);
        let properties: BTreeSet<&str> = self
            .file
            .project
            .facts()?
            .tables
            .iter()
            .flat_map(|t| t.fields.iter().map(|f| f.property.as_str()))
            .collect();
        uses.into_iter()
            .filter(|n| n.start_byte() < replaced)
            .all(|n| {
                let Some(up) = n.parent() else {
                    return false;
                };
                let left = up
                    .child_by_field_name("left")
                    .is_some_and(|l| l.id() == n.id());
                match up.kind() {
                    "variable_declarator" => true,
                    "member_access_expression" => {
                        // `name.List.Add(x)`, taken as a navigation of `x`.
                        let listed = statement_of(up).is_some_and(|s| {
                            session.links.get(&s.id()).is_some_and(|l| l.1 == name)
                        });
                        listed
                            || up
                                .child_by_field_name("name")
                                .is_some_and(|m| properties.contains(text(self.file, m)))
                                && !up.parent().is_some_and(|p| {
                                    matches!(
                                        p.kind(),
                                        "assignment_expression"
                                            | "postfix_unary_expression"
                                            | "prefix_unary_expression"
                                    ) && p
                                        .child_by_field_name("right")
                                        .is_none_or(|r| r.id() != up.id())
                                })
                    }
                    "is_pattern_expression" => up
                        .child_by_field_name("pattern")
                        .is_some_and(|p| is_null_test(text(self.file, p))),
                    "binary_expression" => {
                        matches!(operator(self.file, up), "==" | "!=")
                            && up
                                .named_child(1)
                                .is_some_and(|r| r.kind() == "null_literal")
                    }
                    // The new row, or a navigation of it.
                    "assignment_expression" => {
                        left || up
                            .parent()
                            .is_some_and(|p| p.kind() == "initializer_expression")
                    }
                    "argument" => up
                        .parent()
                        .and_then(|list| list.parent())
                        .and_then(|call| call.parent())
                        .map(|above| {
                            if above.kind() == "await_expression" {
                                above.parent().unwrap_or(above)
                            } else {
                                above
                            }
                        })
                        .is_some_and(|statement| {
                            session.adds.contains_key(&statement.id())
                                || session.removes.contains_key(&statement.id())
                        }),
                    _ => false,
                }
            })
            .then_some(())
    }

    /// Whether the plan reads this loop whole.
    pub(super) fn session_loop(&self, node: Node<'t>) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.loops.contains_key(&node.id()))
    }

    /// The tracker's entry of the numbered row added under `name`.
    pub(super) fn numbered_entry(&self, name: &str) -> Option<String> {
        self.session
            .as_ref()?
            .numbered
            .iter()
            .any(|n| n.0 == name)
            .then(|| entry_of(name))
    }

    /// The type of the context the tracked session reads.
    pub(super) fn session_context(&self) -> Option<Ty> {
        let holder = &self.session.as_ref()?.holder;
        self.field(holder).map(|(_, ty)| ty)
    }

    /// The `&Model` of a table, with every foreign key it holds. `columns` are
    /// those of the class, in the order of a row.
    pub(super) fn model_of(&self, table: &Table, columns: &[String]) -> Option<String> {
        self.whole_model(table, columns)
    }

    pub(super) fn whole_model(&self, table: &Table, columns: &[String]) -> Option<String> {
        let facts = self.file.project.facts()?;
        let dialect = facts.dialect();
        // The order of two tables of two schemas is not proven.
        table.schema.is_none().then_some(())?;
        let quoted = |names: &[String]| -> String {
            let out: Vec<String> = names
                .iter()
                .map(|n| format!("{:?}", query::quoted(dialect, n)))
                .collect();
            out.join(", ")
        };
        let mut parents = Vec::new();
        for parent in &table.parents {
            let of = facts.table(&parent.class).ok()?;
            let rule = if parent.cascade { "Cascade" } else { "Refused" };
            let at: Option<Vec<String>> = parent
                .columns
                .iter()
                .map(|c| columns.iter().position(|x| x == c).map(|at| at.to_string()))
                .collect();
            parents.push(format!(
                "crate::conv_db::Parent {{ table: {:?}, rule: crate::conv_db::Rule::{rule}, at: &[{}] }}",
                name_of(dialect, of),
                at?.join(", ")
            ));
        }
        Some(format!(
            "&crate::conv_db::Model {{ table: {:?}, key: &[{}], parents: &[{}], columns: &[{}] }}",
            name_of(dialect, table),
            quoted(&table.key),
            parents.join(", "),
            quoted(columns)
        ))
    }

    /// One tracker serves the whole context: all of it must be known.
    pub(super) fn context_known(&self, context: &str) -> Option<()> {
        let facts = self.file.project.facts()?;
        (facts
            .tables
            .iter()
            .filter(|t| t.context == context)
            .all(|t| t.refused.is_none())
            && facts
                .writes
                .iter()
                .filter(|w| w.context == context)
                .all(|w| w.refused.is_none() && w.unknown.is_none()))
        .then_some(())
    }

    /// Whether this tracked query is a read of the plan; it is made on the
    /// first one asked. `None`: the context was saved already.
    pub(super) fn session_read(&mut self, holder: &str, local: &str) -> Option<bool> {
        if self.graph.is_some() {
            return Some(false);
        }
        if self.session.is_none() {
            self.session = self.plan(holder);
        }
        match &self.session {
            Some(s) if s.holder == holder && s.rows.contains(local) => (!s.saved).then_some(true),
            Some(_) => None,
            None => Some(false),
        }
    }

    /// The line that gives the row just read to the tracker, leaving in
    /// `conv_found` the object the tracker holds.
    pub(super) fn attach_row(
        &mut self,
        table: &Table,
        columns: &[String],
        context: &str,
        failed: &str,
    ) -> Option<String> {
        self.context_known(&table.context)?;
        self.session.as_mut()?.context = context.to_owned();
        let model = self.whole_model(table, columns)?;
        let key = Self::values(table, columns, 0, &table.key, failed)?;
        let refs: Option<Vec<String>> = table
            .parents
            .iter()
            .map(|p| Self::values(table, columns, 0, &p.columns, failed))
            .collect();
        Some(format!(
            "let conv_found = match (conv_rows.first(), conv_found.into_iter().next()) {{ (Some(conv_row), Some(conv_read)) => Some({context}.tracker().read({model}, {key}, vec![{}], conv_read)), _ => None }}; ",
            refs?.join(", ")
        ))
    }

    /// The class of the row a local holds; `present` asks one that is not null.
    pub(super) fn class_of(&self, name: &str, present: bool) -> Option<Ty> {
        match &self.locals.get(name)?.ty {
            Ty::Option(inner) if !present => super::tracker::plain(inner),
            ty => super::tracker::plain(ty),
        }
    }

    /// The columns of a class in the order `attach_row` had them.
    pub(super) fn all_columns(&mut self, entity: &Ty) -> Option<(Table, Vec<String>)> {
        let Ty::Class(id) = entity else { return None };
        let project = &self.file.project;
        let table = project
            .facts()?
            .table(&project.symbol(id)?.name)
            .ok()?
            .clone();
        let shadow = std::mem::replace(&mut self.shadow, true);
        let columns = self.entity(entity, &table).map(|(columns, _)| columns);
        self.shadow = shadow;
        Some((table, columns?))
    }

    /// The model of the row a local holds, and its key as `Val`s read from it.
    fn row_key(&mut self, name: &str, present: bool) -> Option<(Ty, String, String)> {
        let entity = self.class_of(name, present)?;
        let local = self.locals.get(name)?.name.clone();
        self.key_at(entity, &local)
    }

    /// The same for the row the code `row` holds.
    pub(super) fn key_at(&mut self, entity: Ty, row: &str) -> Option<(Ty, String, String)> {
        let (table, columns) = self.all_columns(&entity)?;
        let model = self.whole_model(&table, &columns)?;
        let Ty::Class(id) = &entity else { return None };
        let project = &self.file.project;
        let fields = project.fields(project.symbol(id)?);
        let key: Option<Vec<String>> = table
            .key
            .iter()
            .map(|column| {
                let column = table.fields.iter().find(|f| &f.column == column)?;
                let field = fields.iter().find(|f| f.source == column.property)?;
                let (val, _) = variant(&column.cs)?;
                let value = format!("{row}.{}.clone()", field.name);
                Some(if matches!(field.ty, Some(Ty::Option(_))) {
                    format!("crate::conv_db::Val::{val}({value})")
                } else {
                    format!("crate::conv_db::Val::{val}(Some({value}))")
                })
            })
            .collect();
        Some((entity, model, format!("[{}]", key?.join(", "))))
    }

    /// `Add` of the object made in the statement before.
    pub(super) fn added(&mut self, name: &str, made: Node<'t>) -> Option<String> {
        let session = self.session.clone()?;
        // The local holds what the query found, or nothing.
        let entity = self.class_of(name, false)?;
        let (table, columns) = self.all_columns(&entity)?;
        (text(self.file, made.child_by_field_name("type")?) == table.class).then_some(())?;
        let facts = self.file.project.facts()?;
        self.context_known(&table.context)?;
        // A key the program gives, or one column the database numbers.
        let identity = facts
            .writes
            .iter()
            .find(|w| w.class == table.class && w.context == table.context)?
            .identity
            .as_ref();
        let numbered = table.key.len() == 1 && identity == table.key.first();
        // Or one string the program gives: EF makes none.
        let named = identity.is_none()
            && table.key.len() == 1
            && table
                .fields
                .iter()
                .any(|f| f.column == table.key[0] && f.cs == "string");
        (numbered || named || table.key.len() > 1).then_some(())?;
        let declared = session.declared.contains(name);
        // Only a declared object is there to be given its key.
        (!numbered || declared).then_some(())?;
        // After a loop's save nothing may be refused while running: two rows
        // of one class would be ordered by key.
        let saving_loop = session
            .loops
            .values()
            .any(|l| matches!(l, Looped::FindAdd { .. }));
        if saving_loop && !session.loops.values().any(|l| l.saves_into(made)) {
            self.session
                .as_mut()?
                .added
                .insert(table.class.clone())
                .then_some(())?;
        }
        let model = self.whole_model(&table, &columns)?;
        let Ty::Class(id) = &entity else { return None };
        let fields = self.file.project.fields(self.file.project.symbol(id)?);
        // A constructor with arguments is not read.
        made.child_by_field_name("arguments")
            .is_none_or(|a| children(a).is_empty())
            .then_some(())?;
        let mut set: BTreeMap<String, String> = BTreeMap::new();
        let mut navs: BTreeMap<usize, String> = BTreeMap::new();
        let mut found = String::new();
        // (property, the class of the row it was given)
        let mut set_navs: Vec<(String, Ty)> = Vec::new();
        for one in children(made.child_by_field_name("initializer")?) {
            (one.kind() == "assignment_expression" && operator(self.file, one) == "=")
                .then_some(())?;
            let property = text(self.file, one.child_by_field_name("left")?);
            let right = one.child_by_field_name("right")?;
            if let Some(column) = table.fields.iter().find(|f| f.property == property) {
                (!numbered || !table.key.contains(&column.column)).then_some(())?;
                let field = fields.iter().find(|f| f.source == property)?;
                let ty = field.ty.clone()?;
                let val = super::writes::variant(column, &ty)?;
                // A declared object was made already: its own value is taken,
                // so that the row and the answer hold one and the same.
                let value = if declared {
                    format!("{}.{}", self.locals.get(name)?.name, field.name)
                } else {
                    self.typed(right, &ty)?
                };
                let value = if matches!(ty, Ty::Option(_)) {
                    format!("crate::conv_db::Val::{val}(({value}).clone())")
                } else {
                    format!("crate::conv_db::Val::{val}(Some(({value}).clone()))")
                };
                set.insert(column.column.clone(), value);
                continue;
            }
            // A navigation to the one row, given a row that was read.
            let link = table
                .links
                .iter()
                .find(|l| l.property == property && !l.many)?;
            let parent = table.parents.iter().position(|p| {
                p.class == link.class
                    && link.on.len() == p.columns.len()
                    && p.columns
                        .iter()
                        .all(|c| link.on.iter().any(|on| &on.0 == c))
            })?;
            let source = text(self.file, right);
            (right.kind() == "identifier" && session.rows.contains(source)).then_some(())?;
            // A declared object holds the row already: the local that was
            // given to it may be gone.
            let (class, of, key, held) = if declared {
                let field = fields.iter().find(|f| f.source == property)?;
                matches!(field.ty, Some(Ty::Option(_))).then_some(())?;
                let holder = self.locals.get(name)?.name.clone();
                let entity = self.class_of(source, true)?;
                let (class, of, key) = self.key_at(entity, "conv_row")?;
                let held = format!(
                    "let Some(conv_row) = &{holder}.{} else {{ return Err(AppError::internal(\"NullReferenceException\")) }}; ",
                    field.name
                );
                (class, of, key, held)
            } else {
                let (class, of, key) = self.row_key(source, true)?;
                (class, of, key, String::new())
            };
            let Ty::Class(id) = &class else { return None };
            (self.file.project.symbol(id)?.name == link.class).then_some(())?;
            set_navs.push((property.to_owned(), class.clone()));
            // One lock at a time: two in one expression would wait for ever.
            found.push_str(&format!(
                "let conv_nav{parent} = {{ {held}let conv_key = {key}; let conv_id = {}.tracker().id({of}, &conv_key); conv_id }}; ",
                session.context
            ));
            navs.insert(parent, format!("Some(conv_nav{parent})"));
        }
        for (_, row, list) in session.links.values().filter(|l| l.0 == name) {
            let (class, table_of, key) = self.row_key(row, false)?;
            let Ty::Class(id) = &class else { return None };
            let principal = self.file.project.symbol(id)?.name.clone();
            let holding = facts_table(self, &principal)?;
            let link = holding
                .links
                .iter()
                .find(|l| &l.property == list && l.many && l.class == table.class)?;
            let parent = table.parents.iter().position(|p| {
                p.class == principal
                    && link.on.len() == p.columns.len()
                    && p.columns
                        .iter()
                        .all(|c| link.on.iter().any(|on| &on.1 == c))
            })?;
            // Two navigations to one key: which EF takes is not proven.
            (!navs.contains_key(&parent)).then_some(())?;
            let local = self.locals.get(row)?;
            let present = if matches!(local.ty, Ty::Option(_)) {
                format!(
                    "let Some({0}) = &{0} else {{ return Err(AppError::internal(\"NullReferenceException\")) }}; ",
                    local.name
                )
            } else {
                String::new()
            };
            found.push_str(&format!(
                "let conv_nav{parent} = {{ {present}let conv_key = {key}; let conv_id = {}.tracker().id({table_of}, &conv_key); conv_id }}; ",
                session.context
            ));
            navs.insert(parent, format!("Some(conv_nav{parent})"));
        }
        if numbered {
            let given: Vec<usize> = table
                .key
                .iter()
                .chain(navs.keys().flat_map(|at| &table.parents[*at].columns))
                .filter_map(|c| columns.iter().position(|x| x == c))
                .collect();
            let given: Vec<Given> = given
                .into_iter()
                .filter_map(|at| {
                    let column = table.fields.iter().find(|f| f.column == columns[at])?;
                    let field = fields.iter().find(|f| f.source == column.property)?;
                    Some(Given {
                        at,
                        val: super::writes::variant(column, field.ty.as_ref()?)?,
                        field: field.name.clone(),
                        optional: matches!(field.ty, Some(Ty::Option(_))),
                    })
                })
                .collect();
            self.session
                .as_mut()?
                .numbered
                .push((name.to_owned(), given));
        }
        if declared {
            self.answers_as_ef(&entity, &table, &session, &set_navs)?;
        }
        let values: Option<Vec<String>> = columns
            .iter()
            .map(|column| {
                if let Some(value) = set.get(column) {
                    return Some(value.clone());
                }
                // Filled from the row the navigation points to.
                let given = navs
                    .keys()
                    .any(|at| table.parents[*at].columns.contains(column));
                let field = table.fields.iter().find(|f| &f.column == column);
                let cs = field.map_or("int", |f| f.cs.as_str());
                let (val, _) = variant(cs)?;
                let own = numbered && table.key.contains(column);
                (own || given && field.is_some())
                    .then(|| format!("crate::conv_db::Val::{val}(None)"))
            })
            .collect();
        let navs: Vec<String> = (0..table.parents.len())
            .map(|at| navs.get(&at).cloned().unwrap_or_else(|| "None".to_owned()))
            .collect();
        let (start, add, end) = if numbered {
            (
                format!("let {} = {{ ", entry_of(name)),
                "add_numbered",
                " };",
            )
        } else {
            ("{ ".to_owned(), "add", "; }")
        };
        Some(format!(
            "{start}{found}let conv_values = vec![{}]; let conv_navs = vec![{}]; {}.tracker().{add}({model}, conv_values, conv_navs){end}",
            values?.join(", "),
            navs.join(", "),
            session.context
        ))
    }

    /// An added object is answered as it stands: EF also fills the
    /// navigations between the rows it tracks, this does not. Of the object
    /// and the rows it was given, each such property must be out of JSON, and
    /// no such list may be there.
    fn answers_as_ef(
        &mut self,
        added: &Ty,
        table: &Table,
        session: &Session<'t>,
        set: &[(String, Ty)],
    ) -> Option<()> {
        let mut tracked = vec![table.class.clone()];
        for name in session
            .rows
            .iter()
            .chain(session.adds.values().map(|a| &a.0))
        {
            // A read not written yet cannot be what an earlier object holds.
            let Some(Ty::Class(id)) = self.class_of(name, false) else {
                continue;
            };
            tracked.push(self.file.project.symbol(&id)?.name.clone());
        }
        // The new rows of a list are of a tracked class too; the list that is
        // filled here holds them.
        let mut filled = Vec::new();
        for range in session.ranges.values() {
            let set = self.dbset_of(range.set)?;
            filled.extend(self.filled_list(table, &set.table, range));
            tracked.push(set.table.class.clone());
        }
        for looped in session.loops.values() {
            if let Looped::FindAdd { set, .. } = looped {
                tracked.push(self.dbset_of(*set)?.table.class);
            }
        }
        let mut shown = vec![(added.clone(), table.clone())];
        for (_, class) in set {
            let Ty::Class(id) = class else { return None };
            let of = facts_table(self, &self.file.project.symbol(id)?.name)?;
            shown.push((class.clone(), of));
        }
        for (at, (class, of)) in shown.iter().enumerate() {
            for link in &of.links {
                let given = at == 0 && set.iter().any(|s| s.0 == link.property);
                if given || (at == 0 && filled.contains(&link.property)) {
                    continue;
                }
                if !tracked.contains(&link.class) {
                    continue;
                }
                (!link.many && self.navigation(class, &link.property)?.1).then_some(())?;
            }
        }
        Some(())
    }

    /// Where `name` was last given a row read without tracking.
    pub(super) fn replaced_from(&self, name: &str) -> usize {
        self.session.as_ref().map_or(0, |session| {
            session
                .replaced
                .values()
                .filter(|(of, _)| of == name)
                .map(|(_, at)| *at)
                .max()
                .unwrap_or(0)
        })
    }

    /// Whether every later assignment of `name` is one `replaced` knows.
    pub(super) fn only_replaced(&self, name: &str, later: &[Node<'t>]) -> bool {
        self.session.as_ref().is_some_and(|session| {
            later
                .iter()
                .filter(|n| {
                    n.kind() == "assignment_expression"
                        && n.child_by_field_name("left")
                            .is_some_and(|l| text(self.file, l) == name)
                })
                .all(|n| {
                    n.parent()
                        .is_some_and(|p| session.replaced.get(&p.id()).is_some_and(|x| x.0 == name))
                })
        })
    }

    /// `x = await ..` of a row read without tracking: another object under the
    /// name, of another type.
    fn replaced(&mut self, name: &str, node: Node<'t>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        let value = node.named_child(0)?.child_by_field_name("right")?;
        let (code, ty) = self.expr(value, None)?;
        let local = super::ident(name);
        let written = self.rust(&ty);
        self.declare(name, local.clone(), ty, true);
        if let Some(declared) = self.locals.get_mut(name) {
            declared.assignable = true;
        }
        Some(format!("{pad}let mut {local}: {written} = {code};\n"))
    }

    /// The statements of the plan. The outer `None`: not one of them.
    pub(super) fn session_statement(
        &mut self,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        let session = self.session.as_ref()?;
        let pad = " ".repeat(indent);
        if let Some(looped) = session.loops.get(&node.id()).cloned() {
            return Some(self.loop_statement(&looped, indent));
        }
        if session.made.contains(&node.id()) {
            return Some(Some(String::new()));
        }
        if session.links.contains_key(&node.id()) {
            return Some(Some(String::new()));
        }
        if let Some((name, made)) = session.adds.get(&node.id()).cloned() {
            return Some(self.added(&name, made).map(|code| format!("{pad}{code}\n")));
        }
        if let Some(name) = session.removes.get(&node.id()).cloned() {
            let context = session.context.clone();
            return Some((|| {
                // `Remove(null)` throws, whatever the test before it says.
                let local = self.locals.get(&name)?.clone();
                let present = if matches!(local.ty, Ty::Option(_)) {
                    format!(
                        "let Some({0}) = &{0} else {{ return Err(AppError::internal(\"ArgumentNullException\")) }}; ",
                        local.name
                    )
                } else {
                    String::new()
                };
                let (_, model, key) = self.row_key(&name, false)?;
                Some(format!(
                    "{pad}{{ {present}let conv_key = {key}; {context}.tracker().remove({model}, &conv_key); }}\n"
                ))
            })());
        }
        if let Some((name, _)) = session.replaced.get(&node.id()).cloned() {
            return Some(self.replaced(&name, node, indent));
        }
        if let Some(range) = session.ranges.get(&node.id()).cloned() {
            return Some(self.ranged(&range, indent));
        }
        if session.save != node.id() {
            return None;
        }
        let context = session.context.clone();
        Some((|| {
            self.alone()?;
            self.session.as_mut()?.saved = true;
            let ordinal = self.session.as_ref()?.ordinal;
            let save = if ordinal {
                self.saving_ordinal(&context)?
            } else {
                self.saving(&context)?
            };
            let mut code = format!("{pad}{save};\n");
            for (name, given) in &self.session.as_ref()?.numbered {
                let local = self.locals.get(name)?.name.clone();
                let entry = entry_of(name);
                code.push_str(&format!("{pad}let mut {local} = {local};\n"));
                for one in given {
                    let value = if one.optional {
                        "Some(conv_value)"
                    } else {
                        "conv_value"
                    };
                    code.push_str(&format!(
                        "{pad}{{ let conv_got = {context}.tracker().value({entry}, {}); if let crate::conv_db::Val::{}(Some(conv_value)) = conv_got {{ {local}.{} = {value}; }} }}\n",
                        one.at, one.val, one.field
                    ));
                }
            }
            for (row, list, field, from) in &self.session.as_ref()?.patches {
                code.push_str(&format!(
                    "{pad}for conv_item in {row}.{list}.iter_mut() {{ conv_item.{field} = {row}.{from}.clone(); }}\n"
                ));
            }
            Some(code)
        })())
    }
}
