//! The request a `Send` is given, and its one handler, by type.

use tree_sitter::Node;

use super::REQUESTS;
use super::world::{World, all, child, has_modifier, kids, text, written};

impl<'t> World<'t> {
    /// The type of the request `value`, where it is certain: made on the spot,
    /// or a parameter nothing else is put into, of a type nothing derives from.
    pub(super) fn request_of(&self, owner: usize, value: Node<'t>) -> Option<usize> {
        let file = self.types[owner].file;
        if value.kind() == "object_creation_expression" {
            return self.one_type(owner, text(self, file, value.child_by_field_name("type")?));
        }
        if value.kind() != "identifier" {
            return None;
        }
        let name = text(self, file, value);
        let mut method = value.parent()?;
        while method.kind() != "method_declaration" {
            method = method.parent()?;
        }
        let parameter = child(method, "parameter_list")
            .map(kids)?
            .into_iter()
            .find(|p| {
                p.child_by_field_name("name")
                    .is_some_and(|n| text(self, file, n) == name)
            })?;
        // The name is nothing else here, and nothing else is put into it.
        let is_name = |n: Node<'_>| text(self, file, n) == name;
        let other = all(method).into_iter().any(|n| match n.kind() {
            "assignment_expression" => n.child_by_field_name("left").is_some_and(is_name),
            "parameter" | "variable_declarator" | "declaration_pattern" => {
                n != parameter && n.child_by_field_name("name").is_some_and(is_name)
            }
            "implicit_parameter" => is_name(n),
            "argument" => {
                kids(n).last().copied().is_some_and(is_name)
                    && ["ref ", "out "]
                        .iter()
                        .any(|m| text(self, file, n).starts_with(m))
            }
            _ => false,
        });
        if other {
            return None;
        }
        let found = self.one_type(
            owner,
            text(self, file, parameter.child_by_field_name("type")?),
        )?;
        let ty = &self.types[found];
        (ty.node.kind() != "interface_declaration"
            && !has_modifier(self, ty.file, ty.node, "abstract")
            && self.below(found).is_empty())
        .then_some(found)
    }

    fn one_type(&self, from: usize, spelled: &str) -> Option<usize> {
        let head = spelled.split('<').next().unwrap_or(spelled);
        let found = self.resolve(head, written(spelled).1, Some(from));
        let [only] = found[..] else { return None };
        self.based_on(only, REQUESTS).then_some(only)
    }

    /// A class that may handle a request and names it, or its interface,
    /// through a `using` alias: which request it takes is not told (row 2989).
    pub(super) fn aliased_handler(&self) -> Option<&str> {
        let alias = |written: &str| {
            written
                .split(['.', ':', '<', '>', ',', ' '])
                .any(|part| self.aliases.contains(part))
        };
        self.types.iter().find_map(|ty| {
            let handles = || {
                let body = ty.node.child_by_field_name("body");
                body.map(kids).unwrap_or_default().into_iter().any(|m| {
                    m.child_by_field_name("name")
                        .is_some_and(|n| text(self, ty.file, n) == "Handle")
                })
            };
            let aliased = ty.bases.iter().any(|(base, args)| {
                (alias(base) && handles())
                    || (base.ends_with("Handler") && args.first().is_some_and(|a| alias(a)))
            });
            aliased.then_some(ty.name.as_str())
        })
    }

    /// The one `IRequestHandler<Request, ..>` of the request. None when there
    /// are two, or when another handler may take it too.
    pub(super) fn handler_of(&self, request: usize) -> Option<usize> {
        if self.aliased_handler().is_some() {
            return None;
        }
        let name = self.types[request].name.as_str();
        let above = self.above(request);
        let mut found = None;
        for (h, ty) in self.types.iter().enumerate() {
            for (base, args) in &ty.bases {
                let Some(first) = args.first().filter(|_| base.ends_with("Handler")) else {
                    continue;
                };
                // Open or generic: it may be this request's.
                if ty.type_params.iter().any(|p| p == first) {
                    return None;
                }
                let dotted = first.split('<').next().unwrap_or(first);
                let takes = self.resolve(dotted, written(first).1, Some(h));
                if takes.len() != 1 && written(first).0 == name {
                    return None;
                }
                if !takes.iter().any(|t| above.contains(t)) {
                    continue;
                }
                if base != "IRequestHandler" || takes != [request] || found.replace(h).is_some() {
                    return None;
                }
            }
        }
        found
    }
}
