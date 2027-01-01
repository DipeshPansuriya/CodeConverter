//! A call of a static or extension method that another file declares (row
//! 2920): the method C# binds, or nothing.

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::{Tx, Value, body, has, text};
use crate::csharp::rules::items::File;
use crate::csharp::rules::types::Ty;

/// What `string` has itself. An instance method wins over an extension; the
/// name alone refuses, without asking whether the arguments would fit.
const OF_STRING: &[&str] = &[
    "Clone",
    "CompareTo",
    "Contains",
    "CopyTo",
    "EndsWith",
    "EnumerateRunes",
    "Equals",
    "GetEnumerator",
    "GetHashCode",
    "GetPinnableReference",
    "GetType",
    "GetTypeCode",
    "IndexOf",
    "IndexOfAny",
    "Insert",
    "IsNormalized",
    "LastIndexOf",
    "LastIndexOfAny",
    "Normalize",
    "PadLeft",
    "PadRight",
    "Remove",
    "Replace",
    "ReplaceLineEndings",
    "Split",
    "StartsWith",
    "Substring",
    "ToCharArray",
    "ToLower",
    "ToLowerInvariant",
    "ToString",
    "ToUpper",
    "ToUpperInvariant",
    "Trim",
    "TrimEnd",
    "TrimStart",
    "TryCopyTo",
];

/// A type a method cannot change, so it is passed by value.
fn immutable(ty: &Ty) -> bool {
    match ty {
        Ty::Option(inner) => immutable(inner),
        other => other.is_value() || *other == Ty::Str,
    }
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// `value.Method(..)` of an extension of the project, or `Type.Method(..)`
    /// of a class of another file.
    pub(super) fn elsewhere(&mut self, node: Node<'t>, awaited: bool) -> Option<Value> {
        let function = node.child_by_field_name("function")?;
        if function.kind() != "member_access_expression" {
            return None;
        }
        let target = function.child_by_field_name("expression")?;
        let named = function.child_by_field_name("name")?;
        if named.kind() != "identifier" || awaited {
            return None;
        }
        let name = text(self.file, named);
        let written = text(self.file, target);
        let mut arguments = self.arguments(node)?;
        let root = body::root_name(self.file, target);
        let value = self.locals.contains_key(root)
            || self.field(root).is_some()
            || target.kind() != "identifier" && self.file.project.find(written, None).is_none();
        let class = if value {
            let (class, receiver) = self.extension(name)?;
            let (_, ty) = self.expr(target, None)?;
            let fits = match ty {
                Ty::Str => true,
                // `null` may reach only a parameter that says so.
                Ty::Option(inner) => *inner == Ty::Str && receiver.ends_with('?'),
                _ => false,
            };
            if !fits {
                return None;
            }
            arguments.insert(0, target);
            class
        } else {
            // A member of the name is bound before the type.
            if self
                .file
                .project
                .unsure(written, self.owner, true)
                .is_some()
            {
                return None;
            }
            let class = self.file.project.find(written, Some(self.owner))?;
            // The calls inside one file are `own_call`'s.
            let here = self.file.project.path(&class.id) == Some(self.file.source.path.as_str());
            if here || written == class.name && !self.in_reach(&class.namespace) {
                return None;
            }
            class
        };
        self.static_call(class, name, arguments)
    }

    /// Whether the namespace is this one or one around it, or is imported.
    fn in_reach(&self, namespace: &str) -> bool {
        let own = &self.owner.namespace;
        let global = self.file.project.files.iter().flat_map(|f| &f.imports);
        namespace.is_empty()
            || own == namespace
            || own
                .strip_prefix(namespace)
                .is_some_and(|r| r.starts_with('.'))
            || self.file.index.imports.iter().any(|i| i == namespace)
            || global
                .filter_map(|i| i.strip_prefix("global "))
                .any(|i| i == namespace)
    }

    /// The one extension of the name in the whole project, where its namespace
    /// is in reach: its class and the receiver as written.
    fn extension(&self, name: &str) -> Option<(&'a Symbol, &'f str)> {
        if OF_STRING.contains(&name) {
            return None;
        }
        let file: &'f File<'a, 't> = self.file;
        let mut found = file
            .project
            .facts()?
            .extensions
            .iter()
            .filter(|e| e.name == name);
        let one = found.next()?;
        if found.next().is_some() || !self.in_reach(&one.namespace) {
            return None;
        }
        let class = file.project.find_strict(&one.class, None)?;
        // Only a `static class` outside every other type may declare one.
        (has(class, "static") && class.parent.is_none()).then_some((class, one.receiver.as_str()))
    }

    /// The one static method of the name in `class`, taking and giving values
    /// it cannot share with the caller.
    fn static_call(
        &mut self,
        class: &Symbol,
        name: &str,
        arguments: Vec<Node<'t>>,
    ) -> Option<Value> {
        let project = &self.file.project;
        let mut found = project
            .members(&class.id)
            .iter()
            .filter(|m| m.kind == SymbolKind::Method && m.name == name);
        let callee = *found.next()?;
        if found.next().is_some()
            || !has(callee, "static")
            || has(callee, "async")
            || !class.type_params.is_empty()
            || !callee.type_params.is_empty()
            || !callee.attributes.is_empty()
            || callee.params.len() != arguments.len()
            || body::visibility(class, callee).is_empty()
        {
            return None;
        }
        let (is_async, ret) = project.returns(callee, Some(class))?;
        if is_async {
            return None;
        }
        let params = callee
            .params
            .iter()
            .map(|p| project.ty(&p.type_name, Some(class)).filter(immutable))
            .collect::<Option<Vec<_>>>()?;
        let called = &project.layout.placed(&callee.id)?.name;
        let path = format!("{}::{called}", project.layout.type_path(&class.id)?);
        let mut values = Vec::new();
        for (argument, ty) in arguments.into_iter().zip(&params) {
            values.push(self.typed(argument, ty)?);
        }
        Some((format!("{path}({})?", values.join(", ")), ret))
    }
}
