//! `Include` and `ThenInclude` (row 2913): the joins and the code that puts
//! the joined rows together as EF does, one object for one row.
//!
//! EF also fills navigations that the query did not ask for. Where that could
//! be seen and is not copied, the body is a hole.

use tree_sitter::Node;

use super::{Table, Tx, Ty, readable, text, walk};
use crate::csharp::data::query::{Join, Link};
use crate::csharp::rules::types::{attribute_names, not_in_json};

/// One `Include`, or a `ThenInclude` of a single row under it.
pub(in super::super) struct Included {
    pub(in super::super) link: Link,
    pub(in super::super) table: Table,
    pub(in super::super) class: Ty,
    pub(in super::super) columns: Vec<String>,
    pub(in super::super) then: Vec<Included>,
}

impl Included {
    pub(super) fn join(&self) -> Join {
        Join {
            link: self.link.clone(),
            table: self.table.clone(),
            columns: self.columns.clone(),
            then: self.then.iter().map(Included::join).collect(),
        }
    }
}

/// The key of the row at `start`, and the test that there is a row.
fn key_of(table: &Table, columns: &[String], start: usize) -> Option<Vec<String>> {
    (!table.key.is_empty()).then_some(())?;
    table
        .key
        .iter()
        .map(|name| {
            let at = columns.iter().position(|c| c == name)?;
            let field = table.fields.iter().find(|f| &f.column == name)?;
            let (reader, _) = readable(&field.cs)?;
            Some(format!("conv_row.{reader}({})?", start + at))
        })
        .collect()
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The field `property` of the entity class: its type and whether JSON
    /// leaves it out.
    pub(in crate::csharp::rules::translate) fn navigation(
        &self,
        class: &Ty,
        property: &str,
    ) -> Option<(Ty, bool)> {
        let Ty::Class(id) = class else { return None };
        let symbol = self.file.project.symbol(id)?;
        let field = self
            .file
            .project
            .fields(symbol)
            .into_iter()
            .find(|f| f.source == property)?;
        let ignored = attribute_names(&field.attributes)
            .iter()
            .any(|a| a == "JsonIgnore")
            && not_in_json(&field);
        Some((field.ty?, ignored))
    }

    pub(super) fn include(
        &mut self,
        included: &mut Vec<Included>,
        root: &Table,
        property: &str,
        then: bool,
    ) -> Option<()> {
        let owner = if then {
            let last = included.last()?;
            last.link.many.then_some(())?;
            &last.table
        } else {
            root
        };
        let link = owner.links.iter().find(|l| l.property == property)?.clone();
        let seen = if then {
            &included.last()?.then
        } else {
            &*included
        };
        (!seen.iter().any(|i| i.link.property == link.property)).then_some(())?;
        (!(then && link.many)).then_some(())?;
        let facts = self.file.project.facts()?;
        let table = facts.table(&link.class).ok()?.clone();
        let owner_class = owner.class.clone();
        let element = self.entity_class(&owner_class, &link)?;
        let (columns, _) = self.entity(&element, &table)?;
        key_of(&table, &columns, 0)?;
        let found = Included {
            link,
            table,
            class: element,
            columns,
            then: Vec::new(),
        };
        if then {
            included.last_mut()?.then.push(found);
        } else {
            included.push(found);
        }
        Some(())
    }

    /// The class a navigation holds, as the field of `owner` writes it.
    fn entity_class(&self, owner: &str, link: &Link) -> Option<Ty> {
        let project = &self.file.project;
        let id = project.ty(owner, None)?;
        let (ty, _) = self.navigation(&id, &link.property)?;
        match (ty, link.many) {
            (Ty::Vec(item), true) => Some(*item),
            (Ty::Option(item), false) => Some(*item),
            _ => None,
        }
    }

    /// Whether what EF fills besides the `Include`s cannot be seen here.
    pub(super) fn fixed_up(
        &self,
        root: &Ty,
        table: &Table,
        included: &[Included],
        tracked: bool,
        query: Node<'t>,
        holder: &str,
    ) -> Option<()> {
        // (class as a type, table, how it was reached: property of the parent)
        let mut nodes: Vec<(&Ty, &Table, Option<&Included>, Vec<&str>)> = Vec::new();
        nodes.push((
            root,
            table,
            None,
            included.iter().map(|i| i.link.property.as_str()).collect(),
        ));
        for one in included {
            let below = one.then.iter().map(|i| i.link.property.as_str()).collect();
            nodes.push((&one.class, &one.table, Some(one), below));
            for two in &one.then {
                nodes.push((&two.class, &two.table, Some(two), Vec::new()));
            }
        }
        // The back reference of each `Include`: EF sets it, Rust does not.
        let parents = included.iter().map(|i| (root, i)).chain(
            included
                .iter()
                .flat_map(|i| i.then.iter().map(move |t| (&i.class, t))),
        );
        for (parent, child) in parents {
            let Some(back) = &child.link.inverse else {
                continue;
            };
            // A class with no property for the way back has nothing to fill.
            if let Some((_, hidden)) = self.navigation(&child.class, back) {
                let (_, child_hidden) = self.navigation(parent, &child.link.property)?;
                (hidden || child_hidden).then_some(())?;
                (!self.reads_member(back, holder)).then_some(())?;
            }
        }
        if !tracked {
            return Some(());
        }
        // A tracked query also links rows that are loaded for another reason.
        let loaded: Vec<&str> = nodes.iter().map(|n| n.1.class.as_str()).collect();
        for (class, table, reached, taken) in &nodes {
            for link in &table.links {
                if !loaded.contains(&link.class.as_str())
                    || taken.contains(&link.property.as_str())
                    || reached.is_some_and(|r| r.link.inverse.as_ref() == Some(&link.property))
                {
                    continue;
                }
                let Some((_, hidden)) = self.navigation(class, &link.property) else {
                    continue;
                };
                if hidden {
                    (!self.reads_member(&link.property, holder)).then_some(())?;
                } else {
                    // Seen only if the root itself goes out of the body.
                    if reached.is_none() {
                        self.only_members(query, &link.property)?;
                    } else {
                        (!self.reads_member(&link.property, holder)).then_some(())?;
                        self.stays(query)?;
                    }
                }
            }
        }
        Some(())
    }

    /// Whether this function reads `.name` of anything but the context.
    fn reads_member(&self, name: &str, holder: &str) -> bool {
        walk(self.function).into_iter().any(|n| {
            matches!(
                n.kind(),
                "member_access_expression" | "member_binding_expression"
            ) && n
                .child_by_field_name("name")
                .is_some_and(|c| text(self.file, c) == name)
                && n.child_by_field_name("expression").is_none_or(|e| {
                    text(self.file, e) != holder && !(self.edit_open() && self.of_a_parameter(e))
                })
        })
    }

    /// `parameter` or `parameter.A.B` of a function that puts nothing into its
    /// parameter: what hangs there is no row of a query made here.
    fn of_a_parameter(&self, node: Node<'t>) -> bool {
        let mut at = node;
        while at.kind() == "member_access_expression" {
            let Some(inner) = at.child_by_field_name("expression") else {
                return false;
            };
            at = inner;
        }
        let name = text(self.file, at);
        let all = walk(self.function);
        // Only the function's own list: a lambda or a local function may have
        // a parameter of that name, and then the name is that one.
        let Some(list) = self.function.child_by_field_name("parameters") else {
            return false;
        };
        let named = |n: &Node<'t>| match n.kind() {
            "parameter" => n
                .child_by_field_name("name")
                .is_some_and(|p| text(self.file, p) == name),
            "implicit_parameter" => text(self.file, *n) == name,
            _ => false,
        };
        let own = |n: &Node<'t>| n.parent().is_some_and(|p| p.id() == list.id());
        at.kind() == "identifier"
            && all.iter().any(|n| named(n) && own(n))
            && all.iter().all(|n| !named(n) || own(n))
            // Not assigned, and nothing of it is written to or called.
            && all.iter().all(|n| {
                let target = match n.kind() {
                    "assignment_expression" => n.child_by_field_name("left"),
                    "invocation_expression" => n
                        .child_by_field_name("function")
                        .and_then(|f| f.child_by_field_name("expression")),
                    _ => None,
                };
                // `a.B.C` written to or called on; another value is new.
                target.is_none_or(|mut t| {
                    if t.kind() == "tuple_expression" {
                        return walk(t).into_iter().all(|c| text(self.file, c) != name);
                    }
                    while matches!(
                        t.kind(),
                        "member_access_expression" | "element_access_expression"
                    ) {
                        let Some(inner) = t.child_by_field_name("expression") else {
                            break;
                        };
                        t = inner;
                    }
                    text(self.file, t) != name
                })
            })
    }

    /// `var v = await <query>` where `v` is only compared with `null` or
    /// read as `v.Other`: nobody sees `v.hidden`.
    fn only_members(&self, query: Node<'t>, hidden: &str) -> Option<()> {
        let declarator = walk(self.function).into_iter().find(|n| {
            n.kind() == "variable_declarator"
                && n.start_byte() <= query.start_byte()
                && n.end_byte() >= query.end_byte()
        })?;
        let name = declarator.child_by_field_name("name")?;
        let variable = text(self.file, name);
        walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && n.id() != name.id())
            .filter(|n| text(self.file, *n) == variable)
            .all(|n| {
                let Some(parent) = n.parent() else {
                    return false;
                };
                match parent.kind() {
                    "member_access_expression" => {
                        parent
                            .child_by_field_name("expression")
                            .is_some_and(|e| e.id() == n.id())
                            && parent
                                .child_by_field_name("name")
                                .is_some_and(|m| text(self.file, m) != hidden)
                    }
                    "is_pattern_expression" => text(self.file, parent).ends_with("null"),
                    "binary_expression" => text(self.file, parent).ends_with("null"),
                    _ => false,
                }
            })
            .then_some(())
    }

    /// `var v = await <query>` where nothing of `v` leaves the body: it is
    /// compared with `null` or its lists are only asked with `Any`.
    fn stays(&self, query: Node<'t>) -> Option<()> {
        let declarator = walk(self.function).into_iter().find(|n| {
            n.kind() == "variable_declarator"
                && n.start_byte() <= query.start_byte()
                && n.end_byte() >= query.end_byte()
        })?;
        let name = declarator.child_by_field_name("name")?;
        let variable = text(self.file, name);
        walk(self.function)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && n.id() != name.id())
            .filter(|n| text(self.file, *n) == variable)
            .all(|n| {
                let Some(parent) = n.parent() else {
                    return false;
                };
                match parent.kind() {
                    "is_pattern_expression" | "binary_expression" => {
                        text(self.file, parent).ends_with("null")
                    }
                    "member_access_expression" => parent.parent().is_some_and(|any| {
                        any.kind() == "member_access_expression"
                            && any
                                .child_by_field_name("name")
                                .is_some_and(|m| text(self.file, m) == "Any")
                    }),
                    _ => false,
                }
            })
            .then_some(())
    }

    /// The code that turns `conv_rows` into the objects with their relations.
    pub(super) fn graph(
        &mut self,
        root: &Ty,
        table: &Table,
        included: &[Included],
    ) -> Option<String> {
        let (columns, _) = self.entity(root, table)?;
        let lists = included.iter().any(|i| i.link.many);
        let mut at = columns.len();
        // The single rows stand right after the root, then each list.
        let mut given = Vec::new();
        for one in included.iter().filter(|i| !i.link.many) {
            let key = key_of(&one.table, &one.columns, at)?;
            let (_, literal) = self.entity_at(&one.class, &one.table, at, &[])?;
            given.push((
                one.link.property.clone(),
                format!(
                    "if {}.is_some() {{ Some(Into::into({literal})) }} else {{ None }}",
                    key[0]
                ),
            ));
            at += one.columns.len();
        }
        let mut pushes = String::new();
        for (number, one) in included.iter().filter(|i| i.link.many).enumerate() {
            let start = at;
            at += one.columns.len();
            let key = key_of(&one.table, &one.columns, start)?;
            let mut test = format!("{}.is_some()", key[0]);
            let mut below = Vec::new();
            for two in &one.then {
                let two_key = key_of(&two.table, &two.columns, at)?;
                let (_, literal) = self.entity_at(&two.class, &two.table, at, &[])?;
                if two.link.required {
                    test.push_str(&format!(" && {}.is_some()", two_key[0]));
                }
                below.push((
                    two.link.property.clone(),
                    format!(
                        "if {}.is_some() {{ Some(Into::into({literal})) }} else {{ None }}",
                        two_key[0]
                    ),
                ));
                at += two.columns.len();
            }
            let (_, literal) = self.entity_at(&one.class, &one.table, start, &below)?;
            let field = self.field_name(root, &one.link.property)?;
            pushes.push_str(&format!(
                "if {test} && conv_seen.insert(format!(\"{number}|{{conv_key}}|{{:?}}\", ({},))) {{ conv_one.{field}.push({literal}); }} ",
                key.join(", ")
            ));
        }
        let (_, literal) = self.entity_at(root, table, 0, &given)?;
        let name = self.rust(root);
        let body = if lists {
            let key = key_of(table, &columns, 0)?.join(", ");
            format!(
                "let mut conv_seen = std::collections::BTreeSet::<String>::new(); let mut conv_last = String::new(); for conv_row in conv_rows.iter() {{ let conv_key = format!(\"{{:?}}\", ({key},)); if conv_key != conv_last {{ conv_all.push({literal}); conv_last = conv_key.clone(); }} if let Some(conv_one) = conv_all.last_mut() {{ {pushes}}} }}"
            )
        } else {
            format!("for conv_row in conv_rows.iter() {{ conv_all.push({literal}); }}")
        };
        Some(format!(
            "(|| -> crate::conv_db::DbResult<Vec<{name}>> {{ let mut conv_all: Vec<{name}> = Vec::new(); {body} Ok(conv_all) }})(){}",
            super::FAILED
        ))
    }

    fn field_name(&self, class: &Ty, property: &str) -> Option<String> {
        let Ty::Class(id) = class else { return None };
        let symbol = self.file.project.symbol(id)?;
        self.file
            .project
            .fields(symbol)
            .into_iter()
            .find(|f| f.source == property)
            .map(|f| f.name)
    }
}
