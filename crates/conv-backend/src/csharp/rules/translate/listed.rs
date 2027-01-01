//! LINQ over a list the body holds (row 2920): `Where`, `Select`,
//! `OfType<string>` and `Distinct`, ended by `ToArray` or `ToList`, written out
//! as loops. Only the end makes a list: a chain kept without it is run again at
//! each use in .NET. A lambda may not call, fail or wait, so running one step
//! over all rows before the next cannot be told from .NET's row by row. The
//! rows of a list are never copied into another one: only values are.

use conv_core::model::SymbolKind;
use tree_sitter::Node;

use super::{Tx, Ty, Value, children, operator, text, walk};
use crate::csharp::syntax;
use crate::rustgen::ident;

/// The names a project's own extension would take from `Enumerable`.
const STEPS: &[&str] = &["Where", "Select", "OfType", "Distinct", "ToArray", "ToList"];

/// A list on the way through the chain.
struct Listed {
    code: String,
    item: Ty,
    /// The member a `Where` has seen to be there in every row.
    there: Option<String>,
}

/// A value a copy of which cannot be told from the value.
fn is_value(ty: &Ty) -> bool {
    match ty {
        Ty::Option(inner) => is_value(inner),
        Ty::Str | Ty::Int(_) | Ty::Guid | Ty::Bool => true,
        _ => false,
    }
}

/// `conv_list` walked, each `name` handled by `each`.
fn step(list: &str, name: &str, first: &str, each: &str) -> String {
    format!(
        "{{ let conv_list = {list}; let mut conv_out = Vec::new(); {first}for {name} in conv_list {{ {each} }} conv_out }}"
    )
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// A whole chain that ends in `ToArray` or `ToList`.
    pub(super) fn list_chain(&mut self, node: Node<'t>) -> Option<Value> {
        let (on, name, arguments) = self.method_call(node)?;
        (matches!(name, "ToArray" | "ToList") && arguments.is_empty()).then_some(())?;
        self.steps_are_enumerable()?;
        let list = self.list_of(on)?;
        is_value(&list.item).then(|| (list.code, Ty::Vec(Box::new(list.item))))
    }

    /// A method of the project with one of the names may be an extension that
    /// C# picks instead.
    fn steps_are_enumerable(&self) -> Option<()> {
        let own = self.file.project.files.iter().any(|file| {
            file.symbols
                .iter()
                .any(|s| s.kind == SymbolKind::Method && STEPS.contains(&s.name.as_str()))
        });
        (!own).then_some(())
    }

    /// Whether a call of this name is LINQ's own step: it reaches nothing
    /// but the list and what its lambda calls.
    pub(super) fn linq_step(&self, name: &str) -> bool {
        (STEPS.contains(&name) || name == "OfType<string>" && self.edit_open())
            && self.steps_are_enumerable().is_some()
    }

    /// `list.Select(x => new T { P = x })` over strings, not ended: the list's
    /// code, `T` and `P`.
    pub(super) fn made_of_strings(&mut self, node: Node<'t>) -> Option<(String, &'f str, &'f str)> {
        let (on, name, arguments) = self.method_call(node)?;
        let [only] = arguments[..] else { return None };
        (name == "Select").then_some(())?;
        self.steps_are_enumerable()?;
        let (of, made) = self.lambda(only)?;
        (made.kind() == "object_creation_expression"
            && made
                .child_by_field_name("arguments")
                .is_none_or(|a| children(a).is_empty()))
        .then_some(())?;
        let [set] = children(made.child_by_field_name("initializer")?)[..] else {
            return None;
        };
        (set.kind() == "assignment_expression"
            && operator(self.file, set) == "="
            && text(self.file, set.child_by_field_name("right")?) == of)
            .then_some(())?;
        let property = text(self.file, set.child_by_field_name("left")?);
        let class = text(self.file, made.child_by_field_name("type")?);
        let list = self.list_of(on)?;
        (list.item == Ty::Str).then_some((list.code, class, property))
    }

    fn list_of(&mut self, node: Node<'t>) -> Option<Listed> {
        let plain = |code: String, item: Ty| Listed {
            code,
            item,
            there: None,
        };
        match node.kind() {
            "parenthesized_expression" => self.list_of(node.named_child(0)?),
            "conditional_expression" => {
                let test = self.typed(node.child_by_field_name("condition")?, &Ty::Bool)?;
                let first = self.list_of(node.child_by_field_name("consequence")?)?;
                let second = self.list_of(node.child_by_field_name("alternative")?)?;
                (first.item == second.item).then_some(())?;
                Some(plain(
                    format!("if {test} {{ {} }} else {{ {} }}", first.code, second.code),
                    first.item,
                ))
            }
            "binary_expression" => {
                (operator(self.file, node) == "??").then_some(())?;
                let right = node.child_by_field_name("right")?;
                (syntax::canonical(right, &self.file.source.text) == "[]").then_some(())?;
                let left = node.child_by_field_name("left")?;
                let (code, ty) = match self.place(left) {
                    Some(found) => found,
                    None => self.behind_getter(left)?,
                };
                let Ty::Option(inner) = ty else { return None };
                let Ty::Vec(item) = *inner else { return None };
                Some(plain(format!("{code}.clone().unwrap_or_default()"), *item))
            }
            "invocation_expression" => {
                let (on, name, arguments) = self.method_call(node)?;
                if let ("Select", [only]) = (name, &arguments[..])
                    && let Some((code, item)) = self.rows_selected(on, *only)
                {
                    return Some(plain(code, item));
                }
                let list = self.list_of(on)?;
                match (name, &arguments[..]) {
                    ("Where", [only]) => match self.absent_code(&list.code, &list.item, *only) {
                        Some(code) => Some(Listed { code, ..list }),
                        None => self.kept(list, *only),
                    },
                    ("Select", [only]) => self.mapped_to(list, *only),
                    ("OfType<string>", []) => {
                        let item = match &list.item {
                            Ty::Option(inner) if **inner == Ty::Str => Ty::Str,
                            _ => return None,
                        };
                        Some(plain(
                            format!(
                                "{{ let conv_list = {}; conv_list.into_iter().flatten().collect::<Vec<String>>() }}",
                                list.code
                            ),
                            item,
                        ))
                    }
                    ("Distinct", given) => {
                        // Text is compared ordinally, with or without saying so.
                        let ordinal = match given {
                            [] => true,
                            [one] => text(self.file, *one) == "StringComparer.Ordinal",
                            _ => false,
                        };
                        let strings = matches!(&list.item, Ty::Str)
                            || matches!(&list.item, Ty::Option(inner) if **inner == Ty::Str);
                        (ordinal && strings).then_some(())?;
                        let code = step(
                            &list.code,
                            "conv_item",
                            "let mut conv_seen = std::collections::BTreeSet::new(); ",
                            "if conv_seen.insert(conv_item.clone()) { conv_out.push(conv_item); }",
                        );
                        Some(Listed { code, ..list })
                    }
                    _ => None,
                }
            }
            _ => {
                let (code, ty) = self.place(node)?;
                let Ty::Vec(item) = ty else { return None };
                Some(plain(format!("{code}.clone()"), *item))
            }
        }
    }

    /// `value.Property` whose getter only returns a field of the class: the
    /// field. Its rows are copied, so only where the edit switch is open.
    fn behind_getter(&mut self, node: Node<'t>) -> Option<Value> {
        self.edit_open().then_some(())?;
        (node.kind() == "member_access_expression").then_some(())?;
        let name = text(self.file, node.child_by_field_name("name")?);
        let (code, Ty::Class(id)) = self.place(node.child_by_field_name("expression")?)? else {
            return None;
        };
        let project = &self.file.project;
        let class = project.symbol(&id)?;
        let property = project
            .members(&class.id)
            .iter()
            .find(|m| m.kind == SymbolKind::Property && m.name == name)?;
        let getter = self.file.getter_body(property)?;
        let field = project.fields(class).into_iter().find(|f| {
            [
                format!("=>{};", f.source),
                format!("{{return{};}}", f.source),
            ]
            .contains(&getter)
        })?;
        Some((format!("{code}.{}", field.name), field.ty?))
    }

    /// The lambda's body, with its own name declared as a row of the list.
    fn inside<T>(
        &mut self,
        lambda: Node<'t>,
        item: &Ty,
        work: impl FnOnce(&mut Self, &str, &'f str, Node<'t>) -> Option<T>,
    ) -> Option<T> {
        let (of, body) = self.lambda(lambda)?;
        (!self.locals.contains_key(of)).then_some(())?;
        // Nothing in it may call, assign or wait.
        walk(body)
            .into_iter()
            .all(|n| {
                !matches!(
                    n.kind(),
                    "invocation_expression" | "await_expression" | "assignment_expression"
                )
            })
            .then_some(())?;
        let name = ident(of);
        self.declare(of, name.clone(), item.clone(), false);
        let done = work(self, &name, of, body);
        self.locals.remove(of);
        done
    }

    /// The member `x.M` of the lambda's own `x`.
    fn own_member(&self, node: Node<'t>, of: &str) -> Option<&'f str> {
        (node.kind() == "member_access_expression").then_some(())?;
        let target = node.child_by_field_name("expression")?;
        (text(self.file, target) == of).then_some(())?;
        Some(text(self.file, node.child_by_field_name("name")?))
    }

    /// `x.M is not null` or `x.M != null`: the member asked.
    fn asked_there(&self, body: Node<'t>, of: &str) -> Option<Node<'t>> {
        let written = syntax::canonical(body, &self.file.source.text);
        let asked = written
            .strip_suffix(" is not null")
            .or_else(|| written.strip_suffix("!=null"))?;
        let member = children(body).into_iter().next()?;
        self.own_member(member, of)?;
        (syntax::canonical(member, &self.file.source.text) == asked).then_some(member)
    }

    fn kept(&mut self, list: Listed, lambda: Node<'t>) -> Option<Listed> {
        let item = list.item.clone();
        self.inside(lambda, &item, |tx, name, of, body| {
            let (test, there) = match tx.asked_there(body, of) {
                Some(member) => {
                    let (code, ty) = tx.place(member)?;
                    matches!(ty, Ty::Option(_)).then_some(())?;
                    let there = tx.own_member(member, of)?.to_owned();
                    (format!("{code}.is_some()"), Some(there))
                }
                None => (tx.typed(body, &Ty::Bool)?, list.there.clone()),
            };
            (!test.contains('?') && !test.contains(".await")).then_some(())?;
            let code = step(
                &list.code,
                name,
                "",
                &format!("let conv_keep = {{ let {name} = {name}.clone(); {test} }}; if conv_keep {{ conv_out.push({name}); }}"),
            );
            Some(Listed {
                code,
                item: list.item.clone(),
                there,
            })
        })
    }

    fn mapped_to(&mut self, list: Listed, lambda: Node<'t>) -> Option<Listed> {
        let item = list.item.clone();
        self.inside(lambda, &item, |tx, name, of, body| {
            let forgiven =
                body.kind() == "postfix_unary_expression" && syntax::operator_token(body) == "!";
            let value = if forgiven { body.named_child(0)? } else { body };
            let (code, ty) = tx.expr(value, None)?;
            (!code.contains('?') && !code.contains(".await")).then_some(())?;
            let (ty, each) = match ty {
                // `!` checks nothing: only a member just seen to be there.
                Ty::Option(inner) if forgiven => {
                    let member = tx.own_member(value, of)?;
                    (list.there.as_deref() == Some(member)).then_some(())?;
                    (
                        *inner,
                        format!(
                            "if let Some(conv_value) = {code} {{ conv_out.push(conv_value); }}"
                        ),
                    )
                }
                ty => (ty, format!("conv_out.push({code});")),
            };
            is_value(&ty).then_some(())?;
            Some(Listed {
                code: step(&list.code, name, "", &each),
                item: ty,
                there: None,
            })
        })
    }
}
