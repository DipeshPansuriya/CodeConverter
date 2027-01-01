//! The extension methods of the project (row 2920). The index does not say
//! which first parameter has `this`, so it is read from the syntax tree.

use conv_core::model::SourceFile;
use serde::{Deserialize, Serialize};

use super::read::{all, children, text};
use crate::csharp::syntax;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Extension {
    /// The class, with its namespace.
    pub class: String,
    pub namespace: String,
    pub name: String,
    /// The type after `this`, as written.
    pub receiver: String,
}

/// Every extension method of `sources`; empty if one file cannot be read, as
/// that file may declare another of a name.
pub(super) fn of(sources: &[&SourceFile]) -> Option<Vec<Extension>> {
    let mut found = Vec::new();
    for file in sources {
        if syntax::disguised(&file.text) {
            return None;
        }
        let tree = syntax::parse(&file.text)?;
        let source = file.text.as_str();
        let named = |node: tree_sitter::Node<'_>| {
            node.child_by_field_name("name")
                .map_or("", |n| text(n, source))
        };
        // `namespace A.B;` holds for the whole file.
        let outer = all(tree.root_node())
            .into_iter()
            .find(|n| n.kind() == "file_scoped_namespace_declaration")
            .map_or("", named);
        for method in all(tree.root_node()) {
            if method.kind() != "method_declaration" {
                continue;
            }
            let first = method
                .child_by_field_name("parameters")
                .and_then(|list| children(list).into_iter().next());
            let Some(first) = first.filter(|p| {
                p.children(&mut p.walk())
                    .any(|c| c.kind() == "modifier" && text(c, source) == "this")
            }) else {
                continue;
            };
            let mut classes = Vec::new();
            let mut spaces = vec![outer];
            let mut above = method.parent();
            while let Some(node) = above {
                match node.kind() {
                    "class_declaration" => classes.push(named(node)),
                    "namespace_declaration" => spaces.push(named(node)),
                    _ => {}
                }
                above = node.parent();
            }
            spaces[1..].reverse();
            spaces.retain(|s| !s.is_empty());
            classes.reverse();
            let namespace = spaces.join(".");
            let class = [namespace.as_str(), &classes.join(".")]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(".");
            found.push(Extension {
                class,
                namespace,
                name: named(method).to_owned(),
                receiver: first
                    .child_by_field_name("type")
                    .map_or("", |t| text(t, source))
                    .to_owned(),
            });
        }
    }
    Some(found)
}
