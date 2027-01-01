//! Sets of values (row 3014): `list.Contains(x.Column)` in a query `Where`,
//! `ToHashSetAsync` of a query of one column, and
//! `list.Where(x => !set.Contains(x))` over strings. In the query the database
//! compares text by its collation, as for EF; in memory the set must be one
//! the body made with the default comparer, so both sides compare ordinally.
//! [`KARAN_REVIEWED_EDIT`] guards what only an edit needs, and the query in a
//! body that saves; a read is open. It was opened by Dipesh's decision on
//! 2026-12-30 for SQLite and PostgreSQL only ([`Tx::edit_open`]); reviewed by
//! karan-security the same day (security-review-edit.md), condition F1 met.

use tree_sitter::Node;

use super::queries::Bound;
use super::{Tx, Ty, Value, children, text, walk};
use crate::csharp::data::Dialect;
use crate::csharp::data::query::{Cond, Table};
use crate::csharp::syntax;
use crate::rustgen::ident;

/// Article edit (row 3014): opened by Dipesh's decision on 2026-12-30.
/// Reviewed by karan-security on 2026-12-30 (security-review-edit.md),
/// condition F1 met.
pub(super) const KARAN_REVIEWED_EDIT: bool = true;

/// The databases an edit was reviewed on.
const EDIT_DIALECTS: &[Dialect] = &[Dialect::Sqlite, Dialect::Postgres];

#[cfg(test)]
std::thread_local! {
    static EDIT: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_EDIT) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(super) fn with_edit<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = EDIT.replace(on);
    let found = test();
    EDIT.set(before);
    found
}

fn open() -> bool {
    #[cfg(test)]
    let on = EDIT.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_EDIT;
    on
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The switch, and no database the rules of an edit were not judged on.
    /// One that is not certain has no facts, and then nothing is queried.
    pub(super) fn edit_open(&self) -> bool {
        open()
            && self
                .file
                .project
                .facts()
                .is_none_or(|f| EDIT_DIALECTS.contains(&f.dialect()))
    }

    /// What an `Add` asks beside the tracker's own key: SQL Server's provider
    /// takes a string key that differs in case or trailing spaces for the same
    /// one, and throws.
    pub(super) fn taken_by_ef(&self, model: &str) -> String {
        match self.file.project.facts().map(|f| f.dialect()) {
            Some(Dialect::SqlServer) => {
                format!(" || conv_tracked.one_to_ef({model}, &conv_key)")
            }
            _ => String::new(),
        }
    }

    /// `list.Contains(x.Column)`: `IN` over the whole list. The list holds no
    /// null (its items are not optional), so a null column is no match, in
    /// SQL as in C#. Never negated: there the two would differ.
    pub(super) fn one_of(
        &mut self,
        node: Node<'t>,
        table: &Table,
        of: &str,
    ) -> Option<Cond<Bound>> {
        let (list, "Contains", arguments) = self.method_call(node)? else {
            return None;
        };
        let [mut asked] = arguments[..] else {
            return None;
        };
        // `x.Column!` and `x.Column.Value` are the column.
        if asked.kind() == "postfix_unary_expression" && syntax::operator_token(asked) == "!" {
            asked = asked.named_child(0)?;
        }
        if self.property(asked, table, of).is_none()
            && asked
                .child_by_field_name("name")
                .is_some_and(|n| text(self.file, n) == "Value")
        {
            asked = asked.child_by_field_name("expression")?;
        }
        let field = self.property(asked, table, of)?;
        // A list of the row is not a value of the body.
        walk(list)
            .into_iter()
            .all(|n| n.kind() != "identifier" || text(self.file, n) != of)
            .then_some(())?;
        // A project's own `Contains` could be the one C# calls.
        let own = self
            .file
            .project
            .files
            .iter()
            .any(|file| file.symbols.iter().any(|s| s.name == "Contains"));
        (!own && (!self.saves() || self.edit_open())).then_some(())?;
        let dialect = self.file.project.facts()?.dialect();
        let wanted = match field.cs.as_str() {
            "string" => Ty::Str,
            "int" => Ty::Int("i32"),
            "long" => Ty::Int("i64"),
            "Guid" => Ty::Guid,
            _ => return None,
        };
        // A `varchar` column of SQL Server: what EF sends there for text outside the
        // column's code page was not compared, so there is no rule.
        (dialect != Dialect::SqlServer || !field.varchar).then_some(())?;
        let cast = match (dialect, field.cs.as_str()) {
            (Dialect::SqlServer, "string") => "nvarchar(max)",
            (Dialect::SqlServer, "int") => "int",
            (Dialect::SqlServer, "long") => "bigint",
            (Dialect::SqlServer, "Guid") => "uniqueidentifier",
            (_, "int") => "::int4",
            (_, "long") => "::int8",
            (_, "Guid") => "::uuid",
            _ => "",
        };
        let (code, Ty::Vec(item) | Ty::Set(item)) = self.place(list)? else {
            return None;
        };
        (*item == wanted).then_some(())?;
        let values = match (dialect, &wanted) {
            // EF keeps a Guid as upper-case text on SQLite.
            (Dialect::Sqlite, Ty::Guid) => format!(
                "{code}.iter().map(|conv_id| crate::conv_db::guid_text(*conv_id)).collect::<Vec<_>>()"
            ),
            (Dialect::Postgres | Dialect::SqlServer, Ty::Guid) => {
                format!("{code}.iter().map(ToString::to_string).collect::<Vec<_>>()")
            }
            _ => code,
        };
        Some(Cond::In {
            column: field.column.clone(),
            value: Bound {
                code: format!("serde_json::json!(&({values})).to_string()"),
                val: "Text",
                kind: "Plain",
            },
            cast,
        })
    }

    /// The list a query gave, as the set where `ToHashSetAsync` ended it.
    pub(super) fn as_set(&mut self, node: Node<'t>, (code, ty): Value) -> Option<Value> {
        let Some((_, "ToHashSetAsync", arguments)) = self.method_call(node) else {
            return Some((code, ty));
        };
        let Ty::Vec(item) = ty else { return None };
        // No comparer, and no method of the project's own with the name.
        let own = self
            .file
            .project
            .files
            .iter()
            .any(|file| file.symbols.iter().any(|s| s.name == "ToHashSetAsync"));
        let value = matches!(*item, Ty::Str | Ty::Int(_) | Ty::Guid);
        (self.edit_open() && !own && arguments.is_empty() && value).then_some(())?;
        Some((
            format!("({code}).into_iter().collect::<std::collections::HashSet<_>>()"),
            Ty::Set(item),
        ))
    }

    /// Whether the body declares `name` once, as a set with the default
    /// comparer, and never gives it another one.
    fn default_set(&self, name: &str) -> bool {
        let nodes = walk(self.function);
        let declared: Vec<Node<'t>> = nodes
            .iter()
            .copied()
            .filter(|n| {
                n.kind() == "variable_declarator"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == name)
            })
            .collect();
        let [only] = declared[..] else { return false };
        let assigned = nodes.iter().any(|n| {
            matches!(n.kind(), "assignment_expression" | "argument")
                && match n.kind() {
                    "argument" => {
                        let written = text(self.file, *n);
                        written.starts_with("ref ") || written.starts_with("out ")
                    }
                    _ => true,
                }
                && n.named_child(0)
                    .is_some_and(|l| text(self.file, l).ends_with(name))
        });
        let Some(value) = children(only).into_iter().nth(1) else {
            return false;
        };
        let written = syntax::canonical(value, &self.file.source.text);
        let empty = (written.starts_with("new HashSet<") || written.starts_with("new("))
            && written.ends_with("()");
        let read = value.kind() == "await_expression"
            && value
                .named_child(0)
                .and_then(|v| self.method_call(v))
                .is_some_and(|(_, name, _)| name == "ToHashSetAsync");
        !assigned && (empty || read)
    }

    /// `x => !set.Contains(x)`: the rows of a list of strings the set does not
    /// hold. The item code, `None` for every other lambda.
    pub(super) fn absent_code(
        &mut self,
        list: &str,
        item: &Ty,
        lambda: Node<'t>,
    ) -> Option<String> {
        (self.edit_open() && *item == Ty::Str).then_some(())?;
        let (of, body) = self.lambda(lambda)?;
        (!self.locals.contains_key(of)).then_some(())?;
        (body.kind() == "prefix_unary_expression" && syntax::operator_token(body) == "!")
            .then_some(())?;
        let (set, "Contains", arguments) = self.method_call(body.named_child(0)?)? else {
            return None;
        };
        let [only] = arguments[..] else { return None };
        (text(self.file, only) == of && set.kind() == "identifier").then_some(())?;
        let written = text(self.file, set);
        self.default_set(written).then_some(())?;
        let (code, ty) = self.place(set)?;
        matches!(ty, Ty::Set(ref t) if **t == Ty::Str).then_some(())?;
        let name = ident(of);
        Some(format!(
            "{{ let conv_list = {list}; let mut conv_out = Vec::new(); for {name} in conv_list {{ if !{code}.contains(&{name}) {{ conv_out.push({name}); }} }} conv_out }}"
        ))
    }
}
