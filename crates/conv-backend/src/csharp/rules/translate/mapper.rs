//! A Mapperly mapper (row 2919): `partial T Name(S source)` of a `[Mapper]`
//! class, only for members of one name and one plain type. An attribute or an
//! option not named here leaves a stub.

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::{Tx, Ty, children, text, walk};
use crate::csharp::rules::body;
use crate::csharp::rules::types::{Kind, Project, has};

/// `[Mapper]` with no option, on a class that has nothing of its own to make.
pub(in crate::csharp::rules) fn is_mapper(project: &Project<'_>, class: &Symbol) -> bool {
    matches!(class.attributes.as_slice(), [one] if one == "[Mapper]")
        && class.params.is_empty()
        && class.bases.is_empty()
        && project.facts().is_some_and(|f| !f.mapper_options)
        && project
            .members(&class.id)
            .iter()
            .all(|m| m.kind == SymbolKind::Method && has(m, "partial") && !has(m, "static"))
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// `var x = mapper.Name(y)` where the mapper makes a new object.
    pub(in crate::csharp::rules) fn made_by_mapper(&self, value: Node<'t>) -> bool {
        let project = &self.file.project;
        (value.kind() == "invocation_expression")
            .then(|| value.child_by_field_name("function"))
            .flatten()
            .filter(|f| f.kind() == "member_access_expression")
            .and_then(|f| f.child_by_field_name("expression"))
            .is_some_and(|target| {
                let name = text(self.file, target);
                project.fields(self.owner).iter().any(|f| {
                    f.source == name
                        && matches!(&f.ty, Some(Ty::Shared(id))
                            if project.symbol(id).is_some_and(|c| is_mapper(project, c)))
                })
            })
    }

    /// The members named by `[attribute(nameof(class.X))]`, or `None` for any
    /// other attribute on the method.
    fn ignored(&self, method: Node<'t>, source: &str, target: &str) -> Option<[Vec<String>; 2]> {
        let mut found = [Vec::new(), Vec::new()];
        for list in children(method)
            .into_iter()
            .filter(|c| c.kind() == "attribute_list")
        {
            for attribute in children(list) {
                let written: String = text(self.file, attribute)
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                let ignores = [
                    ("MapperIgnoreSource", source),
                    ("MapperIgnoreTarget", target),
                ];
                let (at, class, rest) =
                    ignores.iter().enumerate().find_map(|(at, (name, class))| {
                        let rest = written.strip_prefix(&format!("{name}(nameof({class}."))?;
                        Some((at, class, rest))
                    })?;
                let member = rest.strip_suffix("))")?;
                (!class.is_empty() && member.chars().all(|c| c.is_alphanumeric() || c == '_'))
                    .then_some(())?;
                found[at].push(member.to_owned());
            }
        }
        Some(found)
    }

    /// The body of a mapper's method.
    pub(in crate::csharp::rules) fn mapper(&mut self, method: Node<'t>) -> Option<String> {
        let project = &self.file.project;
        is_mapper(project, self.owner).then_some(())?;
        method.child_by_field_name("body").is_none().then_some(())?;
        self.file
            .source
            .text
            .contains("using Riok.Mapperly.Abstractions;")
            .then_some(())?;
        let parameters = method.child_by_field_name("parameters")?;
        let declared = children(parameters);
        let [parameter] = declared.as_slice() else {
            return None;
        };
        (walk(*parameter).into_iter().all(|n| n.kind() != "modifier")).then_some(())?;
        let source_name = text(self.file, parameter.child_by_field_name("type")?);
        let from = text(self.file, parameter.child_by_field_name("name")?).to_owned();
        let Ty::Class(source_id) = project.ty(source_name, Some(self.owner))? else {
            return None;
        };
        let Ty::Class(target_id) = self.ret.clone() else {
            return None;
        };
        let source = project.symbol(&source_id)?;
        let target = project.symbol(&target_id)?;
        for class in [source, target] {
            (class.kind != SymbolKind::Record
                && class.bases.is_empty()
                && class.params.is_empty()
                && project.kind(class) == Kind::Data
                && !has(class, "partial")
                && project
                    .members(&class.id)
                    .iter()
                    .all(|m| m.kind != SymbolKind::Constructor))
            .then_some(())?;
        }
        let [skip_source, skip_target] = self.ignored(method, &source.name, &target.name)?;
        let given = project.fields(source);
        let filled = project.fields(target);
        // A property with no field here may still be one Mapperly fills.
        project
            .members(&target.id)
            .iter()
            .filter(|m| m.kind == SymbolKind::Property && !has(m, "static"))
            .all(|m| filled.iter().any(|f| f.source == m.name))
            .then_some(())?;
        let public = |class: &Symbol, name: &str| {
            project
                .members(&class.id)
                .iter()
                .any(|m| m.name == name && has(m, "public") && !has(m, "static"))
        };
        let name = crate::rustgen::ident(&from);
        let mut values = Vec::new();
        for field in &filled {
            let ty = field.ty.as_ref()?;
            let value = if skip_target.contains(&field.source) {
                body::field_default(self.file, target, field.symbol, ty)?
            } else {
                (!skip_source.contains(&field.source)).then_some(())?;
                let same = given.iter().find(|f| f.source == field.source)?;
                (same.ty.as_ref() == Some(ty)
                    && same.written == field.written
                    && public(target, &field.source)
                    && public(source, &same.source))
                .then_some(())?;
                let plain = match ty {
                    Ty::Option(inner) => inner.is_value(),
                    other => other.is_value(),
                };
                plain.then_some(())?;
                let copy = if ty.is_copy() { "" } else { ".clone()" };
                format!("{name}.{}{copy}", same.name)
            };
            values.push(format!("{}: {value}", field.name));
        }
        let path = self.rust(&self.ret);
        Some(format!(
            "        return Ok({path} {{ {} }});\n",
            values.join(", ")
        ))
    }
}
