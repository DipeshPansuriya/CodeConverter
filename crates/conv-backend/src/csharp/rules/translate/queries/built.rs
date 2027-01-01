//! A query held in a local, narrowed by `q = q.Where(..)` and then counted or
//! projected (row 2919). Each step that is taken keeps its values; the text is
//! put together where the query runs, from fixed parts only.

use tree_sitter::Node;

use super::{Bound, FAILED, Step, Table, Tx, Ty, bindable, read, statement, text, walk};
use crate::csharp::data::query::{self, Cond, Link};
use crate::csharp::data::shape::{self, Item, Shape, Side};
use crate::csharp::rules::body;
use crate::csharp::rules::types::Kind;

use super::Value;

/// The query a local holds.
#[derive(Clone)]
pub(in crate::csharp::rules::translate) struct Built {
    context: String,
    id: conv_core::model::SymbolId,
    table: Table,
    /// The variable of each step taken so far, its values and its condition.
    steps: Vec<(String, Vec<String>, Cond<Bound>)>,
}

/// A row a lambda names: its name, table and alias in the SQL.
#[derive(Clone)]
pub(in crate::csharp::rules::translate) struct Row {
    pub(super) name: String,
    pub(super) table: Table,
    pub(super) alias: String,
}

fn root_alias(table: &Table) -> String {
    table
        .name
        .chars()
        .next()
        .map_or_else(|| "t".to_owned(), |c| c.to_lowercase().collect())
}

/// Puts the name of a kept value where the condition had the code of it.
fn keep(cond: &mut Cond<Bound>, slot: &str, values: &mut Vec<String>) {
    fn kept(bound: &mut Bound, slot: &str, values: &mut Vec<String>) {
        let name = format!("{slot}_{}", values.len());
        values.push(std::mem::take(&mut bound.code));
        bound.code = if bound.val == "Text" {
            format!("{name}.clone()")
        } else {
            format!("*{name}")
        };
    }
    match cond {
        Cond::And(a, b) | Cond::Or(a, b) => {
            keep(a, slot, values);
            keep(b, slot, values);
        }
        Cond::With { value, .. } | Cond::In { value, .. } | Cond::Bound(value) => {
            kept(value, slot, values)
        }
        Cond::Exists { wheres, column, .. } => {
            for inner in wheres {
                keep(inner, slot, values);
            }
            if let Some((_, value, _)) = column {
                kept(value, slot, values);
            }
        }
        Cond::Flag(..) | Cond::Null(..) | Cond::Same { .. } => {}
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    fn joined_table(&self, class: &str) -> Option<Table> {
        self.file.project.facts()?.table(class).ok().cloned()
    }

    fn quoted_table(&self, table: &Table) -> Option<String> {
        let dialect = self.file.project.facts()?.dialect();
        Some(query::from_table(dialect, table))
    }

    /// `x.Name` where `x` is a row and `Name` a navigation of it.
    fn navigation_of(&self, node: Node<'t>) -> Option<(Row, Link)> {
        (node.kind() == "member_access_expression").then_some(())?;
        let target = text(self.file, node.child_by_field_name("expression")?);
        let row = self.rows.iter().find(|r| r.name == target)?.clone();
        let name = text(self.file, node.child_by_field_name("name")?);
        let link = row.table.links.iter().find(|l| l.property == name)?.clone();
        Some((row, link))
    }

    /// The rows of a navigation of a row, or of a `DbSet` of the context,
    /// that pass `test`.
    fn exists(&mut self, source: Node<'t>, test: Option<Node<'t>>) -> Option<Cond<Bound>> {
        (!self.rows.is_empty()).then_some(())?;
        let (table, on) = match self.navigation_of(source) {
            Some((outer, link)) => {
                let table = self.joined_table(&link.class)?;
                let on = link
                    .on
                    .iter()
                    .map(|(here, there)| (there.clone(), outer.alias.clone(), here.clone()))
                    .collect();
                (table, on)
            }
            None => {
                let holder = source.child_by_field_name("expression")?;
                let (_, Ty::Shared(id)) = self.named(holder)? else {
                    return None;
                };
                let set = text(self.file, source.child_by_field_name("name")?);
                let element = self.set_of(&id, set)?;
                (self.joined_table(&element)?, Vec::new())
            }
        };
        let alias = format!("r{}", self.rows.len());
        let mut wheres = Vec::new();
        if let Some(test) = test {
            let (of, body) = self.lambda(test)?;
            self.rows.push(Row {
                name: of.to_owned(),
                table: table.clone(),
                alias: alias.clone(),
            });
            let found = self.condition(body, &table, of);
            self.rows.pop();
            wheres.push(found?);
        }
        Some(Cond::Exists {
            not: false,
            from: self.quoted_table(&table)?,
            alias,
            on,
            wheres,
            column: None,
        })
    }

    /// The class of the entity of a `DbSet` member of a context.
    fn set_of(&self, id: &conv_core::model::SymbolId, set: &str) -> Option<String> {
        self.file.project.is_context(id).then_some(())?;
        let written = self
            .file
            .project
            .members(id)
            .iter()
            .find(|m| m.name == set)?
            .type_name
            .as_deref()?;
        let element = written.strip_prefix("DbSet<")?.strip_suffix('>')?;
        Some(element.rsplit('.').next().unwrap_or(element).to_owned())
    }

    /// The conditions that reach into another table.
    pub(super) fn related(&mut self, node: Node<'t>, table: &Table) -> Option<Cond<Bound>> {
        (!self.rows.is_empty()).then_some(())?;
        if node.kind() == "invocation_expression" {
            let function = node.child_by_field_name("function")?;
            (function.kind() == "member_access_expression").then_some(())?;
            (text(self.file, function.child_by_field_name("name")?) == "Any").then_some(())?;
            let test = match self.arguments(node)?.as_slice() {
                [] => None,
                [only] => Some(*only),
                _ => return None,
            };
            return self.exists(function.child_by_field_name("expression")?, test);
        }
        (node.kind() == "binary_expression").then_some(())?;
        let operator = crate::csharp::syntax::operator_token(node);
        matches!(operator, "==" | "!=").then_some(())?;
        let left = node.child_by_field_name("left")?;
        let right = node.child_by_field_name("right")?;
        // `x.Author != null`
        if right.kind() == "null_literal" {
            let (_, link) = self.navigation_of(left)?;
            (!link.many).then_some(())?;
            let found = self.exists(left, None)?;
            return Some(match (found, operator) {
                (
                    Cond::Exists {
                        from,
                        alias,
                        on,
                        wheres,
                        column,
                        ..
                    },
                    "==",
                ) => Cond::Exists {
                    not: true,
                    from,
                    alias,
                    on,
                    wheres,
                    column,
                },
                (found, _) => found,
            });
        }
        (operator == "==").then_some(())?;
        // `x.Author.Username == value`
        let through = |side: Node<'t>| -> Option<(Node<'t>, Link, String)> {
            (side.kind() == "member_access_expression").then_some(())?;
            let target = side.child_by_field_name("expression")?;
            let (_, link) = self.navigation_of(target)?;
            let name = text(self.file, side.child_by_field_name("name")?);
            (!link.many).then_some((target, link, name.to_owned()))
        };
        let current = |side: Node<'t>| -> Option<&query::Field> {
            let of = self.rows.last()?;
            self.property(side, table, &of.name)
        };
        // `y.TargetId == x.Author.PersonId`: the column of another row.
        for (mine, other) in [(left, right), (right, left)] {
            let (Some(field), Some((_, link, name))) = (current(mine), through(other)) else {
                continue;
            };
            let field = field.clone();
            // `null == null` is true in C# and not in SQL.
            (!field.nullable).then_some(())?;
            let there = self.joined_table(&link.class)?;
            let wanted = there
                .fields
                .iter()
                .find(|f| f.property == name && f.refused.is_none() && f.cs == field.cs)?;
            let (row, _) = self.navigation_of(other.child_by_field_name("expression")?)?;
            let alias = format!("r{}", self.rows.len());
            let on = link
                .on
                .iter()
                .map(|(here, key)| (key.clone(), row.alias.clone(), here.clone()))
                .collect();
            return Some(Cond::Same {
                column: field.column,
                select: wanted.column.clone(),
                from: self.quoted_table(&there)?,
                alias,
                on,
            });
        }
        let (side, value) = match through(left) {
            Some(_) => (left, right),
            None => (right, left),
        };
        let (target, link, name) = through(side)?;
        let there = self.joined_table(&link.class)?;
        let field = there
            .fields
            .iter()
            .find(|f| f.property == name && f.refused.is_none())?
            .clone();
        let (val, wanted) = bindable(&field.cs)?;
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
        match self.exists(target, None)? {
            Cond::Exists {
                not,
                from,
                alias,
                on,
                wheres,
                ..
            } => Some(Cond::Exists {
                not,
                from,
                alias,
                on,
                wheres,
                column: Some((field.column, Bound { code, val, kind }, optional)),
            }),
            _ => None,
        }
    }

    /// A value of a step is read where the query runs: it must not change.
    fn settled(&self, lambda: Node<'t>) -> bool {
        let used: Vec<&str> = walk(lambda)
            .into_iter()
            .filter(|n| n.kind() == "identifier")
            .map(|n| text(self.file, n))
            .collect();
        !walk(self.function).into_iter().any(|n| {
            n.kind() == "assignment_expression"
                // `new T { Name = .. }` names a member, not a value of the body.
                && n.parent()
                    .is_none_or(|p| p.kind() != "initializer_expression")
                && n.child_by_field_name("left")
                    .is_some_and(|l| used.contains(&body::root_name(self.file, l)))
        })
    }

    /// One `Where` of a built query: the variable, its values and condition.
    fn step(
        &mut self,
        slot: &str,
        table: &Table,
        step: &Step<'t>,
    ) -> Option<(String, Vec<String>, Cond<Bound>)> {
        let [only] = step.arguments.as_slice() else {
            return None;
        };
        (step.name == "Where" && self.settled(*only)).then_some(())?;
        let (of, body) = self.lambda(*only)?;
        self.rows = vec![Row {
            name: of.to_owned(),
            table: table.clone(),
            alias: root_alias(table),
        }];
        let found = self.condition(body, table, of);
        self.rows.clear();
        let mut cond = found?;
        let mut values = Vec::new();
        keep(&mut cond, slot, &mut values);
        Some((slot.to_owned(), values, cond))
    }

    fn narrowings(&self, name: &str) -> Vec<Node<'t>> {
        walk(self.function)
            .into_iter()
            .filter(|n| {
                n.kind() == "assignment_expression"
                    && n.child_by_field_name("left")
                        .is_some_and(|l| text(self.file, l) == name)
            })
            .collect()
    }

    /// `var q = context.Set.AsNoTracking();`
    pub(in crate::csharp::rules::translate) fn built_declare(
        &mut self,
        node: Node<'t>,
        indent: usize,
    ) -> Option<String> {
        let declarator = walk(node)
            .into_iter()
            .find(|n| n.kind() == "variable_declarator")?;
        let name = text(self.file, declarator.child_by_field_name("name")?);
        let value = super::children(declarator).into_iter().last()?;
        (value.kind() == "invocation_expression").then_some(())?;
        let (root, steps) = self.dotted(value)?;
        let root = root?;
        (root.kind() == "member_access_expression").then_some(())?;
        let holder = root.child_by_field_name("expression")?;
        let (context, Ty::Shared(id)) = self.named(holder)? else {
            return None;
        };
        let set = text(self.file, root.child_by_field_name("name")?);
        let element = self.set_of(&id, set)?;
        let table = self.joined_table(&element)?;
        let mut built = Built {
            context,
            id: self.file.project.symbol(&id)?.id.clone(),
            table: table.clone(),
            steps: Vec::new(),
        };
        let pad = " ".repeat(indent);
        let mut lines = String::new();
        for (at, step) in self.in_place(&steps, &element)?.iter().enumerate() {
            if step.name == "AsNoTracking" && step.arguments.is_empty() {
                continue;
            }
            let slot = format!("conv_{name}_at{at}");
            let made = self.step(&slot, &table, step)?;
            lines.push_str(&format!("{pad}let {slot} = {};\n", held(&made.1)));
            built.steps.push(made);
        }
        for (at, _) in self.narrowings(name).iter().enumerate() {
            lines.push_str(&format!("{pad}let mut conv_{name}_{at} = None;\n"));
        }
        self.built.insert(name.to_owned(), built);
        Some(lines)
    }

    /// `q = q.Where(x => ..);`
    pub(in crate::csharp::rules::translate) fn built_narrow(
        &mut self,
        node: Node<'t>,
        indent: usize,
    ) -> Option<String> {
        let name = text(self.file, node.child_by_field_name("left")?);
        let built = self.built.get(name)?.clone();
        (super::super::operator(self.file, node) == "=").then_some(())?;
        let (root, steps) = self.dotted(node.child_by_field_name("right")?)?;
        (text(self.file, root?) == name).then_some(())?;
        let [step] = steps.as_slice() else {
            return None;
        };
        let mut above = node.parent();
        while let Some(parent) = above.filter(|p| p.id() != self.function.id()) {
            // A step taken twice narrows twice.
            (!matches!(
                parent.kind(),
                "foreach_statement" | "for_statement" | "while_statement" | "do_statement"
            ))
            .then_some(())?;
            above = parent.parent();
        }
        // With no read after it the type of the kept values is not known.
        walk(self.function)
            .into_iter()
            .any(|n| {
                n.start_byte() >= node.end_byte()
                    && n.kind() == "member_access_expression"
                    && n.child_by_field_name("expression")
                        .is_some_and(|e| text(self.file, e) == name)
                    && n.child_by_field_name("name").is_some_and(|c| {
                        matches!(
                            text(self.file, c),
                            "CountAsync" | "OrderBy" | "OrderByDescending"
                        )
                    })
            })
            .then_some(())?;
        let at = self
            .narrowings(name)
            .iter()
            .position(|a| a.id() == node.id())?;
        let slot = format!("conv_{name}_{at}");
        let made = self.step(&slot, &built.table, step)?;
        let line = format!("{}{slot} = {};\n", " ".repeat(indent), held(&made.1));
        self.built.get_mut(name)?.steps.push(made);
        Some(line)
    }

    /// `await q.CountAsync(token)` and
    /// `await q.OrderBy(..).Skip(..).Take(..).Select(x => new T { .. }).ToListAsync(token)`.
    pub(super) fn built_query(&mut self, name: &str, steps: &[Step<'t>]) -> Option<Value> {
        let built = self.built.get(name)?.clone();
        let dialect = self.file.project.facts()?.dialect();
        let table = built.table.clone();
        let mut shape: Shape<Bound> = Shape {
            from: self.quoted_table(&table)?,
            alias: root_alias(&table),
            wheres: built
                .steps
                .iter()
                .map(|(slot, values, cond)| {
                    let names: Vec<String> =
                        (0..values.len()).map(|i| format!("{slot}_{i}")).collect();
                    (
                        format!("let Some({}) = &{slot}", pattern(&names)),
                        cond.clone(),
                    )
                })
                .collect(),
            order: Vec::new(),
            skip: None,
            take: None,
            joins: Vec::new(),
            items: Vec::new(),
            list: None,
            sort: Vec::new(),
        };
        let (terminal, steps) = steps.split_last()?;
        let token = match terminal.arguments.as_slice() {
            [] => true,
            [only] => self.is_token(*only),
            _ => false,
        };
        token.then_some(())?;
        if terminal.name == "CountAsync" && steps.is_empty() {
            let fetch = statement(&built.context, &shape::count(dialect, &shape));
            let code = format!(
                "{{ {fetch} let conv_row = conv_rows.first().ok_or_else(|| AppError::internal(\"DbException\"))?; crate::conv_db::required(conv_row.int(0){FAILED}, 0){FAILED} }}"
            );
            return Some((code, Ty::Int("i32")));
        }
        (terminal.name == "ToListAsync").then_some(())?;
        let (select, steps) = steps.split_last()?;
        for step in steps {
            let paged = shape.skip.is_some() || shape.take.is_some();
            match (step.name.as_str(), step.arguments.as_slice()) {
                (order @ ("OrderBy" | "OrderByDescending" | "ThenBy" | "ThenByDescending"), _)
                    if !paged && order.starts_with("Then") != shape.order.is_empty() =>
                {
                    let property = self.named_member(step)?;
                    let field = table
                        .fields
                        .iter()
                        .find(|f| f.property == property && f.refused.is_none())?;
                    query::comparable(dialect, &field.cs, true).then_some(())?;
                    shape
                        .order
                        .push((field.column.clone(), order.ends_with("Descending")));
                }
                ("Skip", [only]) if !paged && !shape.order.is_empty() => {
                    shape.skip = Some(self.count(*only)?);
                }
                ("Take", [only]) if shape.take.is_none() && !shape.order.is_empty() => {
                    shape.take = Some(self.count(*only)?);
                }
                _ => return None,
            }
        }
        (select.name == "Select" && !shape.order.is_empty()).then_some(())?;
        let [only] = select.arguments.as_slice() else {
            return None;
        };
        let (of, made) = self.lambda(*only)?;
        self.rows = vec![Row {
            name: of.to_owned(),
            table: table.clone(),
            alias: root_alias(&table),
        }];
        let mut list = None;
        let found = self.shaped(made, built_class(&built), &mut shape, &mut list);
        self.rows.clear();
        let (literal, item) = found?;
        // What tells one row from the next, and what the answer is sorted by.
        (!table.key.is_empty()).then_some(())?;
        let mut key = Vec::new();
        for (column, descending) in shape.order.clone() {
            let at = carried(&mut shape, &column);
            shape.sort.push((at, descending));
        }
        for column in &table.key {
            let at = carried(&mut shape, column);
            let field = table.fields.iter().find(|f| &f.column == column)?;
            let (reader, _) = super::readable(&field.cs)?;
            key.push(format!("conv_row.{reader}({at})?"));
            if !shape.sort.iter().any(|(i, _)| *i == at) {
                shape.sort.push((at, false));
            }
        }
        for side in shape.joins.clone() {
            let at = shape.items.len();
            shape
                .items
                .push(Item::Column(side.alias.clone(), side.on.0.clone()));
            shape.sort.push((at, false));
        }
        // The list hangs on an item of the limited rows.
        if let Some((side, _, _)) = &list {
            let mut side: Side = side.clone();
            let at = carried(&mut shape, &side.on.2);
            side.on.2 = format!("c{at}");
            shape.list = list.as_ref().map(|(_, read, _)| (side, read.clone()));
        }
        let fetch = statement(&built.context, &shape::list(dialect, &shape));
        let name = self.rust(&item);
        let rows = match &list {
            None => format!(
                "conv_rows.iter().map(|conv_row| -> crate::conv_db::DbResult<{name}> {{ Ok({literal}) }}).collect::<crate::conv_db::DbResult<Vec<_>>>(){FAILED}"
            ),
            Some((_, _, (field, reader))) => {
                let value = shape.items.len();
                let there = value + 1;
                let key = key.join(", ");
                format!(
                    "(|| -> crate::conv_db::DbResult<Vec<{name}>> {{ let mut conv_items: Vec<{name}> = Vec::new(); let mut conv_last = None; for conv_row in &conv_rows {{ let conv_key = Some(({key},)); if conv_last != conv_key {{ conv_items.push({literal}); conv_last = conv_key; }} if conv_row.{reader}({there})?.is_some() && let Some(conv_item) = conv_items.last_mut() {{ conv_item.{field}.push(crate::conv_db::required(conv_row.text({value})?, {value})?); }} }} Ok(conv_items) }})(){FAILED}"
                )
            }
        };
        Some((format!("{{ {fetch} {rows} }}"), Ty::Vec(Box::new(item))))
    }

    /// `new T { .. }` of a projection: the struct literal that reads one row.
    fn shaped(
        &mut self,
        node: Node<'t>,
        context: &conv_core::model::SymbolId,
        shape: &mut Shape<Bound>,
        list: &mut Option<Listed>,
    ) -> Option<(String, Ty)> {
        (node.kind() == "object_creation_expression").then_some(())?;
        node.child_by_field_name("arguments")
            .is_none_or(|a| super::children(a).is_empty())
            .then_some(())?;
        let written = text(self.file, node.child_by_field_name("type")?);
        let owner = self.file.project.symbol(context)?;
        let class = self
            .file
            .project
            .ty(written, Some(self.owner))
            .or_else(|| self.file.project.ty(written, Some(owner)))?;
        let Ty::Class(id) = &class else { return None };
        let symbol = self.file.project.symbol(id)?;
        (self.file.project.kind(symbol) == Kind::Data
            && self
                .file
                .project
                .members(id)
                .iter()
                .all(|m| m.kind != conv_core::model::SymbolKind::Constructor))
        .then_some(())?;
        let fields = self.file.project.fields(symbol);
        let entries = node.child_by_field_name("initializer")?;
        let mut values = Vec::new();
        let mut set = Vec::new();
        for entry in super::children(entries) {
            (entry.kind() == "assignment_expression").then_some(())?;
            let property = text(self.file, entry.child_by_field_name("left")?);
            let field = fields.iter().find(|f| f.source == property)?;
            let ty = field.ty.clone()?;
            let value = entry.child_by_field_name("right")?;
            let code = self.shaped_member(value, &field.name, &ty, context, shape, list)?;
            values.push(format!("{}: {code}", field.name));
            set.push(property.to_owned());
        }
        for field in &fields {
            if set.contains(&field.source) {
                continue;
            }
            let ty = field.ty.as_ref()?;
            let value = body::field_default(self.file, symbol, field.symbol, ty)?;
            values.push(format!("{}: {value}", field.name));
        }
        let name = self.rust(&class);
        Some((format!("{name} {{ {} }}", values.join(", ")), class))
    }

    /// One member of a projection.
    fn shaped_member(
        &mut self,
        node: Node<'t>,
        field: &str,
        ty: &Ty,
        context: &conv_core::model::SymbolId,
        shape: &mut Shape<Bound>,
        list: &mut Option<Listed>,
    ) -> Option<String> {
        let root = self.rows.first()?.clone();
        let at = shape.items.len();
        match node.kind() {
            "member_access_expression" => {
                let target = node.child_by_field_name("expression")?;
                let property = text(self.file, node.child_by_field_name("name")?);
                // `x.ArticleFavorites.Count`
                if property == "Count"
                    && let Some((outer, link)) = self.navigation_of(target)
                {
                    (link.many && outer.name == root.name && *ty == Ty::Int("i32")).then_some(())?;
                    let rows = self.exists(target, None)?;
                    shape.items.push(Item::Count(rows));
                    return Some(format!(
                        "crate::conv_db::required(conv_row.int({at})?, {at})?"
                    ));
                }
                let (table, alias) = if text(self.file, target) == root.name {
                    (root.table.clone(), root.alias.clone())
                } else {
                    // A column of a joined row, read where the row is there.
                    let (_, link) = self.navigation_of(target)?;
                    let side = shape.joins.iter().find(|s| s.alias == link.property)?;
                    (self.joined_table(&link.class)?, side.alias.clone())
                };
                let column = table
                    .fields
                    .iter()
                    .find(|f| f.property == property && f.refused.is_none())?;
                shape.items.push(Item::Column(alias, column.column.clone()));
                read(column, ty, at)
            }
            "invocation_expression" => {
                let (source, steps) = self.listed(node)?;
                if let Some(steps) = steps {
                    // `x.ArticleTags.Select(y => y.TagId!).ToList()`
                    let (outer, link) = self.navigation_of(source)?;
                    (list.is_none() && link.many && outer.name == root.name).then_some(())?;
                    (*ty == Ty::Vec(Box::new(Ty::Str))).then_some(())?;
                    let table = self.joined_table(&link.class)?;
                    let (of, read) = self.lambda(steps)?;
                    let read = match read.kind() {
                        "postfix_unary_expression" => read.named_child(0)?,
                        _ => read,
                    };
                    let column = self.property(read, &table, of)?;
                    (column.cs == "string").then_some(())?;
                    let [(here, there)] = link.on.as_slice() else {
                        return None;
                    };
                    let (reader, _) =
                        super::readable(&table.fields.iter().find(|f| &f.column == there)?.cs)?;
                    let side = Side {
                        from: self.quoted_table(&table)?,
                        alias: "l".to_owned(),
                        on: (there.clone(), root.alias.clone(), here.clone()),
                    };
                    *list = Some((
                        side,
                        column.column.clone(),
                        (field.to_owned(), reader.to_owned()),
                    ));
                    return Some("Vec::new()".to_owned());
                }
                (*ty == Ty::Bool).then_some(())?;
                let found = self.related(node, &root.table)?;
                shape.items.push(Item::Exists(found));
                Some(format!("conv_row.bool({at})? == Some(true)"))
            }
            // `id != null && x.Favorites.Any(..)`
            "binary_expression" => {
                (crate::csharp::syntax::operator_token(node) == "&&").then_some(())?;
                let left = node.child_by_field_name("left")?;
                (left.kind() == "binary_expression"
                    && crate::csharp::syntax::operator_token(left) == "!=")
                    .then_some(())?;
                (left.child_by_field_name("right")?.kind() == "null_literal").then_some(())?;
                let tested = left.child_by_field_name("left")?;
                let (held, Ty::Option(_)) = self.place(tested)? else {
                    return None;
                };
                let right = self.shaped_member(
                    node.child_by_field_name("right")?,
                    field,
                    ty,
                    context,
                    shape,
                    list,
                )?;
                Some(format!("{held}.is_some() && {right}"))
            }
            // `x.Author == null ? null : new Profile { .. }`
            "conditional_expression" => {
                let test = node.child_by_field_name("condition")?;
                (test.kind() == "binary_expression"
                    && crate::csharp::syntax::operator_token(test) == "=="
                    && test.child_by_field_name("right")?.kind() == "null_literal"
                    && node.child_by_field_name("consequence")?.kind() == "null_literal")
                    .then_some(())?;
                let (outer, link) = self.navigation_of(test.child_by_field_name("left")?)?;
                let ([(here, there)], Ty::Option(inner)) = (link.on.as_slice(), ty) else {
                    return None;
                };
                (!link.many && outer.name == root.name).then_some(())?;
                (!shape.joins.iter().any(|s| s.alias == link.property)).then_some(())?;
                let table = self.joined_table(&link.class)?;
                let (reader, _) =
                    super::readable(&table.fields.iter().find(|f| &f.column == there)?.cs)?;
                shape.joins.push(Side {
                    from: self.quoted_table(&table)?,
                    alias: link.property.clone(),
                    on: (there.clone(), outer.alias.clone(), here.clone()),
                });
                let present = shape.items.len();
                shape
                    .items
                    .push(Item::Column(link.property.clone(), there.clone()));
                let other = node.child_by_field_name("alternative")?;
                let (literal, class) = self.shaped(other, context, shape, list)?;
                (class == **inner).then_some(())?;
                Some(format!(
                    "if conv_row.{reader}({present})?.is_some() {{ Some({literal}) }} else {{ None }}"
                ))
            }
            _ => None,
        }
    }

    /// `rows.Select(..).ToList()` gives `rows` and the lambda; any other call
    /// gives no lambda.
    fn listed(&self, node: Node<'t>) -> Option<(Node<'t>, Option<Node<'t>>)> {
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        if text(self.file, function.child_by_field_name("name")?) != "ToList" {
            return Some((node, None));
        }
        let select = function.child_by_field_name("expression")?;
        (select.kind() == "invocation_expression").then_some(())?;
        let inner = select.child_by_field_name("function")?;
        (inner.kind() == "member_access_expression"
            && text(self.file, inner.child_by_field_name("name")?) == "Select")
            .then_some(())?;
        let [only] = self.arguments(select)?[..] else {
            return None;
        };
        Some((inner.child_by_field_name("expression")?, Some(only)))
    }
}

/// The list of a projection: its join, the column, and the field and reader.
type Listed = (Side, String, (String, String));

fn built_class(built: &Built) -> &conv_core::model::SymbolId {
    &built.id
}

/// The number of the item that is this column of the root, added if not there.
fn carried(shape: &mut Shape<Bound>, column: &str) -> usize {
    let alias = shape.alias.clone();
    let found = shape
        .items
        .iter()
        .position(|i| matches!(i, Item::Column(a, c) if *a == alias && c == column));
    found.unwrap_or_else(|| {
        shape.items.push(Item::Column(alias, column.to_owned()));
        shape.items.len() - 1
    })
}

fn pattern(names: &[String]) -> String {
    let inner: String = names.iter().map(|n| format!("{n},")).collect();
    format!("({inner})")
}

/// `Some((a,b,))`: the values a step keeps.
fn held(values: &[String]) -> String {
    format!("Some({})", pattern(values))
}
