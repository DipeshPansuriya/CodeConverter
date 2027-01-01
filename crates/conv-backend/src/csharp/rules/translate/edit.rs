//! Changes of the row a tracked `Include` query gave (row 2920, slice 4b):
//! columns assigned before the one save, through the change tracker.
//! Everything else gives `None`.

use tree_sitter::Node;

use super::tracker::{Entity, Graph};
use super::writes::variant;
use super::{Tx, Ty, operator, text, walk};
use crate::csharp::data::Dialect;
use crate::csharp::data::query::{self, Table};
use crate::csharp::syntax;

/// The tracker's call for an assigned column, decided from the model: a
/// column of a unique index goes through `set_unique`, which plain `set`
/// would not refuse. No other place writes either name.
fn setter(table: &Table, column: &str) -> Option<&'static str> {
    // EF refuses a change of an alternate key.
    if table.alternate.iter().any(|c| c == column) {
        return None;
    }
    Some(if table.unique.iter().any(|c| c == column) {
        "set_unique"
    } else {
        "set"
    })
}

impl Entity {
    /// The key of the row the code `row` holds, as `Val`s.
    pub(super) fn key_of(&self, row: &str) -> String {
        let parts: Vec<String> = self
            .key
            .iter()
            .map(|(field, val, optional)| {
                let held = format!("{row}.{field}.clone()");
                let held = if *optional {
                    held
                } else {
                    format!("Some({held})")
                };
                format!("crate::conv_db::Val::{val}({held})")
            })
            .collect();
        parts.join(", ")
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// `local.Member`, as the left side of an assignment.
    fn member_of(&self, node: Node<'t>, local: &str) -> Option<&str> {
        (node.kind() == "member_access_expression").then_some(())?;
        let target = node.child_by_field_name("expression")?;
        (text(self.file, target) == local).then_some(())?;
        Some(text(self.file, node.child_by_field_name("name")?))
    }

    /// Whether the function assigns a member of `local`.
    pub(super) fn assigns(&self, local: &str) -> bool {
        walk(self.function).into_iter().any(|n| {
            n.kind() == "assignment_expression"
                && n.child_by_field_name("left")
                    .is_some_and(|l| self.member_of(l, local).is_some())
        })
    }

    /// The row asked in `holder.ChangeTracker.Entries().First(x => x.Entity ==
    /// row).State == EntityState.Modified`; no other question of it.
    pub(super) fn state_asked(&self, node: Node<'t>, holder: &str) -> Option<&str> {
        (node.kind() == "binary_expression").then_some(())?;
        let written = syntax::canonical(node, &self.file.source.text);
        let asked = written
            .strip_prefix(holder)?
            .strip_prefix(".ChangeTracker.Entries().First(")?;
        let (of, rest) = asked.split_once("=>")?;
        let row = rest
            .strip_prefix(of)?
            .strip_prefix(".Entity==")?
            .strip_suffix(").State==EntityState.Modified")?;
        // A type of the project with that name is not EF's.
        let own = self.file.project.find("EntityState", Some(self.owner));
        let named = !row.is_empty() && row.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let found = walk(node)
            .into_iter()
            .map(|n| text(self.file, n))
            .find(|n| *n == row)?;
        (own.is_none() && named).then_some(found)
    }

    /// EF's `DetectChanges`, then the state, of the tracked root.
    pub(super) fn state_modified(&mut self, node: Node<'t>) -> Option<(String, Ty)> {
        let graph = self.graph.as_ref()?;
        let row = self.state_asked(node, &graph.holder)?;
        (row == graph.root).then_some(())?;
        let local = self.locals.get(row)?;
        let (Ty::Class(id) | Ty::Shared(id)) = &local.ty else {
            return None;
        };
        let entity = graph
            .entities
            .iter()
            .find(|e| e.class == Ty::Class(id.clone()))?;
        let model = graph
            .assigned
            .as_ref()
            .map_or(&entity.model, |(_, _, model)| model);
        let key = entity.key_of(&local.name);
        Some((
            format!(
                "{{ let conv_key = [{key}]; let conv_state = {}.tracker().modified({model}, &conv_key); conv_state }}",
                graph.context
            ),
            Ty::Bool,
        ))
    }

    /// `Set.AddRange(strings.Select(x => new T { Key = x }))`: rows of a
    /// class the query did not read, that are their one string key. A key
    /// tracked already throws here, as EF's `AddRange` does.
    pub(super) fn range_added(&mut self, graph: &Graph, arguments: &[Node<'t>]) -> Option<String> {
        let chain = arguments.first()?.named_child(0)?;
        let rest = arguments[1..]
            .iter()
            .all(|a| a.named_child(0).is_some_and(|v| self.is_token(v)));
        rest.then_some(())?;
        let (keys, class, property) = self.made_of_strings(chain)?;
        let facts = self.file.project.facts()?;
        self.edit_open().then_some(())?;
        let table = facts.table(class).ok()?.clone();
        (table.context == graph.of_context).then_some(())?;
        self.context_known(&table.context)?;
        // No other column, no parent, and no key the database makes.
        let [field] = &table.fields[..] else {
            return None;
        };
        let numbered = facts
            .writes
            .iter()
            .find(|w| w.class == table.class && w.context == table.context)?
            .identity
            .is_some();
        (field.cs == "string"
            && field.refused.is_none()
            && field.property == property
            && table.key == [field.column.clone()]
            && table.parents.is_empty()
            && !numbered
            && !graph.tables.contains(&table.name))
        .then_some(())?;
        // Ordinal order only inside a proven transaction (DECISIONS 24).
        self.ordinal_proven(&table.context)?;
        let model = self.whole_model(&table, std::slice::from_ref(&field.column))?;
        self.graph.as_mut()?.ordinal = true;
        let also = self.taken_by_ef(&model);
        self.codes.insert("BE-W023");
        Some(format!(
            "{{ let conv_keys = {keys}; let mut conv_tracked = {}.tracker(); for conv_item in conv_keys {{ let conv_key = [crate::conv_db::Val::Text(Some(conv_item.clone()))]; if conv_tracked.id({model}, &conv_key).is_some(){also} {{ return Err(AppError::internal(\"InvalidOperationException\")); }} conv_tracked.add({model}, vec![crate::conv_db::Val::Text(Some(conv_item))], vec![]); }} }}",
            graph.context
        ))
    }

    /// `root.Column = value;` before the save. The outer `None`: not that.
    pub(super) fn edit_statement(
        &mut self,
        graph: &Graph,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        (node.kind() == "expression_statement").then_some(())?;
        let assignment = node.named_child(0)?;
        (assignment.kind() == "assignment_expression").then_some(())?;
        let left = assignment.child_by_field_name("left")?;
        let property = self.member_of(left, &graph.root)?.to_owned();
        Some(
            self.assigned_column(graph, assignment, &property)
                .map(|code| format!("{}{code}\n", " ".repeat(indent))),
        )
    }

    fn assigned_column(
        &mut self,
        graph: &Graph,
        assignment: Node<'t>,
        property: &str,
    ) -> Option<String> {
        let (table, columns, model) = graph.assigned.as_ref()?;
        (operator(self.file, assignment) == "=").then_some(())?;
        // After the save, or beside a `Remove`, the change is not EF's update.
        let mut saves = None;
        for n in walk(self.function) {
            match (n.kind(), text(self.file, n)) {
                ("identifier", "SaveChangesAsync") => saves = Some(n.start_byte()),
                ("identifier", "Remove") => return None,
                _ => {}
            }
        }
        (assignment.end_byte() < saves?).then_some(())?;
        let local = self.locals.get(&graph.root)?;
        let (name, class) = (local.name.clone(), local.ty.clone());
        let (Ty::Class(id) | Ty::Shared(id)) = &class else {
            return None;
        };
        let project = &self.file.project;
        let fields: Vec<(String, String, Ty)> = project
            .fields(project.symbol(id)?)
            .iter()
            .filter_map(|f| Some((f.source.clone(), f.name.clone(), f.ty.clone()?)))
            .collect();
        let mut shown = table.clone();
        self.unshown_dates(&graph.root, &mut shown);
        let column = shown.fields.iter().find(|f| f.property == property)?;
        column.refused.is_none().then_some(())?;
        let at = column.column.as_str();
        // A key or a foreign key that changes moves the row in the graph.
        let fixed = table.key.iter().any(|k| k == at)
            || table
                .parents
                .iter()
                .any(|p| p.columns.iter().any(|c| c == at));
        (!fixed && columns.iter().any(|c| c == at)).then_some(())?;
        let call = setter(table, at)?;

        // Every column as the query gave it; the tracker keeps the first.
        let kept: Option<Vec<String>> = columns
            .iter()
            .map(|c| {
                let of = table.fields.iter().find(|f| &f.column == c)?;
                let Some((_, field, ty)) = fields.iter().find(|f| f.0 == of.property) else {
                    // A foreign key with no property is never assigned, so
                    // never written: it only has to equal itself.
                    return table
                        .parents
                        .iter()
                        .any(|p| p.columns.contains(c))
                        .then(|| "crate::conv_db::Val::Int(None)".to_owned());
                };
                let val = variant(of, ty)?;
                let copy = if ty.is_copy() { "" } else { ".clone()" };
                Some(if matches!(ty, Ty::Option(_)) {
                    format!("crate::conv_db::Val::{val}({name}.{field}{copy})")
                } else {
                    format!("crate::conv_db::Val::{val}(Some({name}.{field}{copy}))")
                })
            })
            .collect();
        let kept = kept?;
        let written = kept.get(columns.iter().position(|c| c == at)?)?.clone();
        let (_, field, ty) = fields.iter().find(|f| f.0 == property)?;
        let right = assignment.child_by_field_name("right")?;
        let date = matches!(ty, Ty::DateTime)
            || matches!(ty, Ty::Option(inner) if **inner == Ty::DateTime);
        (!date || self.known_date(right)).then_some(())?;
        let value = self.typed(right, ty)?;
        let entity = graph
            .entities
            .iter()
            .find(|e| e.class == Ty::Class(id.clone()))?;
        let key = entity.key_of(&name);
        let dialect: Dialect = self.file.project.facts()?.dialect();
        let quoted = query::quoted(dialect, at);
        let context = &graph.context;
        Some(format!(
            "{{ let conv_key = [{}]; let conv_kept = vec![{}]; let conv_value = {value}; {name}.{field} = conv_value; let mut conv_tracked = {context}.tracker(); conv_tracked.keep({model}, &conv_key, conv_kept); conv_tracked.{call}({model}, &conv_key, {quoted:?}, {written}); }}",
            key,
            kept.join(", "),
        ))
    }
}
