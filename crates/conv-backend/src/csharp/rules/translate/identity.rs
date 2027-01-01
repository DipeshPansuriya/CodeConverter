//! The signed-in person (row 2919): one method shape that reads a claim of the
//! request. The claim comes from `conv_db::signed_in_claim` and nowhere else.

use tree_sitter::Node;

use super::{Tx, Ty, text, walk};

/// The body with every blank removed; `@F` the accessor, `@V` the claim's
/// value, `@C` and `@P` the two literals, `@L` the prefix length, `@N` the number.
const SHAPE: &str = "{var@V=@F.HttpContext?.User.FindFirst(@C)?.Value;return@Visnotnull&&@V.StartsWith(@P,StringComparison.Ordinal)&&int.TryParse(@V[@L..],NumberStyles.None,CultureInfo.InvariantCulture,outvar@N)&&@N>0?@N:null;}";

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    pub(in crate::csharp::rules) fn current_user(&mut self, body: Node<'t>) -> Option<String> {
        (self.ret == Ty::Option(Box::new(Ty::Int("i32")))).then_some(())?;
        let fields = self.file.project.fields(self.owner);
        let mut callers = fields
            .iter()
            .filter(|f| matches!(&f.ty, Some(Ty::Shared(id)) if self.file.project.is_caller(id)));
        let caller = callers.next()?;
        let literals: Vec<&str> = walk(body)
            .into_iter()
            .filter(|n| n.kind() == "string_literal")
            .map(|n| text(self.file, n))
            .collect();
        let [claim, prefix] = literals.as_slice() else {
            return None;
        };
        let plain = |s: &str| -> Option<String> {
            let inner = s.strip_prefix('"')?.strip_suffix('"')?;
            inner
                .chars()
                .all(|c| c.is_ascii_graphic() && c != '\\' && c != '"')
                .then(|| inner.to_owned())
        };
        let (claim_text, prefix_text) = (plain(claim)?, plain(prefix)?);
        let name_of = |kind: &str| {
            walk(body)
                .into_iter()
                .find(|n| n.kind() == kind)
                .and_then(|n| n.child_by_field_name("name"))
                .map(|n| text(self.file, n))
        };
        let value = name_of("variable_declarator")?;
        let number = name_of("declaration_expression")?;
        let shape = SHAPE
            .replace("@F", &caller.source)
            .replace("@V", value)
            .replace("@N", number)
            .replace("@L", &prefix_text.len().to_string())
            .replace("@C", claim)
            .replace("@P", prefix);
        let written: String = text(self.file, body)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let written = written
            .replace("System.Globalization.", "")
            .replace("System.StringComparison", "StringComparison");
        (written == shape).then_some(())?;
        // `NumberStyles.None`: digits only, and .NET passes over trailing NULs.
        Some(format!(
            "        let conv_value = self.{}.claim({claim_text:?});\n        return Ok(conv_value.as_deref().and_then(|v| v.strip_prefix({prefix_text:?})).map(|v| v.trim_end_matches('\\0')).filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).and_then(|v| v.parse::<i32>().ok()).filter(|v| *v > 0));\n",
            caller.name
        ))
    }
}
