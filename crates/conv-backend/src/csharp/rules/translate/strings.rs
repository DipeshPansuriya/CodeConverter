//! String calls with .NET's meaning, written out in place (row 2920): invariant
//! lower case, `Trim()`, `s[..n]` in UTF-16 units and `Replace` of a
//! `[GeneratedRegex]` of one character class or literal, with or without `+`.
//! Every other pattern is refused.

use tree_sitter::Node;

use super::{Tx, Ty, Value, children, text};
use crate::csharp::rules::known::{self, Atom};
use crate::csharp::syntax;

/// `source.Replace` of a pattern, `with` being the Rust literal put in.
fn replaced(source: &str, found: &Atom, with: &str) -> String {
    let Atom { test, run } = found;
    let put = if *run {
        format!("if !conv_run {{ conv_out.push_str({with}); }} conv_run = true;")
    } else {
        // .NET matches each half of a surrogate pair by itself.
        format!("for _ in 0..conv_c.len_utf16() {{ conv_out.push_str({with}); }}")
    };
    let (start, after) = if *run {
        ("let mut conv_run = false; ", " conv_run = false;")
    } else {
        ("", "")
    };
    format!(
        "{{ let mut conv_out = String::new(); {start}for conv_c in {source}.chars() {{ if {test} {{ {put} }} else {{ conv_out.push(conv_c);{after} }} }} conv_out }}"
    )
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// The pattern of the `[GeneratedRegex]` method `name` of the class this
    /// function is in, as [`known::pattern`] proves it.
    fn generated(&self, name: &str) -> Option<Atom> {
        let mut class = self.function;
        while class.kind() != "class_declaration" {
            class = class.parent()?;
        }
        let mut found = children(class.child_by_field_name("body")?)
            .into_iter()
            .filter(|m| {
                m.kind() == "method_declaration"
                    && m.child_by_field_name("name")
                        .is_some_and(|n| text(self.file, n) == name)
            });
        let method = found.next()?;
        found.next().is_none().then_some(())?;
        known::pattern(&self.file.source.text, method)
    }

    pub(super) fn text_call(&mut self, node: Node<'t>) -> Option<Value> {
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let target = function.child_by_field_name("expression")?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let arguments = self.arguments(node)?;
        match (name, &arguments[..]) {
            ("ToLowerInvariant" | "Trim", []) => {
                // A string the call gives is read as well as a local.
                let (code, ty) = match target.kind() {
                    "invocation_expression" => self.text_call(target)?,
                    "element_access_expression" => self.cut(target)?,
                    _ => self.place(target)?,
                };
                (ty == Ty::Str).then_some(())?;
                let code = if name == "Trim" {
                    format!("{code}.trim().to_string()")
                } else {
                    // Simple case mapping, one for one; .NET keeps U+0130.
                    format!(
                        "{code}.chars().map(|conv_c| if conv_c == '\\u{{130}}' {{ conv_c }} else {{ conv_c.to_lowercase().next().unwrap_or(conv_c) }}).collect::<String>()"
                    )
                };
                Some((code, Ty::Str))
            }
            ("Replace", [input, with]) => {
                (target.kind() == "invocation_expression").then_some(())?;
                (self.arguments(target)?.is_empty()).then_some(())?;
                let method = target.child_by_field_name("function")?;
                (method.kind() == "identifier").then_some(())?;
                let found = self.generated(text(self.file, method))?;
                let with = syntax::string_value(*with, &self.file.source.text)?;
                // `$` names a group.
                (!with.contains('$')).then_some(())?;
                let (source, ty) = self.place(*input)?;
                (ty == Ty::Str).then_some(())?;
                Some((
                    replaced(&source, &found, &syntax::rust_string(&with)),
                    Ty::Str,
                ))
            }
            _ => None,
        }
    }

    /// `text[..end]`: the first `end` UTF-16 units. Half a surrogate pair
    /// becomes U+FFFD, as .NET writes it out.
    pub(super) fn cut(&mut self, node: Node<'t>) -> Option<Value> {
        let target = node.child_by_field_name("expression")?;
        let [argument] = children(node.child_by_field_name("subscript")?)[..] else {
            return None;
        };
        let range = argument.named_child(0)?;
        (range.kind() == "range_expression" && text(self.file, range).starts_with(".."))
            .then_some(())?;
        let [end] = children(range)[..] else {
            return None;
        };
        let (source, ty) = self.place(target)?;
        (ty == Ty::Str).then_some(())?;
        let end = self.typed(end, &Ty::Int("i32"))?;
        self.raises = true;
        Some((
            format!(
                "{{ let conv_units: Vec<u16> = {source}.encode_utf16().collect(); let conv_end = usize::try_from({end}).ok().filter(|n| *n <= conv_units.len()).ok_or_else(|| AppError::internal(\"ArgumentOutOfRangeException\"))?; String::from_utf16_lossy(&conv_units[..conv_end]) }}"
            ),
            Ty::Str,
        ))
    }
}
