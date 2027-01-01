//! Read queries on a `DbSet` (row 2905), and `Select(..).ToList()` on a list
//! the body holds. A step, a condition or a type that is not known here gives
//! `None`: the whole body is then a hole and the old app serves it.

use tree_sitter::Node;

use super::{Tx, Ty, Value, children, syntax, text, walk};
use crate::csharp::data::query::{self, Compare, Cond, Field, Piece, Select, Table, Terminal};
use crate::csharp::rules::body;
use crate::csharp::rules::types::Kind;
pub(super) use include::Included;

pub(super) mod built;
mod include;
#[cfg(test)]
mod tests;

/// One `.name(arguments)` of a chain.
pub(super) struct Step<'t> {
    name: String,
    arguments: Vec<Node<'t>>,
    /// The member a step of a chain read in place names; its lambda is in
    /// another file.
    member: Option<String>,
}

/// A value of the body bound to the statement.
#[derive(Clone, Debug)]
pub(super) struct Bound {
    pub(super) code: String,
    /// The `Val` variant.
    pub(super) val: &'static str,
    pub(super) kind: &'static str,
}

/// A `DbSet` of a context the body holds.
pub(super) struct SetOf {
    pub context: String,
    pub entity: Ty,
    pub table: Table,
}

/// The `Val` variant of a column type that can be compared, and the Rust type.
fn bindable(cs: &str) -> Option<(&'static str, Ty)> {
    match cs {
        "int" => Some(("Int", Ty::Int("i32"))),
        "long" => Some(("Long", Ty::Int("i64"))),
        "bool" => Some(("Bool", Ty::Bool)),
        "string" => Some(("Text", Ty::Str)),
        "Guid" => Some(("Guid", Ty::Guid)),
        _ => None,
    }
}

/// The reader of `conv_db::Row` for a column type, and the Rust type.
fn readable(cs: &str) -> Option<(&'static str, Ty)> {
    match cs {
        "double" => Some(("double", Ty::Float("f64"))),
        "decimal" => Some(("decimal", Ty::Decimal)),
        "DateTime" => Some(("utc", Ty::DateTime)),
        "byte[]" => Some(("blob", Ty::Vec(Box::new(Ty::Int("u8"))))),
        _ => bindable(cs).map(|(val, ty)| {
            let reader = match val {
                "Int" => "int",
                "Long" => "long",
                "Bool" => "bool",
                "Text" => "text",
                _ => "guid",
            };
            (reader, ty)
        }),
    }
}

const FAILED: &str = ".map_err(|_| AppError::internal(\"DbException\"))?";

/// Where a chain starts.
struct Read<'t> {
    /// How the context is written.
    context: String,
    id: conv_core::model::SymbolId,
    /// The expression of the source that stands for the context.
    holder: Node<'t>,
    element: String,
    steps: Vec<Step<'t>>,
}

/// A projection into an object: its class, columns and literal.
type Shaped = (Ty, Vec<String>, String);

/// Whether every row `condition` keeps has a value in `column`.
fn never_null(condition: &Cond<Bound>, column: &str) -> bool {
    match condition {
        Cond::Null(of, false) => of == column,
        Cond::And(a, b) => never_null(a, column) || never_null(b, column),
        _ => false,
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// Root and steps of `a.B(..).C(..)`, also through `a?.B(..)`.
    fn dotted(&self, node: Node<'t>) -> Option<(Option<Node<'t>>, Vec<Step<'t>>)> {
        match node.kind() {
            "invocation_expression" => {
                let function = node.child_by_field_name("function")?;
                let (root, mut steps) = match function.kind() {
                    "member_access_expression" => {
                        self.dotted(function.child_by_field_name("expression")?)?
                    }
                    "member_binding_expression" => (None, Vec::new()),
                    _ => return Some((Some(node), Vec::new())),
                };
                let name = function.child_by_field_name("name")?;
                steps.push(Step {
                    name: text(self.file, name).to_owned(),
                    arguments: self.arguments(node)?,
                    member: None,
                });
                Some((root, steps))
            }
            "conditional_access_expression" => {
                let condition = node.child_by_field_name("condition")?;
                let rest = children(node).into_iter().last()?;
                let (root, mut steps) = self.dotted(condition)?;
                let (None, after) = self.dotted(rest)? else {
                    return None;
                };
                steps.extend(after);
                Some((root, steps))
            }
            _ => Some((Some(node), Vec::new())),
        }
    }

    /// The parameter and body of `x => ..`.
    pub(super) fn lambda(&self, node: Node<'t>) -> Option<(&'f str, Node<'t>)> {
        (node.kind() == "lambda_expression").then_some(())?;
        let parameters = node.child_by_field_name("parameters")?;
        let name = match parameters.kind() {
            "parameter_list" => match children(parameters).as_slice() {
                [only] => only.child_by_field_name("name")?,
                _ => return None,
            },
            _ => parameters,
        };
        Some((text(self.file, name), node.child_by_field_name("body")?))
    }

    /// `x.Name` of the lambda's own `x`.
    pub(super) fn property<'x>(
        &self,
        node: Node<'t>,
        table: &'x Table,
        of: &str,
    ) -> Option<&'x Field> {
        (node.kind() == "member_access_expression").then_some(())?;
        let target = node.child_by_field_name("expression")?;
        (text(self.file, target) == of).then_some(())?;
        let name = text(self.file, node.child_by_field_name("name")?);
        table
            .fields
            .iter()
            .find(|f| f.property == name && f.refused.is_none())
    }

    fn condition(&mut self, node: Node<'t>, table: &Table, of: &str) -> Option<Cond<Bound>> {
        if let Some(found) = self.related(node, table) {
            return Some(found);
        }
        if let Some(found) = self.of_value(node, of) {
            return Some(found);
        }
        match node.kind() {
            "invocation_expression" => self.one_of(node, table, of),
            "parenthesized_expression" => self.condition(node.named_child(0)?, table, of),
            "member_access_expression" => {
                let field = self.property(node, table, of)?;
                (field.cs == "bool" && !field.nullable)
                    .then(|| Cond::Flag(field.column.clone(), true))
            }
            "prefix_unary_expression" => {
                (syntax::operator_token(node) == "!").then_some(())?;
                match self.condition(node.named_child(0)?, table, of)? {
                    Cond::Flag(column, wanted) => Some(Cond::Flag(column, !wanted)),
                    Cond::Null(column, null) => Some(Cond::Null(column, !null)),
                    Cond::With {
                        column,
                        nullable,
                        op,
                        value,
                        optional,
                    } => Some(Cond::With {
                        column,
                        nullable,
                        op: op.not()?,
                        value,
                        optional,
                    }),
                    Cond::Exists {
                        not,
                        from,
                        alias,
                        on,
                        wheres,
                        column: None,
                    } => Some(Cond::Exists {
                        not: !not,
                        from,
                        alias,
                        on,
                        wheres,
                        column: None,
                    }),
                    Cond::And(..)
                    | Cond::Or(..)
                    | Cond::Bound(..)
                    | Cond::In { .. }
                    | Cond::Exists { .. }
                    | Cond::Same { .. } => None,
                }
            }
            "binary_expression" => {
                let left = node.child_by_field_name("left")?;
                let right = node.child_by_field_name("right")?;
                let operator = syntax::operator_token(node);
                if operator == "&&" || operator == "||" {
                    let a = Box::new(self.condition(left, table, of)?);
                    let b = Box::new(self.condition(right, table, of)?);
                    return Some(if operator == "&&" {
                        Cond::And(a, b)
                    } else {
                        Cond::Or(a, b)
                    });
                }
                let op = match operator {
                    "==" => Compare::Equal,
                    "!=" => Compare::Unequal,
                    "<" => Compare::Less,
                    "<=" => Compare::LessOrEqual,
                    ">" => Compare::Greater,
                    ">=" => Compare::GreaterOrEqual,
                    _ => return None,
                };
                let (field, value, op) = match self.property(left, table, of) {
                    Some(field) => (field, right, op),
                    None => (self.property(right, table, of)?, left, op.turned()),
                };
                // The other side must be a value of the body, not of the row.
                if walk(value)
                    .into_iter()
                    .any(|n| n.kind() == "identifier" && text(self.file, n) == of)
                {
                    return None;
                }
                if value.kind() == "null_literal" {
                    return match op {
                        Compare::Equal => Some(Cond::Null(field.column.clone(), true)),
                        Compare::Unequal => Some(Cond::Null(field.column.clone(), false)),
                        _ => None,
                    };
                }
                let (val, wanted) = bindable(&field.cs)?;
                let ordered =
                    matches!(op, Compare::Equal | Compare::Unequal) || matches!(wanted, Ty::Int(_));
                ordered.then_some(())?;
                let (code, ty) = self.expr(value, Some(&wanted))?;
                let optional = match ty {
                    Ty::Option(ref inner) if **inner == wanted => true,
                    ref plain if *plain == wanted => false,
                    _ => return None,
                };
                let code = if ty.is_copy() {
                    code
                } else {
                    format!("{code}.clone()")
                };
                let kind = if field.varchar { "Varchar" } else { "Plain" };
                Some(Cond::With {
                    column: field.column.clone(),
                    nullable: field.nullable,
                    op,
                    value: Bound { code, val, kind },
                    optional,
                })
            }
            _ => None,
        }
    }

    /// `id.HasValue`, `!id.HasValue`, `id == null`: nothing of the row is read.
    fn of_value(&mut self, node: Node<'t>, of: &str) -> Option<Cond<Bound>> {
        let asked = match node.kind() {
            "prefix_unary_expression" => node.named_child(0)?,
            _ => node,
        };
        let asked = match asked.kind() {
            "member_access_expression" => {
                text(self.file, asked.child_by_field_name("name")?) == "HasValue"
            }
            "binary_expression" => asked.child_by_field_name("right")?.kind() == "null_literal",
            _ => false,
        };
        let row = walk(node)
            .into_iter()
            .any(|n| n.kind() == "identifier" && text(self.file, n) == of);
        (asked && !row).then_some(())?;
        let (code, ty) = self.expr(node, Some(&Ty::Bool))?;
        (ty == Ty::Bool).then_some(())?;
        Some(Cond::Bound(Bound {
            code,
            val: "Bool",
            kind: "Plain",
        }))
    }

    /// The struct literal that reads one row, and the columns it reads.
    pub(super) fn entity(&mut self, class: &Ty, table: &Table) -> Option<(Vec<String>, String)> {
        self.entity_at(class, table, 0, &[])
    }

    /// As `entity`, with the columns from `start` on and the navigation
    /// properties of `given` filled.
    fn entity_at(
        &mut self,
        class: &Ty,
        table: &Table,
        start: usize,
        given: &[(String, String)],
    ) -> Option<(Vec<String>, String)> {
        let project = &self.file.project;
        let Ty::Class(id) = class else { return None };
        let symbol = project.symbol(id)?;
        let plain = project.kind(symbol) == Kind::Data
            && project
                .members(id)
                .iter()
                .all(|m| m.kind != conv_core::model::SymbolKind::Constructor);
        plain.then_some(())?;
        let fields = project.fields(symbol);
        let mut columns = Vec::new();
        let mut values = Vec::new();
        for column in &table.fields {
            // A column with no property is not part of the object.
            let Some(field) = fields.iter().find(|f| f.source == column.property) else {
                let declared = project
                    .members(id)
                    .iter()
                    .any(|m| m.name == column.property);
                if declared {
                    return None;
                }
                if self.shadow {
                    columns.push(column.column.clone());
                }
                continue;
            };
            column.refused.is_none().then_some(())?;
            let value = read(column, field.ty.as_ref()?, start + columns.len())?;
            values.push(format!("{}: {value}", field.name));
            columns.push(column.column.clone());
        }
        for field in &fields {
            if table.fields.iter().any(|c| c.property == field.source) {
                continue;
            }
            let ty = field.ty.as_ref()?;
            let value = match given.iter().find(|(name, _)| *name == field.source) {
                Some((_, code)) => code.clone(),
                None => body::field_default(self.file, symbol, field.symbol, ty)?,
            };
            values.push(format!("{}: {value}", field.name));
        }
        let name = self.rust(class);
        Some((columns, format!("{name} {{ {} }}", values.join(", "))))
    }

    /// `context.Set` of a context this body holds.
    pub(super) fn dbset_of(&mut self, node: Node<'t>) -> Option<SetOf> {
        let holder = node.child_by_field_name("expression")?;
        let (context, Ty::Shared(id)) = self.named(holder)? else {
            return None;
        };
        self.file.project.is_context(&id).then_some(())?;
        let class = self.file.project.symbol(&id)?;
        let set = text(self.file, node.child_by_field_name("name")?);
        let written = self
            .file
            .project
            .members(&id)
            .iter()
            .find(|m| m.name == set)?
            .type_name
            .as_deref()?;
        let element = written.strip_prefix("DbSet<")?.strip_suffix('>')?;
        let entity = self.file.project.ty(element, Some(class))?;
        let simple = element.rsplit('.').next().unwrap_or(element);
        let table = self.file.project.facts()?.table(simple).ok()?.clone();
        Some(SetOf {
            context,
            entity,
            table,
        })
    }

    /// `FindAsync` of a string key: the tracked object of that key, or the row
    /// the database has, tracked from now on.
    pub(super) fn found_by_key(&mut self, set: &SetOf, key: &str) -> Option<String> {
        let dialect = self.file.project.facts()?.dialect();
        let table = &set.table;
        let [column] = &table.key[..] else {
            return None;
        };
        let field = table.fields.iter().find(|f| &f.column == column)?;
        let (columns, literal) = self.entity(&set.entity, table)?;
        let select: Select<Bound> = Select {
            wheres: vec![Cond::With {
                column: field.column.clone(),
                nullable: false,
                op: Compare::Equal,
                value: Bound {
                    code: key.to_owned(),
                    val: "Text",
                    kind: if field.varchar { "Varchar" } else { "Plain" },
                },
                optional: false,
            }],
            order: Vec::new(),
            skip: None,
            take: None,
            columns,
            terminal: Terminal::FirstOrDefault,
        };
        let context = &set.context;
        let fetch = statement(context, &query::sql(dialect, table, &select));
        let attach = self.attach_row(table, &select.columns, context, FAILED)?;
        let model = self.model_of(table, &select.columns)?;
        let name = self.rust(&set.entity);
        Some(format!(
            "{{ let conv_key = [crate::conv_db::Val::Text(Some({key}))]; let conv_held = {context}.tracker().find::<{name}>({model}, &conv_key); match conv_held {{ Some(conv_row) => Some(conv_row), None => {{ {fetch} let conv_found = conv_rows.iter().map(|conv_row| -> crate::conv_db::DbResult<{name}> {{ Ok({literal}) }}).collect::<crate::conv_db::DbResult<Vec<_>>>(){FAILED}; {attach}conv_found }} }} }}"
        ))
    }

    /// `FindAsync` in a body that saves nothing: the tracked object of that
    /// key, or the row the database has. EF asks no global filter of a tracked
    /// object; an entity with a filter is refused before this.
    fn find_by_key(
        &mut self,
        context: &str,
        entity: &Ty,
        table: &Table,
        arguments: &[Node<'t>],
    ) -> Option<Value> {
        // A later tracked query would get this object, not its own row.
        (!self.saves() && self.tracked == 0).then_some(())?;
        let values = self.key_values(arguments)?;
        (!values.is_empty() && values.len() == table.key.len()).then_some(())?;
        let dialect = self.file.project.facts()?.dialect();
        let (mut lets, mut key, mut wheres) = (String::new(), Vec::new(), Vec::new());
        for (at, (value, column)) in values.into_iter().zip(&table.key).enumerate() {
            let field = table.fields.iter().find(|f| &f.column == column)?;
            let (val, wanted) = bindable(&field.cs)?;
            // EF throws for a value of another type, and gives null for null.
            let (code, ty) = self.expr(value, Some(&wanted))?;
            (ty == wanted).then_some(())?;
            let clone = if wanted.is_copy() { "" } else { ".clone()" };
            let local = format!("conv_id{at}");
            lets.push_str(&format!("let {local} = {code}{clone}; "));
            key.push(format!("crate::conv_db::Val::{val}(Some({local}{clone}))"));
            wheres.push(Cond::With {
                column: field.column.clone(),
                nullable: false,
                op: Compare::Equal,
                value: Bound {
                    code: format!("{local}{clone}"),
                    val,
                    kind: if field.varchar { "Varchar" } else { "Plain" },
                },
                optional: false,
            });
        }
        let (columns, literal) = self.entity(entity, table)?;
        let model = self.model_of(table, &columns)?;
        let select: Select<Bound> = Select {
            wheres,
            order: Vec::new(),
            skip: None,
            take: None,
            columns,
            terminal: Terminal::FirstOrDefault,
        };
        let fetch = statement(context, &query::sql(dialect, table, &select));
        let name = self.rust(entity);
        self.tracked += 1;
        let code = format!(
            "{{ {lets}let conv_key = [{}]; let conv_held = {context}.tracker().find::<{name}>({model}, &conv_key); match conv_held {{ Some(conv_row) => Some(conv_row), None => {{ {fetch} conv_rows.iter().map(|conv_row| -> crate::conv_db::DbResult<{name}> {{ Ok({literal}) }}).collect::<crate::conv_db::DbResult<Vec<_>>>(){FAILED}.into_iter().next() }} }} }}",
            key.join(", ")
        );
        Some((code, Ty::Option(Box::new(entity.clone()))))
    }

    /// The key values of `FindAsync(a, b)` or of `FindAsync([a, b], token)`. A
    /// token after bare values would be one more key value: EF throws.
    fn key_values(&self, arguments: &[Node<'t>]) -> Option<Vec<Node<'t>>> {
        let (first, rest) = arguments.split_first()?;
        let listed = match first.kind() {
            "collection_expression" => Some(children(*first)),
            "array_creation_expression" => {
                let written = text(self.file, first.child_by_field_name("type")?);
                (written.replace(' ', "") == "object[]").then_some(())?;
                Some(children(children(*first).into_iter().last()?))
            }
            _ => None,
        };
        let Some(listed) = listed else {
            return (!arguments.iter().any(|a| self.is_token(*a))).then(|| arguments.to_vec());
        };
        let token = match rest {
            [] => true,
            [only] => self.is_token(*only),
            _ => false,
        };
        token.then_some(())?;
        listed
            .into_iter()
            .map(|one| match one.kind() {
                "expression_element" => one.named_child(0),
                "spread_element" => None,
                _ => Some(one),
            })
            .collect()
    }

    /// The context and set a chain starts at: `context.Items`, `context.Set<T>()`,
    /// or a method of a repository that only gives such a query, whose own
    /// steps then come first.
    fn read_of(&mut self, root: Node<'t>, mut steps: Vec<Step<'t>>) -> Option<Read<'t>> {
        let first = steps.first()?;
        let (holder, context, id, set) = if let Some((context, Ty::Shared(id))) = self.named(root)
            && self.file.project.is_context(&id)
        {
            // `context.Set<T>()`, unless the context has its own `Set`.
            (first.name.starts_with("Set<") && first.arguments.is_empty()).then_some(())?;
            let own = self.file.project.members(&id);
            own.iter().all(|m| m.name != "Set").then_some(())?;
            let set = steps.remove(0).name;
            (root, context, id, set)
        } else if let Some((receiver, class)) = self.shared(root) {
            let project = &self.file.project;
            let class = project.symbol(&class)?;
            let given = project
                .facts()?
                .given
                .iter()
                .find(|g| g.class == class.name && g.method == first.name)?
                .clone();
            // A body that saves follows its rows: not through a repository.
            (!self.saves()).then_some(())?;
            // The lambda the caller gives, which the method hands to its query.
            let asked = match (given.asked, first.arguments.as_slice()) {
                (None, []) => None,
                (Some(at), [one]) => Some((at, *one)),
                (Some(at), [one, token]) if self.is_token(*token) => Some((at, *one)),
                _ => return None,
            };
            if let Some((_, one)) = asked {
                // A stored or built expression says nothing about its test.
                self.lambda(one)?;
                (steps.len() == 1).then_some(())?;
            }
            let fields = project.fields(class);
            let field = fields.iter().find(|f| f.source == given.holder)?;
            let Ty::Shared(id) = field.ty.as_ref()? else {
                return None;
            };
            project.is_context(id).then_some(())?;
            let before = given
                .steps
                .iter()
                .enumerate()
                .map(|(at, (name, member))| Step {
                    name: name.clone(),
                    arguments: asked
                        .filter(|(asked, _)| *asked == at)
                        .map(|(_, one)| vec![one])
                        .unwrap_or_default(),
                    member: member.clone(),
                });
            steps.splice(0..1, before);
            let context = format!("{receiver}.{}", field.name);
            let (id, set) = (id.clone(), given.set);
            let element = self.element_of(&id, &set)?;
            (element == given.element).then_some(())?;
            (root, context, id, set)
        } else {
            (root.kind() == "member_access_expression").then_some(())?;
            let holder = root.child_by_field_name("expression")?;
            let (context, Ty::Shared(id)) = self.named(holder)? else {
                return None;
            };
            self.file.project.is_context(&id).then_some(())?;
            let set = text(self.file, root.child_by_field_name("name")?).to_owned();
            (holder, context, id, set)
        };
        let element = self.element_of(&id, &set)?;
        Some(Read {
            context,
            id,
            holder,
            element,
            steps,
        })
    }

    /// The class of the rows of `Items` or `Set<Item>` of a context.
    fn element_of(&self, context: &conv_core::model::SymbolId, set: &str) -> Option<String> {
        let project = &self.file.project;
        if let Some(element) = set.strip_prefix("Set<") {
            let element = element.strip_suffix('>')?;
            let simple = element.rsplit('.').next().unwrap_or(element);
            let name = &project.symbol(context)?.name;
            let table = project.facts()?.table(simple).ok()?;
            return (table.context == *name).then(|| element.to_owned());
        }
        let written = project
            .members(context)
            .iter()
            .find(|m| m.name == set)?
            .type_name
            .as_deref()?;
        Some(
            written
                .strip_prefix("DbSet<")?
                .strip_suffix('>')?
                .to_owned(),
        )
    }

    /// The object `x => new Dto(x.A, x.B)` or `x => new Dto { A = x.A }` makes
    /// of a row: its columns and the literal that reads them.
    fn shape(&mut self, node: Node<'t>, table: &Table, of: &str) -> Option<Shaped> {
        matches!(node.kind(), "object_creation_expression").then_some(())?;
        let written = text(self.file, node.child_by_field_name("type")?);
        let class = self.file.project.ty(written, Some(self.owner))?;
        let Ty::Class(id) = &class else { return None };
        let project = &self.file.project;
        let symbol = project.symbol(id)?;
        (project.kind(symbol) == Kind::Data).then_some(())?;
        let fields = project.fields(symbol);
        // (the field, the expression that fills it)
        let mut given: Vec<(usize, Node<'t>)> = Vec::new();
        let arguments = node.child_by_field_name("arguments").map(children);
        match (arguments, node.child_by_field_name("initializer")) {
            (Some(arguments), None) if !arguments.is_empty() => {
                // A record of its parameters and nothing else.
                (symbol.kind == conv_core::model::SymbolKind::Record).then_some(())?;
                project.members(id).is_empty().then_some(())?;
                (fields.len() == arguments.len() && fields.iter().all(|f| f.symbol.is_none()))
                    .then_some(())?;
                for (at, argument) in arguments.into_iter().enumerate() {
                    (argument.child_count() == 1).then_some(())?;
                    given.push((at, argument.named_child(0)?));
                }
            }
            (arguments, Some(initializer)) if arguments.as_ref().is_none_or(Vec::is_empty) => {
                project
                    .members(id)
                    .iter()
                    .all(|m| m.kind != conv_core::model::SymbolKind::Constructor)
                    .then_some(())?;
                for one in children(initializer) {
                    (one.kind() == "assignment_expression").then_some(())?;
                    let left = text(self.file, one.child_by_field_name("left")?);
                    let at = fields.iter().position(|f| f.source == left)?;
                    given.iter().all(|(other, _)| *other != at).then_some(())?;
                    given.push((at, one.child_by_field_name("right")?));
                }
            }
            _ => return None,
        }
        let mut columns = Vec::new();
        let mut values: Vec<Option<String>> = vec![None; fields.len()];
        for (at, value) in given {
            let column = self.property(value, table, of)?;
            values[at] = Some(read(column, fields[at].ty.as_ref()?, columns.len())?);
            columns.push(column.column.clone());
        }
        let mut literal = Vec::new();
        for (field, value) in fields.iter().zip(values) {
            let value = match value {
                Some(value) => value,
                None => body::field_default(self.file, symbol, field.symbol, field.ty.as_ref()?)?,
            };
            literal.push(format!("{}: {value}", field.name));
        }
        let name = self.rust(&class);
        let literal = format!("{name} {{ {} }}", literal.join(", "));
        Some((class, columns, literal))
    }

    /// `await context.Set.Where(..)...ToListAsync(token)`.
    pub(super) fn query(&mut self, node: Node<'t>) -> Option<Value> {
        let value = self.listed_query(node)?;
        self.as_set(node, value)
    }

    fn listed_query(&mut self, node: Node<'t>) -> Option<Value> {
        let (root, steps) = self.dotted(node)?;
        let root = root?;
        if root.kind() == "identifier" && self.built.contains_key(text(self.file, root)) {
            return self.built_query(text(self.file, root), &steps);
        }
        let Read {
            context,
            id,
            holder,
            element,
            steps,
        } = self.read_of(root, steps)?;
        let class = self.file.project.symbol(&id)?;
        let element = element.as_str();
        let entity = self.file.project.ty(element, Some(class))?;
        let facts = self.file.project.facts()?;
        let dialect = facts.dialect();
        let simple = element.rsplit('.').next().unwrap_or(element);
        let mut table = facts.table(simple).ok()?.clone();
        // A row that only the writes see needs no kind for its dates.
        let or_default = steps
            .last()
            .is_some_and(|s| s.name.ends_with("OrDefaultAsync"));
        let row = self.row_read(node, or_default);
        if let Some(row) = row {
            self.unshown_dates(text(self.file, row), &mut table);
        }

        if let [only] = steps.as_slice()
            && only.name == "FindAsync"
        {
            return self.find_by_key(&context, &entity, &table, &only.arguments);
        }

        let (terminal, steps) = steps.split_last()?;
        let steps = self.in_place(steps, simple)?;
        let mut select: Select<Bound> = Select {
            wheres: Vec::new(),
            order: Vec::new(),
            skip: None,
            take: None,
            columns: Vec::new(),
            terminal: match terminal.name.as_str() {
                "ToListAsync" | "ToHashSetAsync" => Terminal::List,
                "AnyAsync" => Terminal::Any,
                "CountAsync" => Terminal::Count,
                "FirstAsync" => Terminal::First,
                "FirstOrDefaultAsync" => Terminal::FirstOrDefault,
                "SingleAsync" => Terminal::Single,
                "SingleOrDefaultAsync" => Terminal::SingleOrDefault,
                _ => return None,
            },
        };
        let mut included: Vec<Included> = Vec::new();
        // A tracked graph also needs the foreign keys no property holds.
        let sessions = self.saves()
            && steps
                .iter()
                .all(|s| s.name != "ThenInclude" && s.name != "AsNoTracking")
            && matches!(terminal.name.as_str(), "FirstOrDefaultAsync" | "FirstAsync");
        let session = match self.row_read(node, false) {
            Some(local) if sessions => {
                let (holder, local) = (text(self.file, holder), text(self.file, local));
                self.session_read(holder, local)?
            }
            _ => false,
        };
        self.shadow = session
            || self.saves()
                && steps.iter().any(|s| s.name == "Include")
                && steps.iter().all(|s| s.name != "AsNoTracking");
        let mut projected: Option<&Field> = None;
        let mut shaped: Option<Shaped> = None;
        let mut tracked = true;
        let mut forgiven = false;
        for step in &steps {
            let paged = select.skip.is_some() || select.take.is_some();
            // Nothing but the terminal stands after a projection.
            (projected.is_none() && shaped.is_none()).then_some(())?;
            match (step.name.as_str(), step.arguments.as_slice()) {
                ("AsNoTracking", []) => tracked = false,
                (name @ ("Include" | "ThenInclude"), _) => {
                    let then = name == "ThenInclude";
                    let property = self.named_member(step)?;
                    self.include(&mut included, &table, &property, then)?;
                }
                ("Where", [only]) if !paged => {
                    let (of, body) = self.lambda(*only)?;
                    select.wheres.push(self.condition(body, &table, of)?);
                }
                (name @ ("OrderBy" | "OrderByDescending" | "ThenBy" | "ThenByDescending"), _)
                    if !paged && name.starts_with("Then") != select.order.is_empty() =>
                {
                    let property = self.named_member(step)?;
                    let field = table
                        .fields
                        .iter()
                        .find(|f| f.property == property && f.refused.is_none())?;
                    query::comparable(dialect, &field.cs, true).then_some(())?;
                    select
                        .order
                        .push((field.column.clone(), name.ends_with("Descending")));
                }
                // Without an order the rows are the engine's choice, as with
                // the statement EF sends (row 3039): the report says so.
                ("Skip", [only]) if !paged => {
                    if select.order.is_empty() {
                        self.codes.insert("BE-W024");
                    }
                    select.skip = Some(self.count(*only)?);
                }
                ("Take", [only]) if select.take.is_none() => {
                    if select.order.is_empty() {
                        self.codes.insert("BE-W024");
                    }
                    select.take = Some(self.count(*only)?);
                }
                ("Select", [only]) => {
                    let (of, body) = self.lambda(*only)?;
                    if body.kind() == "object_creation_expression" {
                        shaped = Some(self.shape(body, &table, of)?);
                        continue;
                    }
                    // `x.M!` checks nothing: only where the query keeps
                    // no row without `M`, and then the value is never null.
                    let asserted = body.kind() == "postfix_unary_expression"
                        && syntax::operator_token(body) == "!";
                    let body = if asserted { body.named_child(0)? } else { body };
                    let field = self.property(body, &table, of)?;
                    if asserted {
                        self.edit_open().then_some(())?;
                        select
                            .wheres
                            .iter()
                            .any(|w| never_null(w, &field.column))
                            .then_some(())?;
                        forgiven = true;
                    }
                    let name = field.property.clone();
                    projected = table.fields.iter().find(|f| f.property == name);
                }
                _ => return None,
            }
        }

        // The token handed in is left out; any other name could be a condition.
        let mut rest = terminal.arguments.as_slice();
        if let [before @ .., last] = rest
            && self.is_token(*last)
        {
            rest = before;
        }
        let paged = select.skip.is_some() || select.take.is_some();
        match rest {
            [] => {}
            [only]
                if select.terminal != Terminal::List
                    && !paged
                    && projected.is_none()
                    && shaped.is_none() =>
            {
                let (of, body) = self.lambda(*only)?;
                select.wheres.push(self.condition(body, &table, of)?);
            }
            _ => return None,
        }
        let counted = matches!(select.terminal, Terminal::Any | Terminal::Count);
        (!counted || !paged).then_some(())?;
        let one = matches!(
            select.terminal,
            Terminal::First
                | Terminal::Single
                | Terminal::FirstOrDefault
                | Terminal::SingleOrDefault
        );
        // EF's `Skip` or `Take` below a `First` is a statement inside another.
        (!one || !paged).then_some(())?;
        let or_default = matches!(
            select.terminal,
            Terminal::FirstOrDefault | Terminal::SingleOrDefault
        );

        // In a body that saves, a tracked row must be one the writes follow:
        // one row, read into a local, and nothing added before it.
        if tracked && !counted && projected.is_none() && shaped.is_none() && self.saves() {
            (one && (row.is_some() || session)).then_some(())?;
            self.loaded = true;
        }

        let mut graph_of: Option<Vec<String>> = None;
        let (item, reader) = if counted {
            (Ty::Unit, String::new())
        } else if !included.is_empty() {
            (projected.is_none() && shaped.is_none()).then_some(())?;
            if tracked {
                (session || self.tracked == 0).then_some(())?;
                self.tracked += 1;
            }
            let holder = text(self.file, holder);
            self.fixed_up(&entity, &table, &included, tracked, node, holder)?;
            let (columns, _) = self.entity(&entity, &table)?;
            graph_of = (tracked && self.saves() && !session).then(|| columns.clone());
            select.columns = columns;
            (entity.clone(), String::new())
        } else if let Some((class, columns, literal)) = shaped {
            select.columns = columns;
            (class, literal)
        } else if let Some(column) = projected {
            // The default of a value that is not there is not `null`.
            (!or_default).then_some(())?;
            let fields = self.file.project.fields(match &entity {
                Ty::Class(id) => self.file.project.symbol(id)?,
                _ => return None,
            });
            let ty = fields
                .iter()
                .find(|f| f.source == column.property)?
                .ty
                .clone()?;
            let ty = match ty {
                Ty::Option(inner) if forgiven => *inner,
                ty => ty,
            };
            select.columns.push(column.column.clone());
            let value = read(column, &ty, 0)?;
            (ty, value)
        } else {
            let (columns, literal) = self.entity(&entity, &table)?;
            select.columns = columns;
            if tracked {
                // EF hands a later query the object it tracks, not the row.
                (session || self.tracked == 0).then_some(())?;
                self.tracked += 1;
            }
            (entity.clone(), literal)
        };

        let pieces = if included.is_empty() {
            query::sql(dialect, &table, &select)
        } else {
            (!counted).then_some(())?;
            let joins: Vec<_> = included.iter().map(Included::join).collect();
            query::joined(dialect, &table, &select, &joins)
        };
        let fetch = statement(&context, &pieces);
        if select.terminal == Terminal::Count {
            let code = format!(
                "{{ {fetch} let conv_row = conv_rows.first(){}; crate::conv_db::required(conv_row.int(0){FAILED}, 0){FAILED} }}",
                ".ok_or_else(|| AppError::internal(\"DbException\"))?"
            );
            return Some((code, Ty::Int("i32")));
        }
        if select.terminal == Terminal::Any {
            let code = format!(
                "{{ {fetch} let conv_row = conv_rows.first().ok_or_else(|| AppError::internal(\"DbException\"))?; conv_row.bool(0){FAILED} == Some(true) }}"
            );
            return Some((code, Ty::Bool));
        }
        let name = self.rust(&item);
        let rows = if included.is_empty() {
            format!(
                "conv_rows.iter().map(|conv_row| -> crate::conv_db::DbResult<{name}> {{ Ok({reader}) }}).collect::<crate::conv_db::DbResult<Vec<_>>>(){FAILED}"
            )
        } else {
            self.graph(&entity, &table, &included)?
        };
        if select.terminal == Terminal::List {
            let code = format!("{{ {fetch} {rows} }}");
            return Some((code, Ty::Vec(Box::new(item))));
        }
        let none = "AppError::internal(\"InvalidOperationException\")";
        let two = if matches!(
            select.terminal,
            Terminal::Single | Terminal::SingleOrDefault
        ) {
            format!("if conv_found.len() > 1 {{ return Err({none}); }} ")
        } else {
            String::new()
        };
        let (last, ty) = if or_default {
            (
                "conv_found.into_iter().next()".to_owned(),
                Ty::Option(Box::new(item)),
            )
        } else {
            (
                format!("conv_found.into_iter().next().ok_or_else(|| {none})?"),
                item,
            )
        };
        let tracked_row = if session {
            self.attach_row(&table, &select.columns, &context, FAILED)?
        } else {
            String::new()
        };
        // The change tracker takes the rows of the graph a save may write.
        let attach = match &graph_of {
            Some(columns) => {
                let local = text(self.file, row?);
                self.attach_graph(
                    (&entity, &table, columns),
                    &included,
                    text(self.file, holder),
                    &context,
                    local,
                    node,
                    FAILED,
                )?
            }
            None => String::new(),
        };
        Some((
            format!("{{ {fetch} {attach}let conv_found = {rows}; {tracked_row}{two}{last} }}"),
            ty,
        ))
    }

    /// `x.Member` of the step's one lambda.
    fn named_member(&self, step: &Step<'t>) -> Option<String> {
        if let Some(member) = &step.member {
            return Some(member.clone());
        }
        let [only] = step.arguments.as_slice() else {
            return None;
        };
        let (of, body) = self.lambda(*only)?;
        (body.kind() == "member_access_expression").then_some(())?;
        (text(self.file, body.child_by_field_name("expression")?) == of).then_some(())?;
        Some(text(self.file, body.child_by_field_name("name")?).to_owned())
    }

    /// The steps, with each call of a chain of the project replaced by the
    /// chain's own steps.
    fn in_place(&self, steps: &[Step<'t>], element: &str) -> Option<Vec<Step<'t>>> {
        let chains = &self.file.project.facts()?.chains;
        let mut out = Vec::new();
        for (at, step) in steps.iter().enumerate() {
            let found = chains
                .iter()
                .find(|c| c.name == step.name && c.element == element && step.arguments.is_empty());
            let Some(chain) = found else {
                out.push(Step {
                    name: step.name.clone(),
                    arguments: step.arguments.clone(),
                    member: step.member.clone(),
                });
                continue;
            };
            (!chain.set_only || at == 0).then_some(())?;
            out.extend(chain.steps.iter().map(|(name, member)| Step {
                name: name.clone(),
                arguments: Vec::new(),
                member: member.clone(),
            }));
        }
        Some(out)
    }

    /// A parameter of this function written as `CancellationToken`.
    pub(super) fn is_token(&self, node: Node<'t>) -> bool {
        node.kind() == "identifier"
            && walk(self.function).into_iter().any(|n| {
                n.kind() == "parameter"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == text(self.file, node))
                    && n.child_by_field_name("type").is_some_and(|c| {
                        text(self.file, c)
                            .trim_end_matches('?')
                            .ends_with("CancellationToken")
                    })
            })
    }

    /// The number of `Skip` or `Take`.
    fn count(&mut self, node: Node<'t>) -> Option<Bound> {
        let (code, ty) = self.expr(node, Some(&Ty::Int("i32")))?;
        (ty == Ty::Int("i32")).then_some(Bound {
            code,
            val: "Int",
            kind: "Plain",
        })
    }

    /// `list.Any(x => test)` on a list the body holds.
    pub(super) fn any(&mut self, node: Node<'t>) -> Option<Value> {
        let (root, steps) = self.dotted(node)?;
        let [step] = steps.as_slice() else {
            return None;
        };
        let [only] = step.arguments.as_slice() else {
            return None;
        };
        (step.name == "Any").then_some(())?;
        let (list, Ty::Vec(item)) = self.place(root?)? else {
            return None;
        };
        let (of, body) = self.lambda(*only)?;
        (!self.locals.contains_key(of)).then_some(())?;
        let name = crate::rustgen::ident(of);
        self.declare(of, name.clone(), (*item).clone(), false);
        let found = self.expr(body, Some(&Ty::Bool));
        self.locals.remove(of);
        let (test, Ty::Bool) = found? else {
            return None;
        };
        // The closure gives a `bool`: nothing in it may fail or wait.
        (!test.contains('?') && !test.contains(".await")).then_some(())?;
        Some((format!("{list}.iter().any(|{name}| {test})"), Ty::Bool))
    }

    /// `list?.Count ?? 0`: a list of an entity is never `null` in the
    /// generated code, and an empty one counts 0 too.
    pub(super) fn counted_or_zero(&mut self, node: Node<'t>) -> Option<Value> {
        (syntax::operator_token(node) == "??").then_some(())?;
        (text(self.file, node.child_by_field_name("right")?) == "0").then_some(())?;
        let left = node.child_by_field_name("left")?;
        (left.kind() == "conditional_access_expression").then_some(())?;
        let condition = left.child_by_field_name("condition")?;
        let rest = children(left).into_iter().last()?;
        (rest.kind() == "member_binding_expression").then_some(())?;
        (text(self.file, rest.child_by_field_name("name")?) == "Count").then_some(())?;
        let (list, Ty::Vec(_)) = self.place(condition)? else {
            return None;
        };
        Some((format!("({list}.len() as i32)"), Ty::Int("i32")))
    }

    /// `[.. list.Where(x => x.M is not null).Select(x => x.M!)]` on a list the
    /// body holds: the values that are there, in the list's order.
    pub(super) fn gathered(&mut self, node: Node<'t>) -> Option<Value> {
        let [spread] = children(node)[..] else {
            return None;
        };
        // The grammar puts each element in a wrapper.
        let spread = match spread.kind() {
            "collection_element" => spread.named_child(0)?,
            _ => spread,
        };
        (spread.kind() == "spread_element").then_some(())?;
        let (root, steps) = self.dotted(spread.named_child(0)?)?;
        let [wanted, select] = steps.as_slice() else {
            return None;
        };
        let ([test], [value]) = (wanted.arguments.as_slice(), select.arguments.as_slice()) else {
            return None;
        };
        (wanted.name == "Where" && select.name == "Select").then_some(())?;
        let (list, Ty::Vec(item)) = self.place(root?)? else {
            return None;
        };
        let (of, test) = self.lambda(*test)?;
        let written = syntax::canonical(test, &self.file.source.text);
        let tested = written
            .strip_suffix(" is not null")
            .or_else(|| written.strip_suffix("!=null"))?
            .strip_prefix(of)?
            .strip_prefix('.')?;
        let (other, value) = self.lambda(*value)?;
        let value = syntax::canonical(value, &self.file.source.text);
        (value.trim_end_matches('!') == format!("{other}.{tested}")).then_some(())?;
        let Ty::Class(id) = &*item else { return None };
        let symbol = self.file.project.symbol(id)?;
        let field = self
            .file
            .project
            .fields(symbol)
            .into_iter()
            .find(|f| f.source == tested)?;
        let Ty::Option(inner) = field.ty? else {
            return None;
        };
        let name = field.name;
        Some((
            format!(
                "{list}.iter().filter_map(|conv_item| conv_item.{name}.clone()).collect::<Vec<_>>()"
            ),
            Ty::Vec(inner),
        ))
    }

    /// `v.HasValue` of a local `int?` and the like, and `v.Value` where
    /// [`Self::present_and`] has found it there.
    pub(super) fn present(&mut self, node: Node<'t>) -> Option<Value> {
        if let Some(found) = self.locals.get(text(self.file, node)) {
            return Some((found.name.clone(), found.ty.clone()));
        }
        (text(self.file, node.child_by_field_name("name")?) == "HasValue").then_some(())?;
        let target = node.child_by_field_name("expression")?;
        let local = self.locals.get(text(self.file, target))?;
        matches!(&local.ty, Ty::Option(inner) if inner.is_value())
            .then(|| (format!("{}.is_some()", local.name), Ty::Bool))
    }

    /// `v.HasValue && test`: `test` reads `v.Value` only when it is there.
    pub(super) fn present_and(&mut self, node: Node<'t>) -> Option<Value> {
        (syntax::operator_token(node) == "&&").then_some(())?;
        let left = node.child_by_field_name("left")?;
        (left.kind() == "member_access_expression").then_some(())?;
        (text(self.file, left.child_by_field_name("name")?) == "HasValue").then_some(())?;
        let source = text(self.file, left.child_by_field_name("expression")?);
        let local = self.locals.get(source)?;
        let Ty::Option(inner) = &local.ty else {
            return None;
        };
        inner.is_value().then_some(())?;
        let (held, inner) = (local.name.clone(), (**inner).clone());
        let value = format!("{source}.Value");
        let outer = self.locals.clone();
        self.declare(&value, "conv_present".to_owned(), inner, false);
        let found = self.expr(node.child_by_field_name("right")?, Some(&Ty::Bool));
        self.locals = outer;
        let (test, Ty::Bool) = found? else {
            return None;
        };
        // The closure gives a `bool`: nothing in it may fail or wait.
        (!test.contains('?') && !test.contains(".await")).then_some(())?;
        Some((
            format!("{held}.is_some_and(|conv_present| {test})"),
            Ty::Bool,
        ))
    }

    /// `list.Select(x => ..).ToList()` on a list the body holds.
    pub(super) fn mapped(&mut self, node: Node<'t>) -> Option<Value> {
        let (root, steps) = self.dotted(node)?;
        let [select, last] = steps.as_slice() else {
            return None;
        };
        let ([only], []) = (select.arguments.as_slice(), last.arguments.as_slice()) else {
            return None;
        };
        (select.name == "Select" && last.name == "ToList").then_some(())?;
        let (list, Ty::Vec(item)) = self.place(root?)? else {
            return None;
        };
        let (of, body) = self.lambda(*only)?;
        (!self.locals.contains_key(of)).then_some(())?;
        // The closure is not `async`.
        walk(body)
            .into_iter()
            .all(|n| n.kind() != "await_expression")
            .then_some(())?;
        self.declare(of, crate::rustgen::ident(of), (*item).clone(), false);
        let found = self.expr(body, None);
        self.locals.remove(of);
        let (value, ty) = found?;
        let name = crate::rustgen::ident(of);
        Some((
            format!(
                "{list}.clone().into_iter().map(|{name}| -> AppResult<_> {{ Ok({value}) }}).collect::<AppResult<Vec<_>>>()?"
            ),
            Ty::Vec(Box::new(ty)),
        ))
    }

    /// `rows?.Select(..).ToList() ?? new List<T>()` where `rows` is the list a
    /// query gave: it is never `null`, so neither `?.` nor `??` does anything.
    pub(super) fn never_null(&mut self, node: Node<'t>) -> Option<Value> {
        (syntax::operator_token(node) == "??").then_some(())?;
        let left = node.child_by_field_name("left")?;
        let right = node.child_by_field_name("right")?;
        let empty = matches!(
            right.kind(),
            "object_creation_expression" | "implicit_object_creation_expression"
        ) && text(self.file, right).ends_with("()");
        empty.then_some(())?;
        let (root, _) = self.dotted(left)?;
        let name = text(self.file, root?);
        let declared: Vec<_> = walk(self.function)
            .into_iter()
            .filter(|n| {
                n.kind() == "variable_declarator"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == name)
            })
            .collect();
        let assigned = walk(self.function).into_iter().any(|n| {
            n.kind() == "assignment_expression"
                && n.child_by_field_name("left")
                    .is_some_and(|l| text(self.file, l) == name)
        });
        let queried = matches!(declared.as_slice(), [one]
            if text(self.file, *one).contains(".ToListAsync("));
        (queried && !assigned).then_some(())?;
        self.mapped(left)
    }
}

/// The value of column number `at` for a field of type `ty`.
fn read(column: &Field, ty: &Ty, at: usize) -> Option<String> {
    let (reader, wanted) = readable(&column.cs)?;
    let get = format!("conv_row.{reader}({at})?");
    match ty {
        Ty::Option(inner) if **inner == wanted => Some(get),
        // A `null` in the column has no place in the field.
        plain if *plain == wanted && !column.nullable => {
            Some(format!("crate::conv_db::required({get}, {at})?"))
        }
        _ => None,
    }
}

/// The statements that bind the values and read the rows into `conv_rows`.
fn statement(context: &str, pieces: &[Piece<Bound>]) -> String {
    let run = |sql: &str, values: &str| {
        format!("let conv_rows = {context}.fetch({sql}, {values}).await{FAILED};")
    };
    if let [Piece::Text(only)] = pieces {
        return run(&format!("{only:?}"), "&[]");
    }
    let mut out = String::from(
        "let mut conv_sql = String::new(); let mut conv_values: Vec<crate::conv_db::Val> = Vec::new(); ",
    );
    let guarded = pieces.iter().any(|p| matches!(p, Piece::When(..)));
    if guarded {
        out.push_str("let mut conv_sep = \" WHERE \"; ");
    }
    write(&mut out, pieces);
    if guarded {
        out.push_str("let _ = conv_sep; ");
    }
    out + &run("&conv_sql", "&conv_values")
}

fn write(out: &mut String, pieces: &[Piece<Bound>]) {
    let bind = |out: &mut String, bound: &Bound, value: &str| {
        out.push_str(&format!(
            "conv_values.push(crate::conv_db::Val::{}(Some({value}))); conv_sql.push_str(&crate::conv_db::param(conv_values.len(), crate::conv_db::Kind::{})); ",
            bound.val, bound.kind
        ));
    };
    for piece in pieces {
        match piece {
            Piece::Text(text) if text.is_empty() => {}
            Piece::Text(text) => out.push_str(&format!("conv_sql.push_str({text:?}); ")),
            Piece::Value(bound) => bind(out, bound, &bound.code),
            Piece::When(taken, pieces) => {
                out.push_str(&format!(
                    "if {taken} {{ conv_sql.push_str(conv_sep); conv_sep = \" AND \"; "
                ));
                write(out, pieces);
                out.push_str("} ");
            }
            Piece::Optional(bound, absent, present) => {
                out.push_str(&format!("match {} {{ Some(conv_value) => {{ ", bound.code));
                for piece in present {
                    match piece {
                        Piece::Value(bound) => bind(out, bound, "conv_value"),
                        other => write(out, std::slice::from_ref(other)),
                    }
                }
                out.push_str(&format!("}} None => conv_sql.push_str({absent:?}), }} "));
            }
        }
    }
}
