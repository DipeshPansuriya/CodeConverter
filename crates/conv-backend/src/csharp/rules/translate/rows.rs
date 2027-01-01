//! Lists of rows of a tracked collection (row 3014): a private static helper
//! that gives the new rows for the strings not in the collection, or the
//! tracked rows whose string is not in the list, and `AddRange`/`RemoveRange`
//! of such a list. The helper is taken only in the exact shape and is written
//! out where it is called. A list is held as the strings of its rows, and its
//! name is no local of the body: only `Count`, `Select` of that string and the
//! one `AddRange` or `RemoveRange` know it, so the two kinds never mix.

use tree_sitter::Node;

use conv_core::model::SymbolKind;

use super::tracker::{Graph, plain};
use super::{Tx, Ty, Value, children, operator, text, walk};
use crate::csharp::data::query::Table;
use crate::csharp::syntax;

/// The collection a tracked `Include` gave the root.
#[derive(Clone)]
pub(super) struct Loaded {
    pub(super) property: String,
    pub(super) class: Ty,
    pub(super) table: Table,
    /// Column of the root's key and of the rows' foreign key to it.
    pub(super) on: Vec<(String, String)>,
    pub(super) inverse: Option<String>,
}

#[derive(Clone)]
pub(super) struct Rows {
    source: String,
    name: String,
    /// New rows; else rows the query gave.
    new: bool,
    collection: Loaded,
    /// The key column that is no foreign key to the root: (column, property).
    key: (String, String),
    key_optional: bool,
    /// The call the list was made by.
    made: usize,
    used: bool,
}

/// What a helper of the taken shape does.
struct Helper {
    new: bool,
    distinct: bool,
    collection: Loaded,
    key: String,
    /// The members a new row is given.
    given: Option<(String, String, String)>,
}

/// Tokens, without what does not change the meaning here.
fn normalized(code: &str) -> Option<Vec<(String, usize)>> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for (token, line) in syntax::code(code)? {
        match token.as_str() {
            "?." => out.push((".".to_owned(), line)),
            "." if out.last().is_some_and(|t| t.0 == "?") => {
                out.pop();
                out.push((token, line));
            }
            "}" if out.last().is_some_and(|t| t.0 == ",") => {
                out.pop();
                out.push((token, line));
            }
            "null" if out.last().is_some_and(|t| t.0 == "is") => {
                out.pop();
                out.push(("==".to_owned(), line));
                out.push((token, line));
            }
            _ => out.push((token, line)),
        }
    }
    Some(out)
}

const LISTS: &[&str] = &["IEnumerable<string>", "string[]", "List<string>"];

/// The names of a helper that makes the missing rows.
fn made_shape(code: &[(String, usize)]) -> Option<std::collections::BTreeMap<String, String>> {
    let given = ["__Ref = __root", "__Fk = __root.__Id", "__Key = __k"];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for list in LISTS {
        for walked in ["__list.Distinct()", "__list"] {
            for order in orders {
                let set: Vec<&str> = order.iter().map(|at| given[*at]).collect();
                let shape = format!(
                    "static List<__T> __M(__R __root, {list} __list) {{ var __out = new List<__T>(); foreach (var __k in {walked}) {{ var __at = __root.__Nav.FirstOrDefault(__t => __t.__Key == __k); if (__at == null) {{ __at = new __T {{ {} }}; __out.Add(__at); }} }} return __out; }}",
                    set.join(", ")
                );
                if let Some(names) = shaped(code, &shape) {
                    let mut names = names;
                    if walked != "__list" {
                        names.insert("distinct".to_owned(), String::new());
                    }
                    return Some(names);
                }
            }
        }
    }
    None
}

/// The names of a helper that picks the rows to delete.
fn picked_shape(code: &[(String, usize)]) -> Option<std::collections::BTreeMap<String, String>> {
    LISTS.iter().find_map(|list| {
        let shape = format!(
            "static List<__T> __M(__R __root, {list} __list) {{ var __out = new List<__T>(); foreach (var __row in __root.__Nav) {{ var __at = __list.FirstOrDefault(__t => __t == __row.__Key); if (__at == null) {{ __out.Add(__row); }} }} return __out; }}"
        );
        shaped(code, &shape)
    })
}

fn shaped(
    code: &[(String, usize)],
    shape: &str,
) -> Option<std::collections::BTreeMap<String, String>> {
    let names = syntax::shaped(code, shape)?;
    Some(names.into_iter().map(|(k, v)| (k, v.0)).collect())
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// `var list = Helper(root, strings);` of the body, with the tracked root.
    /// The outer `None`: not a call of a helper of the taken shape.
    pub(super) fn rows_declared(
        &mut self,
        graph: &Graph,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        (node.kind() == "local_declaration_statement").then_some(())?;
        let body = self.function.child_by_field_name("body")?;
        (node.parent()?.id() == body.id()).then_some(())?;
        let declaration = children(node)
            .into_iter()
            .find(|n| n.kind() == "variable_declaration")?;
        (text(self.file, declaration.child_by_field_name("type")?) == "var").then_some(())?;
        let [_, one] = children(declaration)[..] else {
            return None;
        };
        let source = text(self.file, one.child_by_field_name("name")?);
        let call = children(one).into_iter().nth(1)?;
        (call.kind() == "invocation_expression").then_some(())?;
        let function = call.child_by_field_name("function")?;
        (function.kind() == "identifier").then_some(())?;
        let arguments = children(call.child_by_field_name("arguments")?);
        let [root, list] = arguments[..] else {
            return None;
        };
        // By value: `ref`, `out` and names are not taken.
        let value = |n: Node<'t>| (n.named_child_count() == 1).then(|| n.named_child(0))?;
        let (root, list) = (value(root)?, value(list)?);
        (text(self.file, root) == graph.root && list.kind() == "identifier").then_some(())?;
        (arguments[0].child_count() == 1 && arguments[1].child_count() == 1).then_some(())?;
        let helper = self.helper(graph, text(self.file, function))?;
        Some(self.rows_made(graph, helper, source, list, call.id(), indent))
    }

    fn helper(&self, graph: &Graph, name: &str) -> Option<Helper> {
        (!self.locals.contains_key(name) && self.field(name).is_none()).then_some(())?;
        let class = self.function.parent()?;
        // Another part may hold an overload C# prefers: `class_body` to class.
        let declared = class.parent()?;
        (!children(declared)
            .into_iter()
            .any(|c| c.kind() == "modifier" && text(self.file, c) == "partial"))
        .then_some(())?;
        let mut methods = children(class).into_iter().filter(|m| {
            m.kind() == "method_declaration"
                && m.child_by_field_name("name")
                    .is_some_and(|n| text(self.file, n) == name)
        });
        let method = methods.next()?;
        methods.next().is_none().then_some(())?;
        let written = text(self.file, method).trim_start();
        let written = written.strip_prefix("private ").unwrap_or(written);
        let code = normalized(written)?;
        let (names, new) = match made_shape(&code) {
            Some(names) => (names, true),
            None => (picked_shape(&code)?, false),
        };
        // A method or a type of the project may be what C# picks instead.
        let own = self.file.project.files.iter().any(|file| {
            file.symbols.iter().any(|s| {
                (s.kind == SymbolKind::Method && s.name == "FirstOrDefault")
                    // `List<T>` is not the project's `class List`.
                    || (s.name == "List" && !s.type_params.is_empty())
            })
        });
        (!own && self.linq_step("Distinct")).then_some(())?;
        let of = |key: &str| names.get(key).map(String::as_str);
        let collection = graph
            .loaded
            .iter()
            .find(|l| Some(l.property.as_str()) == of("__Nav"))?;
        let root = self.locals.get(&graph.root)?;
        let (Ty::Class(root_id) | Ty::Shared(root_id)) = &root.ty else {
            return None;
        };
        let project = &self.file.project;
        (of("__R") == Some(project.symbol(root_id)?.name.as_str())).then_some(())?;
        (of("__T") == Some(collection.table.class.as_str())).then_some(())?;
        let given = if new {
            let (nav, fk, id) = (of("__Ref")?, of("__Fk")?, of("__Id")?);
            Some((nav.to_owned(), fk.to_owned(), id.to_owned()))
        } else {
            None
        };
        Some(Helper {
            new,
            distinct: names.contains_key("distinct"),
            collection: collection.clone(),
            key: of("__Key")?.to_owned(),
            given,
        })
    }

    /// The rows are their key: the foreign key to the root and one string.
    fn rows_made(
        &mut self,
        graph: &Graph,
        helper: Helper,
        source: &str,
        list: Node<'t>,
        made: usize,
        indent: usize,
    ) -> Option<String> {
        self.edit_open().then_some(())?;
        (!self.locals.contains_key(source) && self.field(source).is_none()).then_some(())?;
        graph
            .rows
            .iter()
            .all(|r| r.source != source)
            .then_some(())?;
        // After an `AddRange` or `RemoveRange` EF's collection differs.
        graph.rows.iter().all(|r| !r.used).then_some(())?;
        self.file.project.facts()?;
        let collection = helper.collection;
        let table = &collection.table;
        let [(root_column, fk_column)] = &collection.on[..] else {
            return None;
        };
        (table.key.len() == 2 && table.key.contains(fk_column)).then_some(())?;
        let key_column = table.key.iter().find(|k| *k != fk_column)?.clone();
        let field = |column: &str| table.fields.iter().find(|f| f.column == column);
        let key = field(&key_column)?;
        (key.cs == "string" && key.refused.is_none() && key.property == helper.key).then_some(())?;
        let (root_table, _, _) = graph.assigned.as_ref()?;
        (root_table.key == [root_column.clone()]).then_some(())?;
        if let Some((nav, fk, id)) = &helper.given {
            let fk_field = field(fk_column)?;
            let root_field = root_table
                .fields
                .iter()
                .find(|f| &f.column == root_column)?;
            // No other column, so nothing else is left at a default.
            (table.fields.len() == 2
                && &fk_field.property == fk
                && &root_field.property == id
                && collection.inverse.as_deref() == Some(nav.as_str()))
            .then_some(())?;
            // The class sets nothing by itself.
            let (Ty::Class(of) | Ty::Shared(of)) = &collection.class else {
                return None;
            };
            let project = &self.file.project;
            project
                .members(of)
                .iter()
                .all(|m| m.kind != SymbolKind::Constructor)
                .then_some(())?;
        }
        let (row_field, optional) = self.member_of_class(&collection.class, &helper.key)?;
        let key_optional = matches!(optional, Ty::Option(_));
        let root = self.locals.get(&graph.root)?;
        let (root_name, root_ty) = (root.name.clone(), root.ty.clone());
        let (nav, nav_ty) = self.member_of_class(&root_ty, &collection.property)?;
        let walked = match nav_ty {
            Ty::Vec(_) => format!("{root_name}.{nav}.iter()"),
            Ty::Option(inner) if matches!(*inner, Ty::Vec(_)) => {
                format!("{root_name}.{nav}.iter().flatten()")
            }
            _ => return None,
        };
        let (strings, ty) = self.place(list)?;
        (ty == Ty::Vec(Box::new(Ty::Str))).then_some(())?;
        let name = format!(
            "conv_rows_{}",
            crate::rustgen::ident(source).trim_start_matches("r#")
        );
        let held = if key_optional {
            format!("conv_row.{row_field}.as_deref() == Some(conv_item.as_str())")
        } else {
            format!("conv_row.{row_field} == *conv_item")
        };
        let code = if helper.new {
            let (seen, once) = if helper.distinct {
                (
                    "let mut conv_seen = std::collections::BTreeSet::<String>::new(); ",
                    "if !conv_seen.insert(conv_item.clone()) { continue; } ",
                )
            } else {
                ("", "")
            };
            format!(
                "let {name}: Vec<String> = {{ let mut conv_out = Vec::new(); {seen}for conv_item in {strings}.iter() {{ {once}if !{walked}.any(|conv_row| {held}) {{ conv_out.push(conv_item.clone()); }} }} conv_out }};"
            )
        } else {
            let value = if key_optional {
                format!("conv_row.{row_field}.clone().unwrap_or_default()")
            } else {
                format!("conv_row.{row_field}.clone()")
            };
            format!(
                "let {name}: Vec<String> = {{ let mut conv_out = Vec::new(); for conv_row in {walked} {{ if !{strings}.iter().any(|conv_item| {held}) {{ conv_out.push({value}); }} }} conv_out }};"
            )
        };
        let rows = Rows {
            source: source.to_owned(),
            name,
            new: helper.new,
            key: (key_column, helper.key),
            key_optional,
            collection,
            made,
            used: false,
        };
        self.graph.as_mut()?.rows.push(rows);
        Some(format!("{}{code}\n", " ".repeat(indent)))
    }

    /// The Rust name and type of a property of a row's class.
    fn member_of_class(&self, class: &Ty, property: &str) -> Option<(String, Ty)> {
        let (Ty::Class(id) | Ty::Shared(id)) = class else {
            return None;
        };
        let project = &self.file.project;
        project
            .fields(project.symbol(id)?)
            .iter()
            .find(|f| f.source == property)
            .and_then(|f| Some((f.name.clone(), f.ty.clone()?)))
    }

    fn rows_of(&self, node: Node<'t>) -> Option<&Rows> {
        (node.kind() == "identifier").then_some(())?;
        let source = text(self.file, node);
        self.graph
            .as_ref()?
            .rows
            .iter()
            .find(|r| r.source == source)
    }

    /// `list.Count` of a list of rows.
    pub(super) fn rows_count(&self, node: Node<'t>) -> Option<Value> {
        let name = &self.rows_of(node)?.name;
        Some((format!("({name}.len() as i32)"), Ty::Int("i32")))
    }

    /// `list.Select(x => x.Key)` of a list of rows: the strings and their type.
    pub(super) fn rows_selected(&mut self, on: Node<'t>, lambda: Node<'t>) -> Option<(String, Ty)> {
        let rows = self.rows_of(on)?.clone();
        let (of, body) = self.lambda(lambda)?;
        (syntax::canonical(body, &self.file.source.text) == format!("{of}.{}", rows.key.1))
            .then_some(())?;
        let name = rows.name;
        Some(if rows.key_optional {
            (
                format!("{name}.iter().cloned().map(Some).collect::<Vec<Option<String>>>()"),
                Ty::Option(Box::new(Ty::Str)),
            )
        } else {
            (format!("{name}.clone()"), Ty::Str)
        })
    }

    /// Whether the call is a helper's that was written out.
    pub(super) fn rows_call(&self, node: Node<'t>) -> bool {
        self.graph
            .as_ref()
            .is_some_and(|g| g.rows.iter().any(|r| r.made == node.id()))
    }

    /// `holder.Set.AddRange[Async](newRows)` and
    /// `holder.Set.RemoveRange(rowsOfTheQuery)`. The outer `None`: not those.
    pub(super) fn rows_written(
        &mut self,
        graph: &Graph,
        call: Node<'t>,
        waited: bool,
        indent: usize,
    ) -> Option<Option<String>> {
        let function = call.child_by_field_name("function")?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let new = match (name, waited) {
            ("AddRangeAsync", true) | ("AddRange", false) => true,
            ("RemoveRange", false) => false,
            _ => return None,
        };
        let arguments = children(call.child_by_field_name("arguments")?);
        let first = arguments.first()?.named_child(0)?;
        let rows = self.rows_of(first)?.clone();
        Some(
            (rows.new == new
                && !rows.used
                && arguments[0].child_count() == 1
                && arguments[1..]
                    .iter()
                    .all(|a| a.named_child(0).is_some_and(|v| self.is_token(v))))
            .then_some(())
            .and_then(|()| self.rows_saved(graph, &rows, call))
            .map(|code| format!("{}{code}\n", " ".repeat(indent))),
        )
    }

    fn rows_saved(&mut self, graph: &Graph, rows: &Rows, call: Node<'t>) -> Option<String> {
        // EF changes the collection here or at the save: from now on the root
        // is read only for its columns, until it is read again.
        self.only_columns_after(graph, call.end_byte())?;
        self.no_second_name(graph, &rows.collection.property)?;
        let table = rows.collection.table.clone();
        (table.context == graph.of_context).then_some(())?;
        // Ordinal order only inside a proven transaction (DECISIONS 24).
        self.ordinal_proven(&table.context)?;
        let root = self.locals.get(&graph.root)?;
        let root_name = root.name.clone();
        let (Ty::Class(root_id) | Ty::Shared(root_id)) = &root.ty else {
            return None;
        };
        let entity = graph
            .entities
            .iter()
            .find(|e| e.class == Ty::Class(root_id.clone()))?;
        let [_] = entity.key[..] else { return None };
        let root_key = entity.key_of(&root_name);
        let item = "crate::conv_db::Val::Text(Some(conv_item.clone()))";
        let [(_, fk)] = &rows.collection.on[..] else {
            return None;
        };
        let of = |column: &String| -> Option<&str> {
            if column == fk {
                Some(root_key.as_str())
            } else {
                (*column == rows.key.0).then_some(item)
            }
        };
        let key: Option<Vec<&str>> = table.key.iter().map(of).collect();
        let key = key?.join(", ");
        let name = &rows.name;
        let context = &graph.context;
        let code = if rows.new {
            let columns: Vec<String> = table.fields.iter().map(|f| f.column.clone()).collect();
            let values: Option<Vec<&str>> = columns.iter().map(of).collect();
            let values = values?.join(", ");
            let model = self.whole_model(&table, &columns)?;
            let navs = vec!["None"; table.parents.len()].join(", ");
            let also = self.taken_by_ef(&model);
            format!(
                "{{ let mut conv_tracked = {context}.tracker(); for conv_item in {name}.iter() {{ let conv_key = [{key}]; if conv_tracked.id({model}, &conv_key).is_some(){also} {{ return Err(AppError::internal(\"InvalidOperationException\")); }} conv_tracked.add({model}, vec![{values}], vec![{navs}]); }} }}"
            )
        } else {
            let model = &graph
                .entities
                .iter()
                .find(|e| Some(&e.class) == plain(&rows.collection.class).as_ref())?
                .model;
            // Nothing may depend on a removed row.
            graph
                .held
                .iter()
                .all(|h| Some(&h.1) != plain(&rows.collection.class).as_ref())
                .then_some(())?;
            format!(
                "{{ let mut conv_tracked = {context}.tracker(); for conv_item in {name}.iter() {{ let conv_key = [{key}]; conv_tracked.remove({model}, &conv_key); }} }}"
            )
        };
        let graph = self.graph.as_mut()?;
        graph.ordinal = true;
        graph
            .rows
            .iter_mut()
            .find(|r| r.source == rows.source)?
            .used = true;
        self.codes.insert("BE-W023");
        Some(code)
    }

    /// EF's change of the collection would show under any name of it: it is
    /// only ever asked something through the root, and neither it nor the root
    /// is kept under another name.
    fn no_second_name(&self, graph: &Graph, property: &str) -> Option<()> {
        let body = self.function.child_by_field_name("body")?;
        let collection = format!("{}.{property}", graph.root);
        walk(body)
            .into_iter()
            .all(|n| {
                let Some(up) = n.parent() else { return true };
                let written = syntax::canonical(n, &self.file.source.text);
                let asked = matches!(
                    up.kind(),
                    "member_access_expression" | "conditional_access_expression"
                ) && up.named_child(0) == Some(n);
                if matches!(
                    n.kind(),
                    "member_access_expression" | "conditional_access_expression"
                ) && written.replace("?.", ".") == collection
                {
                    return asked;
                }
                // `var other = root;` and `other = root;`
                let kept = up.kind() == "variable_declarator"
                    && up.child_by_field_name("name") != Some(n)
                    || up.kind() == "assignment_expression"
                        && up.child_by_field_name("right") == Some(n);
                !(kept && n.kind() == "identifier" && written == graph.root)
            })
            .then_some(())
    }

    /// After `from` the root is only asked for a column, or given a new value
    /// by a query, after which it is another object.
    fn only_columns_after(&self, graph: &Graph, from: usize) -> Option<()> {
        let body = self.function.child_by_field_name("body")?;
        let again = children(body)
            .into_iter()
            .find(|s| s.start_byte() >= from && self.read_again(*s, &graph.root))
            .map(|s| s.end_byte());
        let (table, _, _) = graph.assigned.as_ref()?;
        walk(body)
            .into_iter()
            .filter(|n| {
                n.kind() == "identifier"
                    && n.start_byte() >= from
                    && again.is_none_or(|end| n.start_byte() < end)
                    && text(self.file, *n) == graph.root
            })
            .all(|n| {
                let Some(up) = n.parent() else { return false };
                // The one being read again, on the left.
                if up.kind() == "assignment_expression" && up.child_by_field_name("left") == Some(n)
                {
                    return operator(self.file, up) == "=";
                }
                up.kind() == "member_access_expression"
                    && up.child_by_field_name("expression") == Some(n)
                    && up.child_by_field_name("name").is_some_and(|m| {
                        table
                            .fields
                            .iter()
                            .any(|f| f.property == text(self.file, m))
                    })
            })
            .then_some(())
    }

    /// Whether `name` is the tracked root and its one later value is a read at
    /// the top of the body, after the save.
    pub(super) fn reread_later(&self, name: &str, later: &[Node<'t>]) -> bool {
        let Some(body) = self.function.child_by_field_name("body") else {
            return false;
        };
        let written = |n: &&Node<'t>| {
            n.kind() == "assignment_expression"
                && n.child_by_field_name("left")
                    .is_some_and(|l| text(self.file, l) == name)
        };
        self.edit_open()
            && self.graph.as_ref().is_some_and(|g| g.root == name)
            && later.iter().filter(written).count() == 1
            && later.iter().filter(written).all(|n| {
                n.parent().is_some_and(|s| {
                    s.parent().is_some_and(|p| p.id() == body.id()) && self.read_again(s, name)
                })
            })
    }

    /// Whether the call stands after the save of a tracked body and is not
    /// handed the context: nothing it does to a row is written.
    pub(super) fn after_tracked_save(&self, node: Node<'t>) -> bool {
        let Some(graph) = &self.graph else {
            return false;
        };
        self.edit_open()
            && walk(self.function).into_iter().any(|n| {
                n.end_byte() < node.start_byte()
                    && n.kind() == "identifier"
                    && text(self.file, n) == "SaveChangesAsync"
            })
            && node.child_by_field_name("arguments").is_some_and(|a| {
                walk(a)
                    .into_iter()
                    .all(|n| n.kind() != "identifier" || text(self.file, n) != graph.holder)
            })
    }

    /// Where the tracked root got the object it has after the save, else 0.
    pub(super) fn reread_at(&self, name: &str) -> usize {
        let at = || {
            self.graph.as_ref().filter(|g| g.root == name)?;
            self.edit_open().then_some(())?;
            children(self.function.child_by_field_name("body")?)
                .into_iter()
                .find(|s| self.read_again(*s, name))
                .map(|s| s.start_byte())
        };
        at().unwrap_or(0)
    }

    /// `root = await ..;` after the save: another object under the name. A
    /// tracked query is refused where it is written, so it is read afresh.
    pub(super) fn reread(
        &mut self,
        graph: &Graph,
        node: Node<'t>,
        indent: usize,
    ) -> Option<Option<String>> {
        self.read_again(node, &graph.root).then_some(())?;
        Some(self.read_as_new(graph, node, indent))
    }

    fn read_as_new(&mut self, graph: &Graph, node: Node<'t>, indent: usize) -> Option<String> {
        self.edit_open().then_some(())?;
        let body = self.function.child_by_field_name("body")?;
        (node.parent()?.id() == body.id()).then_some(())?;
        let saved = walk(body).into_iter().any(|n| {
            n.end_byte() < node.start_byte()
                && n.kind() == "identifier"
                && text(self.file, n) == "SaveChangesAsync"
        });
        saved.then_some(())?;
        let value = node.named_child(0)?.child_by_field_name("right")?;
        let (code, ty) = self.expr(value, None)?;
        let Ty::Option(inner) = &ty else { return None };
        (graph
            .entities
            .iter()
            .any(|e| Some(&e.class) == plain(inner).as_ref()))
        .then_some(())?;
        let name = crate::rustgen::ident(&graph.root);
        let written = self.rust(&ty);
        self.declare(&graph.root, name.clone(), ty, true);
        self.locals.get_mut(&graph.root)?.assignable = true;
        Some(format!(
            "{}let mut {name}: {written} = {code};\n",
            " ".repeat(indent)
        ))
    }

    /// `root = await ..;`
    pub(super) fn read_again(&self, statement: Node<'t>, root: &str) -> bool {
        statement.kind() == "expression_statement"
            && statement.named_child(0).is_some_and(|a| {
                a.kind() == "assignment_expression"
                    && operator(self.file, a) == "="
                    && a.child_by_field_name("left")
                        .is_some_and(|l| text(self.file, l) == root)
                    && a.child_by_field_name("right")
                        .is_some_and(|r| r.kind() == "await_expression")
            })
    }
}
