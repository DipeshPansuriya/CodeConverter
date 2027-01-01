//! A method that changes the objects of a list given to it (row 2919): the
//! change reaches the caller's objects, as in C#.

use tree_sitter::Node;

use super::{Tx, Ty, children, syntax, text, walk};

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The one `foreach` of such a method: the objects are changed in place.
    pub(super) fn changing(
        &mut self,
        node: Node<'t>,
        list: &str,
        item: &Ty,
        indent: usize,
    ) -> Option<String> {
        let method = self.function;
        (method.kind() == "method_declaration").then_some(())?;
        let name = text(self.file, method.child_by_field_name("name")?);
        let facts = self.file.project.facts()?;
        facts
            .changers
            .iter()
            .any(|c| c.class == self.owner.name && c.name == name)
            .then_some(())?;
        let source = text(self.file, node.child_by_field_name("left")?);
        let written = text(self.file, node.child_by_field_name("type")?);
        (written == "var").then_some(())?;
        let inner_name = crate::rustgen::ident(source);
        // The objects are the caller's: EF may store what is set here, and no
        // save follows them from another function.
        let element = match item {
            Ty::Class(id) => self.file.project.symbol(id)?.name.clone(),
            _ => return None,
        };
        let lost = walk(node.child_by_field_name("body")?)
            .into_iter()
            .filter(|n| n.kind() == "assignment_expression")
            .filter_map(|n| n.child_by_field_name("left")?.child_by_field_name("name"))
            .any(|member| self.stored_property(&element, text(self.file, member)));
        (!lost).then_some(())?;
        let outer = self.locals.clone();
        self.declare(source, inner_name.clone(), item.clone(), true);
        let inner = self.block(node.child_by_field_name("body")?, indent + 4);
        self.locals = outer;
        let pad = " ".repeat(indent);
        Some(format!(
            "{pad}for {inner_name} in {list}.iter_mut() {{\n{}{pad}}}\n",
            inner?
        ))
    }

    /// `new[] { x }.M(..)` or `list.M(..)` where `M` changes those objects.
    pub(super) fn change_call(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let changer = self
            .file
            .project
            .facts()?
            .changers
            .iter()
            .find(|c| c.name == name)?
            .clone();
        let target = function.child_by_field_name("expression")?;
        let (source, single) = match target.kind() {
            "identifier" => (target, false),
            "implicit_array_creation_expression" => {
                let values = children(target)
                    .into_iter()
                    .find(|c| c.kind() == "initializer_expression")?;
                let [only] = children(values)[..] else {
                    return None;
                };
                (only, true)
            }
            _ => return None,
        };
        (source.kind() == "identifier").then_some(())?;
        let source_name = text(self.file, source);
        let local = self.locals.get(source_name)?;
        let held = match (&local.ty, single) {
            (ty, true) => ty,
            (Ty::Vec(item), false) => &**item,
            _ => return None,
        };
        let Ty::Class(id) = held else { return None };
        (self.file.project.symbol(id)?.name == changer.element).then_some(())?;
        (local.owned && local.assignable).then_some(())?;
        let variable = local.name.clone();
        // A copy of the object made before the call would not change with it.
        // What was done with an earlier object of the name does not count.
        let since = self
            .replaced_from(source_name)
            .max(self.reread_at(source_name));
        walk(self.function)
            .into_iter()
            .filter(|n| n.start_byte() >= since && n.start_byte() < node.start_byte())
            .filter(|n| n.kind() == "identifier" && text(self.file, *n) == source_name)
            .all(|n| {
                n.parent().is_some_and(|parent| match parent.kind() {
                    "variable_declarator" => true,
                    "assignment_expression" => n.start_byte() == since,
                    "member_access_expression" => parent
                        .child_by_field_name("expression")
                        .is_some_and(|e| e.id() == n.id()),
                    "is_pattern_expression" => text(self.file, parent).ends_with("null"),
                    "binary_expression" => {
                        syntax::operator_token(parent) == "=="
                            && text(self.file, parent).ends_with("null")
                    }
                    _ => false,
                })
            })
            .then_some(())?;
        let class = self.file.project.find(&changer.class, Some(self.owner))?;
        let member = self
            .file
            .project
            .members(&class.id)
            .iter()
            .find(|m| m.name == changer.name)
            .copied()?;
        let arguments = self.arguments(node)?;
        (arguments.len() == changer.values && member.params.len() == changer.values + 1)
            .then_some(())?;
        let mut values = Vec::new();
        for (argument, param) in arguments.into_iter().zip(member.params.iter().skip(1)) {
            let ty = self.file.project.ty(&param.type_name, Some(class))?;
            values.push(self.typed(argument, &ty)?);
        }
        let path = self.rust(&Ty::Class(class.id.clone()));
        let method = crate::rustgen::ident(&changer.name);
        let list = if single {
            "conv_list"
        } else {
            variable.as_str()
        };
        let passed = std::iter::once(format!("&mut {list}"))
            .chain((0..values.len()).map(|i| format!("conv_value{i}")))
            .collect::<Vec<_>>()
            .join(", ");
        let pad = " ".repeat(indent);
        let mut lines = format!("{pad}{{\n");
        for (i, value) in values.iter().enumerate() {
            lines.push_str(&format!("{pad}    let conv_value{i} = {value};\n"));
        }
        if single {
            lines.push_str(&format!("{pad}    let mut conv_list = vec![{variable}];\n"));
        }
        lines.push_str(&format!("{pad}    {path}::{method}({passed})?;\n"));
        if single {
            lines.push_str(&format!("{pad}    {variable} = conv_list.remove(0);\n"));
        }
        lines.push_str(&format!("{pad}}}\n"));
        Some(lines)
    }
}
