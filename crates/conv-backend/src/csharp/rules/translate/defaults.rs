//! Arguments of `new T(..)` set against the parameters, and the value C# gives
//! one that is left out. What is not read exactly is refused.

use conv_core::model::{Param, Symbol, SymbolKind};
use tree_sitter::Node;

use super::{Tx, Ty, children, text};
use crate::csharp::syntax;

/// One argument: the name written before it, and its value.
pub(super) type Argument<'t> = (Option<String>, Node<'t>);

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The arguments of `new T(..)`; `ref`, `out` and `in` are refused.
    pub(super) fn named_arguments(&self, node: Node<'t>) -> Option<Vec<Argument<'t>>> {
        let list = node.child_by_field_name("arguments").or_else(|| {
            children(node)
                .into_iter()
                .find(|c| c.kind() == "argument_list")
        });
        let Some(list) = list else {
            return Some(Vec::new());
        };
        children(list)
            .into_iter()
            .map(|a| {
                let value = children(a).pop()?;
                if a.child_count() == 1 {
                    return Some((None, value));
                }
                // `name: value`, the colon a child of its own or of the name.
                let written = text(self.file, a);
                let (name, rest) = written.split_once(':')?;
                (rest.trim() == text(self.file, value)).then_some(())?;
                let name = name.trim();
                name.chars()
                    .all(|c| c.is_alphanumeric() || c == '_')
                    .then(|| (Some(name.to_owned()), value))
            })
            .collect()
    }

    /// The argument of each parameter. A name must keep the order, so that
    /// the values are still evaluated as C# evaluates them.
    pub(super) fn placed_arguments(
        params: &[Param],
        arguments: &[Argument<'t>],
    ) -> Option<Vec<Option<Node<'t>>>> {
        let mut placed: Vec<Option<Node<'t>>> = vec![None; params.len()];
        let mut next = 0;
        let mut named = false;
        for (name, value) in arguments {
            let at = match name {
                Some(name) => {
                    named = true;
                    params.iter().position(|p| p.name == *name)?
                }
                None => {
                    (!named).then_some(())?;
                    next
                }
            };
            (at >= next && at < params.len()).then_some(())?;
            placed[at] = Some(*value);
            next = at + 1;
        }
        params
            .iter()
            .zip(&placed)
            .all(|(p, a)| a.is_some() || p.default.is_some())
            .then_some(placed)
    }

    /// The default of `param`, declared in `owner`, as a value of `ty`: a
    /// literal, a constant, `null` or `default`.
    pub(super) fn default_value(
        &mut self,
        owner: &Symbol,
        param: &Param,
        ty: &Ty,
    ) -> Option<String> {
        // A caller attribute puts another value in the call.
        (!param.attributes.iter().any(|a| a.contains("Caller"))).then_some(())?;
        let written = param.default.as_deref()?.trim();
        let (base, optional) = match ty {
            Ty::Option(inner) => (&**inner, true),
            other => (other, false),
        };
        let own = format!("default({})", param.type_name);
        if written == "default" || written == own {
            return match base {
                _ if optional => Some("None".into()),
                Ty::Bool => Some("false".into()),
                Ty::Int(_) => Some("0".into()),
                _ => None,
            };
        }
        if written == "null" {
            return optional.then(|| "None".into());
        }
        let value = match base {
            Ty::Bool if written == "true" || written == "false" => written.to_owned(),
            Ty::Int("i32") if written.parse::<i32>().is_ok() => written.to_owned(),
            Ty::Int("i64") if written.parse::<i64>().is_ok() => written.to_owned(),
            Ty::Str if written.starts_with('"') => {
                let inner = written.strip_prefix('"')?.strip_suffix('"')?;
                (!inner.contains(['"', '\\', '\n'])).then_some(())?;
                format!("{}.to_string()", syntax::rust_string(inner))
            }
            Ty::Bool | Ty::Int(_) | Ty::Str => self.constant_of(owner, written, base)?,
            _ => return None,
        };
        Some(if optional {
            format!("Some({value})")
        } else {
            value
        })
    }

    /// `Name` or `Class.Name` as the item of a `const` of the same type.
    fn constant_of(&mut self, owner: &Symbol, written: &str, ty: &Ty) -> Option<String> {
        let project = &self.file.project;
        let (class, name) = match written.split_once('.') {
            Some((class, name)) => {
                project.unsure(class, owner, true).is_none().then_some(())?;
                (project.find(class, Some(owner))?, name)
            }
            None => (owner, written),
        };
        let member = project.members(&class.id).iter().copied().find(|m| {
            m.name == name
                && m.kind == SymbolKind::Field
                && m.modifiers.iter().any(|x| x == "const")
                && m.modifiers.iter().any(|x| x == "public" || x == "internal")
        })?;
        (project.ty(member.type_name.as_deref()?, Some(class))? == *ty).then_some(())?;
        let constant = project.layout.placed(&member.id)?.name.clone();
        let path = self.rust(&Ty::Class(class.id.clone()));
        Some(match ty {
            Ty::Str => format!("{path}::{constant}.to_owned()"),
            _ => format!("{path}::{constant}"),
        })
    }
}
