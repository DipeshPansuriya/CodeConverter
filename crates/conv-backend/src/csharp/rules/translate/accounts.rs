//! What the bodies of account handlers need beyond the other rules (row 3025).
//! All of it behind `Project::accounts`.

use conv_core::model::{Symbol, SymbolId, SymbolKind};
use tree_sitter::Node;

use super::{Tx, Ty, Value, children, mapper, text, walk};
use crate::csharp::rules::token;

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    /// `value.Property` whose getter only returns a field of the class:
    /// the field is read.
    pub(super) fn backed(&self, class: &Symbol, code: &str, name: &str) -> Option<Value> {
        if !self.file.project.accounts() {
            return None;
        }
        let project = &self.file.project;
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

    /// `a ?? throw e` where `a` is no read of the database: the value, or the
    /// answer of `e`.
    pub(super) fn or_refused(&mut self, left: Node<'t>, right: Node<'t>) -> Option<Value> {
        (self.file.project.accounts() && right.kind() == "throw_expression").then_some(())?;
        let (value, Ty::Option(inner)) = self.place(left)? else {
            return None;
        };
        (inner.is_value() || *inner == Ty::Str).then_some(())?;
        let (error, ty) = self.expr(right.named_child(0)?, None)?;
        (ty == Ty::Response(None)).then_some(())?;
        let copy = if inner.is_copy() { "" } else { ".clone()" };
        Some((
            format!("match {value}{copy} {{ Some(v) => v, None => return Err({error}) }}"),
            *inner,
        ))
    }

    /// A call on `string`, or on a field that holds the token writer, the
    /// hasher or a mapper: what runs there reaches no context.
    pub(super) fn rule_written(&self, holder: Option<&Ty>, root: &str) -> bool {
        if !self.file.project.accounts() {
            return false;
        }
        if root == "string" {
            return true;
        }
        let Some(Ty::Shared(id)) = holder else {
            return false;
        };
        let project = &self.file.project;
        self.is_hasher(id)
            || project.symbol(id).is_some_and(|c| {
                mapper::is_mapper(project, c)
                    || project.token().is_some_and(|found| {
                        id.0.split_once('#')
                            .is_some_and(|(path, _)| found.writes(path, &c.name))
                    })
            })
    }

    /// `new ObjectResult(value) { StatusCode = StatusCodes.StatusNNN }`, or
    /// `new(..)` where the action returns an `ObjectResult`: an object as JSON
    /// with that status. `None`: not this shape.
    pub(super) fn object_result(&mut self, node: Node<'t>) -> Option<Option<String>> {
        (self.file.project.accounts()
            && matches!(
                node.kind(),
                "object_creation_expression" | "implicit_object_creation_expression"
            ))
        .then_some(())?;
        let written = node.child_by_field_name("type").map(|t| text(self.file, t));
        let declared = text(self.file, self.function.child_by_field_name("returns")?);
        (written.or_else(|| declared.trim_end_matches('>').rsplit('<').next())
            == Some("ObjectResult"))
        .then_some(())?;
        Some(self.status_object(node))
    }

    fn status_object(&mut self, node: Node<'t>) -> Option<String> {
        let mut parts = children(node).into_iter();
        let list = parts.clone().find(|c| c.kind() == "argument_list")?;
        let initial = parts.find(|c| c.kind() == "initializer_expression")?;
        let [argument] = children(list)[..] else {
            return None;
        };
        let [set] = children(initial)[..] else {
            return None;
        };
        (text(self.file, set.child_by_field_name("left")?) == "StatusCode").then_some(())?;
        let status = text(self.file, set.child_by_field_name("right")?);
        let status = status.strip_prefix("StatusCodes.Status")?.get(..3)?;
        let status = match status {
            "200" => "OK",
            "201" => "CREATED",
            "202" => "ACCEPTED",
            _ => return None,
        };
        let (code, ty) = self.expr(argument.named_child(0)?, None)?;
        // A string is plain text and a null writes nothing: objects only.
        matches!(ty, Ty::Class(_)).then_some(())?;
        self.file.project.serialisable(&ty).then_some(())?;
        Some(format!(
            "crate::conv_runtime::json(axum::http::StatusCode::{status}, &({code}))"
        ))
    }

    /// A save in the one `if` of the body, with no `else`, after which the body
    /// asks nothing of the context: nothing else can be saved or lost.
    pub(super) fn last_branch(&self, statement: Node<'t>, holder: Node<'t>) -> Option<()> {
        self.file.project.accounts().then_some(())?;
        let block = statement.parent()?;
        let branch = block.parent()?;
        let body = branch.parent()?;
        (block.kind() == "block"
            && branch.kind() == "if_statement"
            && branch.child_by_field_name("alternative").is_none()
            && body.parent()?.id() == self.function.id())
        .then_some(())?;
        let holder = text(self.file, holder);
        (!walk(self.function).into_iter().any(|n| {
            n.kind() == "identifier"
                && n.start_byte() >= branch.end_byte()
                && text(self.file, n) == holder
        }))
        .then_some(())
    }

    /// The row of `AddAsync(row, token)`.
    pub(super) fn added_alone(&self, arguments: &[Node<'t>]) -> Option<Node<'t>> {
        match arguments {
            [row] => Some(*row),
            [row, token] if self.is_token(*token) => Some(*row),
            _ => None,
        }
    }

    /// Whether a `throw` of this body ends the request with nothing saved:
    /// no `try` can catch it and go on to a save.
    pub(super) fn refusals_end(&self) -> bool {
        self.file.project.accounts()
            && !walk(self.function)
                .iter()
                .any(|n| n.kind() == "try_statement")
    }

    /// `PasswordVerificationResult.Name`, where the project has the hasher.
    pub(super) fn verified(&self, written: &str, name: &str) -> Option<Value> {
        let project = &self.file.project;
        (self.file.project.accounts()
            && written == "PasswordVerificationResult"
            && !project.declares(written)
            && project.token().is_some())
        .then_some(())?;
        let variant = match name {
            "Failed" => "Failed",
            "Success" => "Success",
            "SuccessRehashNeeded" => "Rehash",
            _ => return None,
        };
        Some((
            format!("crate::conv_auth::Verified::{variant}"),
            Ty::Enum(SymbolId(token::VERIFIED.to_owned())),
        ))
    }

    /// Whether `class` is the password hasher of the app.
    pub(super) fn is_hasher(&self, class: &SymbolId) -> bool {
        let project = &self.file.project;
        project
            .symbol(class)
            .is_some_and(|c| token::is_hasher(project, c))
    }

    /// An argument of the hasher: it only reads, so it takes a copy. A
    /// `string?` for a `string` that is `null` makes the hasher of .NET throw,
    /// so the request ends there with a 500.
    pub(super) fn for_hasher(&mut self, argument: Node<'t>, wanted: &Ty) -> Option<String> {
        if matches!(wanted, Ty::Vec(_)) {
            if let Some((empty, _)) = self.no_items(argument, Some(wanted)) {
                return Some(empty);
            }
            let (value, ty) = self.place(argument)?;
            return (ty == *wanted).then(|| format!("{value}.clone()"));
        }
        (*wanted == Ty::Str).then_some(())?;
        let (value, Ty::Option(inner)) = self.place(argument)? else {
            return None;
        };
        (*inner == Ty::Str).then(|| {
            format!(
                "match {value}.clone() {{ Some(v) => v, None => return Err(AppError::internal(\"ArgumentNullException\")) }}"
            )
        })
    }

    /// `[]` where a list or array is expected: a new empty one.
    pub(super) fn no_items(&self, node: Node<'t>, wanted: Option<&Ty>) -> Option<Value> {
        let wanted @ Ty::Vec(_) = wanted? else {
            return None;
        };
        (self.file.project.accounts()
            && node.kind() == "collection_expression"
            && node.named_child_count() == 0)
            .then(|| ("Vec::new()".to_owned(), wanted.clone()))
    }

    /// Two `string?` compared with `==` or `!=`: ordinal, and `null` equals
    /// `null`, as `Option<String>` does.
    pub(super) fn same_texts(&self, ty: &Ty) -> bool {
        self.file.project.accounts() && matches!(ty, Ty::Option(inner) if **inner == Ty::Str)
    }
}
