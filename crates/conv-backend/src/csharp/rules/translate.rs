//! Statements and expressions of rule book 3. Every function returns `None`
//! when the exact Rust form is not certain: the body is then a hole.

use std::collections::{BTreeSet, HashMap};

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::body::{self, children, text, walk};
use super::items::File;
use super::types::{Kind, Ty, has};
use crate::csharp::syntax;
use crate::rustgen::ident;

mod accounts;
#[cfg(test)]
mod accounts_tests;
mod calls;
#[cfg(test)]
mod calls_tests;
mod changes;
mod defaults;
#[cfg(test)]
mod defaults_tests;
mod edit;
#[cfg(test)]
mod edit_tests;
mod identity;
#[cfg(test)]
mod layers_tests;
mod listed;
#[cfg(test)]
mod listed_tests;
mod loops;
#[cfg(test)]
mod loops_tests;
pub(super) mod mapper;
mod queries;
mod rows;
#[cfg(test)]
mod rows_tests;
mod session;
mod sets;
#[cfg(test)]
mod sets_tests;
mod strings;
#[cfg(test)]
mod strings_tests;
mod tracker;
#[cfg(test)]
mod tracker_tests;
mod writes;
use defaults::Argument;

type Value = (String, Ty);

/// Deeper source is left to a person: the recursion must not end the stack.
const MAX_DEPTH: usize = 48;

#[derive(Clone)]
struct Local {
    name: String,
    ty: Ty,
    /// Owned here, so its members may be changed and it may be moved.
    owned: bool,
    /// Declared by the body with `let mut`; a parameter is not.
    assignable: bool,
}

pub(super) struct Tx<'f, 'a, 't> {
    pub(super) file: &'f File<'a, 't>,
    owner: &'f Symbol,
    /// The whole function, to see whether a name is used again.
    function: Node<'t>,
    locals: HashMap<String, Local>,
    ret: Ty,
    pub(super) codes: BTreeSet<&'static str>,
    /// The translation can return an error: a constructor or a start value
    /// cannot hold it.
    pub(super) raises: bool,
    /// How deep the translation is in its own recursion.
    depth: usize,
    /// The lines made for each statement, by its start byte.
    pub(super) written: Vec<(usize, String)>,
    /// Entity queries the body runs with tracking.
    tracked: u8,
    /// The last query read one row that EF tracks.
    loaded: bool,
    /// What the body's `DbContext` tracks.
    unit: writes::Unit,
    /// The graph read into the change tracker, if the body uses it.
    graph: Option<tracker::Graph>,
    /// The reads and writes of a body of several tracked rows.
    session: Option<session::Session<'t>>,
    /// The query being written also reads the columns with no property.
    shadow: bool,
    /// The locals that hold a query not run yet.
    built: HashMap<String, queries::built::Built>,
    /// The rows the lambdas around a condition name.
    rows: Vec<queries::built::Row>,
}

pub(super) fn decimal(written: &str) -> Option<String> {
    let (whole, part) = written.split_once('.').unwrap_or((written, ""));
    let digits = format!("{whole}{part}").replace('_', "");
    let mantissa: i64 = digits.parse().ok()?;
    let scale = u32::try_from(part.replace('_', "").len()).ok()?;
    (scale <= 18).then(|| format!("rust_decimal::Decimal::new({mantissa}, {scale})"))
}

/// `: this(..)`, not `: base(..)`.
pub(super) fn chains_this(chain: Node<'_>) -> bool {
    let mut cursor = chain.walk();
    chain.children(&mut cursor).any(|c| c.kind() == "this")
}

/// `12.50`: digits on both sides of one dot, and nothing else.
fn fraction(written: &str) -> Option<String> {
    let (whole, part) = written.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && digits(part)).then(|| format!("{whole}.{part}"))
}

/// Receiver of a method call on an integer: a bare literal has no type, and
/// `-x.f()` is `-(x.f())`.
fn receiver(code: &str, ty: &Ty) -> String {
    let digits = code.strip_prefix('-').unwrap_or(code);
    match ty {
        Ty::Int(name) if digits.bytes().all(|b| b.is_ascii_digit()) => {
            let typed = format!("{code}_{name}");
            if code == digits {
                typed
            } else {
                format!("({typed})")
            }
        }
        _ if code.starts_with('-') || has_operator(code) => format!("({code})"),
        _ => code.to_owned(),
    }
}

/// Whether the text is more than one postfix expression: it has a space
/// outside brackets and strings.
fn has_operator(code: &str) -> bool {
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    code.chars().any(|c| {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            return false;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == ' ' && depth == 0
    })
}

/// `a + b` with the meaning C# gives it. Integers wrap, said in the code, so
/// that neither the build profile nor `cargo build`'s lint on a constant
/// overflow changes it.
fn arithmetic(a: &str, op: &str, b: &str, ty: &Ty) -> String {
    let method = match (op, ty) {
        ("+", Ty::Int(_)) => "wrapping_add",
        ("-", Ty::Int(_)) => "wrapping_sub",
        ("*", Ty::Int(_)) => "wrapping_mul",
        _ => return format!("{a} {op} {b}"),
    };
    format!("{}.{method}({b})", receiver(a, ty))
}

/// What `CheckForOverflowUnderflow` of the project says.
#[derive(Clone, Copy, PartialEq)]
enum Overflow {
    Wraps,
    Fails,
    Unknown,
}

pub(super) fn operator<'a>(file: &'a File<'_, '_>, node: Node<'_>) -> &'a str {
    node.child_by_field_name("operator")
        .map_or("", |o| text(file, o))
}

impl<'f, 'a, 't> Tx<'f, 'a, 't> {
    pub(super) fn new(
        file: &'f File<'a, 't>,
        owner: &'f Symbol,
        function: Node<'t>,
        ret: Ty,
    ) -> Self {
        Self {
            file,
            owner,
            function,
            locals: HashMap::new(),
            ret,
            codes: BTreeSet::new(),
            raises: false,
            depth: 0,
            written: Vec::new(),
            tracked: 0,
            loaded: false,
            unit: writes::Unit::default(),
            graph: None,
            session: None,
            shadow: false,
            built: HashMap::new(),
            rows: Vec::new(),
        }
    }

    fn overflow(&self) -> Overflow {
        let said = self.file.index.settings.get("CheckForOverflowUnderflow");
        match said.map(String::as_str) {
            None | Some("false") => Overflow::Wraps,
            Some("true") => Overflow::Fails,
            Some(_) => Overflow::Unknown,
        }
    }

    /// `a + b` as the project wants it; `None` if its setting is unknown.
    fn computed(&mut self, a: &str, op: &str, b: &str, ty: &Ty) -> Option<String> {
        let integer = matches!(ty, Ty::Int(_)) && matches!(op, "+" | "-" | "*");
        // C# computes a constant while compiling, and refuses an overflow.
        let constant = [a, b].iter().all(|v| v.bytes().all(|c| c.is_ascii_digit()));
        if !integer || constant || self.overflow() == Overflow::Wraps {
            return Some(arithmetic(a, op, b, ty));
        }
        (self.overflow() == Overflow::Fails).then_some(())?;
        let method = match op {
            "+" => "checked_add",
            "-" => "checked_sub",
            _ => "checked_mul",
        };
        Some(self.checked(&receiver(a, ty), &format!("{method}({b})")))
    }

    fn checked(&mut self, value: &str, call: &str) -> String {
        self.raises = true;
        format!("{value}.{call}.ok_or_else(|| AppError::internal(\"OverflowException\"))?")
    }

    fn deeper<T>(&mut self, work: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let found = work(self);
        self.depth -= 1;
        found
    }

    pub(super) fn declare(&mut self, source: &str, name: String, ty: Ty, owned: bool) {
        self.locals.insert(
            source.to_owned(),
            Local {
                name,
                ty,
                owned,
                assignable: false,
            },
        );
    }

    /// Notes what a value used by the body carries with it.
    fn carry(&mut self, value: Option<Value>) -> Option<Value> {
        if let Some((_, ty)) = &value {
            self.file.project.carried(ty, &mut self.codes);
        }
        value
    }

    fn rust(&self, ty: &Ty) -> String {
        self.file.project.rust(ty, &self.file.uses)
    }

    /// A field of this class: its output name and type.
    fn field(&self, name: &str) -> Option<Value> {
        let field = self
            .file
            .project
            .fields(self.owner)
            .into_iter()
            .find(|f| f.source == name)?;
        Some((field.name, field.ty?))
    }

    fn is_static_method(&self) -> bool {
        self.function
            .children(&mut self.function.walk())
            .any(|c| c.kind() == "modifier" && text(self.file, c) == "static")
    }

    /// Whether the value may be moved: nothing reads the name later, and the
    /// move is not repeated by a loop.
    fn last_use(&self, node: Node<'t>) -> bool {
        let name = text(self.file, node);
        let mut above = node.parent();
        while let Some(parent) = above.filter(|p| p.id() != self.function.id()) {
            if matches!(
                parent.kind(),
                "foreach_statement" | "for_statement" | "while_statement" | "do_statement"
            ) {
                return false;
            }
            above = parent.parent();
        }
        !walk(self.function).into_iter().any(|n| {
            n.kind() == "identifier"
                && n.start_byte() > node.start_byte()
                && text(self.file, n) == name
        })
    }

    /// An expression that names a stored value, without a copy of it.
    pub(super) fn place(&mut self, node: Node<'t>) -> Option<Value> {
        let found = self.stored(node);
        // A field holds `null` if nullable is off; a local of the body does not.
        if let Some((code, ty)) = &found
            && code.contains('.')
            && ty.is_reference()
            && !self.file.nullable_on()
        {
            self.codes.insert("BE-W013");
        }
        self.carry(found)
    }

    fn stored(&mut self, node: Node<'t>) -> Option<Value> {
        self.deeper(|tx| tx.named(node))
    }

    fn named(&mut self, node: Node<'t>) -> Option<Value> {
        match node.kind() {
            "identifier" => {
                let name = text(self.file, node);
                if let Some(local) = self.locals.get(name) {
                    return Some((local.name.clone(), local.ty.clone()));
                }
                if self.is_static_method() {
                    return None;
                }
                self.field(name).map(|(n, t)| (format!("self.{n}"), t))
            }
            "member_access_expression" => {
                let target = node.child_by_field_name("expression")?;
                let name = text(self.file, node.child_by_field_name("name")?);
                if text(self.file, target) == "this" {
                    return self.field(name).map(|(n, t)| (format!("self.{n}"), t));
                }
                let (code, Ty::Class(id)) = self.place(target)? else {
                    return None;
                };
                let class = self.file.project.symbol(&id)?;
                // A class of this library's kind has its members as fields.
                if self.file.project.kind(class) != Kind::Data {
                    return None;
                }
                let found = self
                    .file
                    .project
                    .fields(class)
                    .into_iter()
                    .find(|f| f.source == name);
                let Some(field) = found else {
                    return self.backed(class, &code, name);
                };
                Some((format!("{code}.{}", field.name), field.ty?))
            }
            _ => None,
        }
    }

    /// A stored value taken by value.
    fn read(&mut self, node: Node<'t>) -> Option<Value> {
        let (code, ty) = self.place(node)?;
        if ty.is_copy() {
            return Some((code, ty));
        }
        if ty.is_value() {
            return Some((format!("{code}.clone()"), ty));
        }
        // A list or object: C# would share it, so only its last use may take it.
        let owned = node.kind() == "identifier"
            && self
                .locals
                .get(text(self.file, node))
                .is_some_and(|l| l.owned);
        if owned && self.last_use(node) {
            self.codes.insert("BE-W005");
            return Some((code, ty));
        }
        // `x.Member` where the body owns `x` and never reads it again.
        if node.kind() == "member_access_expression"
            && let Some(target) = node.child_by_field_name("expression")
            && target.kind() == "identifier"
            && self
                .locals
                .get(text(self.file, target))
                .is_some_and(|l| l.owned && matches!(l.ty, Ty::Class(_)))
            && self.last_use(target)
        {
            self.codes.insert("BE-W005");
            return Some((code, ty));
        }
        None
    }

    pub(super) fn coerce(&mut self, code: String, from: &Ty, to: &Ty) -> Option<String> {
        if from == to {
            return Some(code);
        }
        match (from, to) {
            (Ty::Int("i32" | "i16" | "u8" | "u16"), Ty::Int("i64")) => {
                Some(format!("i64::from({code})"))
            }
            (Ty::Int("i32" | "i16" | "u8"), Ty::Float("f64")) => Some(format!("f64::from({code})")),
            (Ty::Int(_), Ty::Decimal) => Some(format!("rust_decimal::Decimal::from({code})")),
            (from, Ty::Option(inner)) if !matches!(from, Ty::Option(_)) => {
                self.coerce(code, from, inner).map(|c| format!("Some({c})"))
            }
            _ => None,
        }
    }

    pub(super) fn typed(&mut self, node: Node<'t>, wanted: &Ty) -> Option<String> {
        let (code, ty) = self.expr(node, Some(wanted))?;
        self.coerce(code, &ty, wanted)
    }

    pub(super) fn string_literal(&mut self, node: Node<'t>) -> Option<String> {
        syntax::string_value(node, &self.file.source.text).map(|v| syntax::rust_string(&v))
    }

    fn literal(&mut self, node: Node<'t>, wanted: Option<&Ty>) -> Option<Value> {
        let written = text(self.file, node);
        let mut wanted = wanted;
        while let Some(Ty::Option(inner)) = wanted {
            wanted = Some(inner);
        }
        match node.kind() {
            "boolean_literal" => Some(((written == "true").to_string(), Ty::Bool)),
            "string_literal" => {
                let literal = self.string_literal(node)?;
                Some((format!("{literal}.to_string()"), Ty::Str))
            }
            "integer_literal" => {
                let number = written.replace('_', "");
                if let Some(number) = number.strip_suffix(['m', 'M']) {
                    return Some((decimal(number)?, Ty::Decimal));
                }
                if let Some(number) = number.strip_suffix('L') {
                    let value: i64 = number.parse().ok()?;
                    // Typed, or Rust reads it as `i32` where nothing else says.
                    return Some((format!("{value}_i64"), Ty::Int("i64")));
                }
                match wanted {
                    Some(Ty::Decimal) => Some((decimal(&number)?, Ty::Decimal)),
                    Some(Ty::Float(name)) => {
                        let value: i32 = number.parse().ok()?;
                        Some((format!("{value}.0"), Ty::Float(name)))
                    }
                    Some(Ty::Int(name)) => {
                        let value: i32 = number.parse().ok()?;
                        (value <= 127 || !matches!(*name, "i8"))
                            .then(|| (value.to_string(), Ty::Int(name)))
                    }
                    _ => {
                        let value: i32 = number.parse().ok()?;
                        Some((value.to_string(), Ty::Int("i32")))
                    }
                }
            }
            "real_literal" => {
                if let Some(number) = written.strip_suffix(['m', 'M']) {
                    return Some((decimal(number)?, Ty::Decimal));
                }
                Some((fraction(written)?, Ty::Float("f64")))
            }
            _ => None,
        }
    }

    pub(super) fn expr(&mut self, node: Node<'t>, wanted: Option<&Ty>) -> Option<Value> {
        let found = self.deeper(|tx| tx.value(node, wanted));
        self.carry(found)
    }

    fn value(&mut self, node: Node<'t>, wanted: Option<&Ty>) -> Option<Value> {
        match node.kind() {
            "boolean_literal" | "string_literal" | "integer_literal" | "real_literal" => {
                self.literal(node, wanted)
            }
            "null_literal" => match wanted {
                Some(Ty::Option(inner)) => Some(("None".into(), Ty::Option(inner.clone()))),
                _ => None,
            },
            "parenthesized_expression" => {
                let (code, ty) = self.expr(node.named_child(0)?, wanted)?;
                Some((format!("({code})"), ty))
            }
            "identifier" => {
                let name = text(self.file, node);
                if !self.locals.contains_key(name) && self.field(name).is_none() {
                    return self.constant(name);
                }
                self.read(node)
            }
            "member_access_expression" => self.present(node).or_else(|| self.member(node)),
            "invocation_expression" => self
                .first_of(node)
                .or_else(|| self.handed_back(node))
                .or_else(|| self.call(node)),
            "await_expression" => {
                let inner = node.named_child(0)?;
                (inner.kind() == "invocation_expression").then_some(())?;
                self.query(inner).or_else(|| self.own_call(inner, true))
            }
            "object_creation_expression" | "implicit_object_creation_expression" => {
                self.create(node, wanted)
            }
            "binary_expression" => self
                .state_modified(node)
                .or_else(|| self.never_null(node))
                .or_else(|| self.counted_or_zero(node))
                .or_else(|| self.present_and(node))
                .or_else(|| self.binary(node)),
            "collection_expression" => self.no_items(node, wanted).or_else(|| self.gathered(node)),
            "prefix_unary_expression" => {
                let operand = node.named_child(0)?;
                let operator = syntax::operator_token(node);
                if operator == "!" {
                    let code = self.typed(operand, &Ty::Bool)?;
                    Some((format!("!{code}"), Ty::Bool))
                } else if operator == "-" {
                    let (code, ty) = self.expr(operand, wanted)?;
                    matches!(ty, Ty::Int("i32" | "i64") | Ty::Float(_) | Ty::Decimal)
                        .then_some(())?;
                    let literal = code.starts_with(|c: char| c.is_ascii_digit());
                    if !matches!(ty, Ty::Int(_)) || literal || self.overflow() == Overflow::Wraps {
                        return Some((format!("-{code}"), ty));
                    }
                    (self.overflow() == Overflow::Fails).then_some(())?;
                    let value = receiver(&code, &ty);
                    Some((self.checked(&value, "checked_neg()"), ty))
                } else {
                    None
                }
            }
            "conditional_access_expression" => self.through(node),
            "conditional_expression" => {
                let test = self.typed(node.child_by_field_name("condition")?, &Ty::Bool)?;
                let (first, ty) = self.expr(node.child_by_field_name("consequence")?, wanted)?;
                let second = self.typed(node.child_by_field_name("alternative")?, &ty)?;
                Some((format!("if {test} {{ {first} }} else {{ {second} }}"), ty))
            }
            "interpolated_string_expression" => self.interpolated(node),
            "element_access_expression" => self.cut(node),
            _ => None,
        }
    }

    /// A `const` of this class.
    fn constant(&mut self, name: &str) -> Option<Value> {
        let member = self
            .file
            .project
            .members(&self.owner.id)
            .iter()
            .find(|m| m.kind == SymbolKind::Field && m.name == name && has(m, "const"))?;
        let ty = self
            .file
            .project
            .ty(member.type_name.as_deref()?, Some(self.owner))?;
        let placed = &self.file.project.layout.placed(&member.id)?.name;
        match ty {
            Ty::Str => Some((format!("Self::{placed}.to_string()"), ty)),
            Ty::Bool | Ty::Int(_) | Ty::Float(_) => Some((format!("Self::{placed}"), ty)),
            _ => None,
        }
    }

    fn member(&mut self, node: Node<'t>) -> Option<Value> {
        let target = node.child_by_field_name("expression")?;
        let name = text(self.file, node.child_by_field_name("name")?);
        let written = text(self.file, target);
        let known = self.locals.contains_key(written) || self.field(written).is_some();
        if !known && let Some(answer) = self.verified(written, name) {
            return Some(answer);
        }
        if !known {
            match (written, name) {
                ("string" | "String", "Empty") => return Some(("String::new()".into(), Ty::Str)),
                ("DateTime", "UtcNow") => {
                    self.codes.insert("BE-W007");
                    // .NET counts in 100 ns: what is saved and answered
                    // holds no more.
                    let now = if self.session.is_some() {
                        "chrono::SubsecRound::trunc_subsecs(chrono::Utc::now(), 7)"
                    } else {
                        "chrono::Utc::now()"
                    };
                    return Some((now.into(), Ty::DateTime));
                }
                ("Guid", "Empty") => return Some(("uuid::Uuid::nil()".into(), Ty::Guid)),
                _ => {}
            }
            if target.kind() != "this_expression"
                && self
                    .file
                    .project
                    .unsure(written, self.owner, true)
                    .is_none()
                && let Some(found) = self.file.project.find(written, Some(self.owner))
                && self.file.project.kind(found) == Kind::Enum
            {
                let member = self
                    .file
                    .project
                    .members(&found.id)
                    .iter()
                    .find(|m| m.name == name)?;
                let id = found.id.clone();
                let path = self.rust(&Ty::Enum(id.clone()));
                return Some((format!("{path}::{}", ident(&member.name)), Ty::Enum(id)));
            }
            // A `const` of another class of the project, as its item writes it.
            if target.kind() == "identifier"
                && !self.locals.contains_key(written)
                && self
                    .file
                    .project
                    .unsure(written, self.owner, true)
                    .is_none()
                && let Some(found) = self.file.project.find(written, Some(self.owner))
                && let Some(member) = self.file.project.members(&found.id).iter().find(|m| {
                    m.name == name
                        && m.kind == SymbolKind::Field
                        && m.modifiers.iter().any(|x| x == "const")
                        && m.modifiers.iter().any(|x| x == "public" || x == "internal")
                })
                && let Some(placed) = self.file.project.layout.placed(&member.id)
            {
                let ty = self
                    .file
                    .project
                    .ty(member.type_name.as_deref()?, Some(found))?;
                let constant = placed.name.clone();
                let path = self.rust(&Ty::Class(found.id.clone()));
                return match ty {
                    Ty::Str => Some((format!("{path}::{constant}.to_owned()"), ty)),
                    Ty::Int(_) | Ty::Bool => Some((format!("{path}::{constant}"), ty)),
                    _ => None,
                };
            }
        }
        if name == "Count"
            && let Some(counted) = self.rows_count(target)
        {
            return Some(counted);
        }
        if (name == "Length" || name == "Count")
            && let Some((code, ty)) = self.place(target)
        {
            return match (name, ty) {
                ("Length", Ty::Str) => Some((
                    format!("({code}.encode_utf16().count() as i32)"),
                    Ty::Int("i32"),
                )),
                ("Length" | "Count", Ty::Vec(_)) | ("Count", Ty::Map(..) | Ty::Set(_)) => {
                    Some((format!("({code}.len() as i32)"), Ty::Int("i32")))
                }
                _ => None,
            };
        }
        self.read(node)
    }

    fn arguments(&self, node: Node<'t>) -> Option<Vec<Node<'t>>> {
        let Some(list) = node.child_by_field_name("arguments") else {
            return Some(Vec::new());
        };
        children(list)
            .into_iter()
            // A name, `ref` or `out` before the value needs the callee's text.
            .map(|a| {
                (a.named_child_count() == 1 && a.child_count() == 1).then(|| a.named_child(0))?
            })
            .collect()
    }

    fn call(&mut self, node: Node<'t>) -> Option<Value> {
        if let Some(mapped) = self.text_call(node) {
            return Some(mapped);
        }
        if let Some(mapped) = self.mapped(node).or_else(|| self.any(node)) {
            return Some(mapped);
        }
        let function = node.child_by_field_name("function")?;
        let arguments = self.arguments(node)?;
        if function.kind() == "member_access_expression" {
            let target = function.child_by_field_name("expression")?;
            let name = text(self.file, function.child_by_field_name("name")?);
            let written = text(self.file, target);
            let first = arguments.first().copied();
            match (written, name, first) {
                ("Guid", "NewGuid", None) => {
                    return Some(("uuid::Uuid::new_v4()".into(), Ty::Guid));
                }
                ("string" | "String", "IsNullOrEmpty" | "IsNullOrWhiteSpace", Some(value))
                    if arguments.len() == 1 =>
                {
                    let (code, ty) = self.place(value)?;
                    let test = if name == "IsNullOrEmpty" {
                        "is_empty()"
                    } else {
                        "trim().is_empty()"
                    };
                    return match ty {
                        Ty::Str => Some((format!("{code}.{test}"), Ty::Bool)),
                        Ty::Option(t) if *t == Ty::Str => Some((
                            format!("{code}.as_deref().map_or(true, |s| s.{test})"),
                            Ty::Bool,
                        )),
                        _ => None,
                    };
                }
                (_, "ToUpper" | "ToLower", None) => {
                    let (code, ty) = self.place(target)?;
                    self.codes.insert("BE-W009");
                    let method = if name == "ToUpper" {
                        "to_uppercase"
                    } else {
                        "to_lowercase"
                    };
                    return (ty == Ty::Str).then(|| (format!("{code}.{method}()"), Ty::Str));
                }
                (_, "Add", Some(value)) if arguments.len() == 1 => {
                    // A list this function owns, or a list field.
                    let owned = self.locals.get(written).is_some_and(|l| l.owned)
                        || (!self.locals.contains_key(written) && self.field(written).is_some());
                    if let Some((code, Ty::Vec(item))) = owned.then(|| self.place(target)).flatten()
                    {
                        let value = self.typed(value, &item)?;
                        return Some((format!("{code}.push({value})"), Ty::Unit));
                    }
                }
                (_, "ContainsKey", Some(key)) if arguments.len() == 1 => {
                    return self.contains_key(target, key);
                }
                (_, "Contains" | "StartsWith" | "EndsWith" | "Equals", _) => {
                    if let Some(found) = self.text_test(target, name, &arguments) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        self.list_chain(node).or_else(|| self.own_call(node, false))
    }

    /// `ContainsKey` compares as the dictionary was made to. The rule is used
    /// only where that is seen to be the default: a dictionary of this class or
    /// function, started with no comparer.
    fn contains_key(&mut self, target: Node<'t>, key: Node<'t>) -> Option<Value> {
        let written = text(self.file, target).trim_start_matches("this.");
        let plain = |v: Node<'t>| {
            matches!(
                v.kind(),
                "object_creation_expression" | "implicit_object_creation_expression"
            ) && v
                .child_by_field_name("arguments")
                .or_else(|| {
                    children(v)
                        .into_iter()
                        .find(|c| c.kind() == "argument_list")
                })
                .is_none_or(|a| children(a).is_empty())
        };
        let default_comparer = if self.locals.contains_key(written) {
            walk(self.function).into_iter().any(|n| {
                n.kind() == "variable_declarator"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(self.file, c) == written)
                    && children(n).into_iter().nth(1).is_some_and(plain)
            })
        } else {
            let field = self
                .file
                .project
                .fields(self.owner)
                .into_iter()
                .find(|f| f.source == written)?;
            field
                .symbol
                .and_then(|s| body::value_of(self.file, s))
                .is_some_and(plain)
                // A constructor could give it another comparer.
                && !self
                    .file
                    .project
                    .members(&self.owner.id)
                    .iter()
                    .filter(|m| m.kind == SymbolKind::Constructor)
                    .filter_map(|m| self.file.node(m))
                    .flat_map(|c| body::changed(self.file, c))
                    .any(|p| body::root_name(self.file, p) == written)
        };
        if !default_comparer {
            return None;
        }
        let (map, Ty::Map(wanted, _)) = self.place(target)? else {
            return None;
        };
        let key = self.typed(key, &wanted)?;
        Some((format!("{map}.contains_key(&{key})"), Ty::Bool))
    }

    /// `a.Contains(b, kind)` and its like: ordinal is the Rust comparison, and
    /// ignoring case folds both sides one character at a time, as .NET does.
    /// Culture comparisons have no rule, and neither does `StartsWith` or
    /// `EndsWith` without a kind, which C# compares by culture.
    fn text_test(&mut self, target: Node<'t>, name: &str, arguments: &[Node<'t>]) -> Option<Value> {
        let (value, kind) = match arguments {
            [value] if matches!(name, "Contains" | "Equals") => {
                (*value, "StringComparison.Ordinal")
            }
            [value, kind] => (*value, text(self.file, *kind)),
            _ => return None,
        };
        let ignore_case = match kind.trim_start_matches("System.") {
            "StringComparison.Ordinal" => false,
            "StringComparison.OrdinalIgnoreCase" => true,
            _ => return None,
        };
        let (mut left, Ty::Str) = self.place(target)? else {
            return None;
        };
        let mut right = self.typed(value, &Ty::Str)?;
        if ignore_case {
            self.codes.insert("BE-W009");
            left = format!("crate::conv_runtime::ordinal_upper(&{left})");
            right = format!("crate::conv_runtime::ordinal_upper(&{right})");
        }
        let code = match name {
            "Contains" => format!("{left}.contains(&{right})"),
            "StartsWith" => format!("{left}.starts_with(&{right})"),
            "EndsWith" => format!("{left}.ends_with(&{right})"),
            _ => format!("{left} == {right}"),
        };
        Some((code, Ty::Bool))
    }

    /// A get that only returns a field. The caller gets a copy of a list or
    /// object, and `null` stays `None`.
    pub(super) fn getter(&mut self, body: Node<'t>) -> Option<String> {
        let value = match body.kind() {
            "arrow_expression_clause" => body.named_child(0)?,
            _ => match children(body).as_slice() {
                [only] if only.kind() == "return_statement" => only.named_child(0)?,
                _ => return None,
            },
        };
        let written = text(self.file, value);
        let name = written.strip_prefix("this.").unwrap_or(written);
        if self.locals.contains_key(name) || self.is_static_method() || self.field(name).is_none() {
            return None;
        }
        let (code, ty) = self.place(value)?;
        if ty != self.ret {
            return None;
        }
        let code = if ty.is_copy() {
            code
        } else {
            if !ty.is_value() {
                self.codes.insert("BE-W005");
            }
            format!("{code}.clone()")
        };
        Some(format!("        return Ok({code});\n"))
    }

    /// A call of a method declared in this file, whose signature is certain.
    /// `sender.Send(request, token)`, awaited or handed straight back: the
    /// method of the request's type (see `dispatch`).
    fn send(&mut self, node: Node<'t>, awaited: bool) -> Option<Value> {
        let function = node.child_by_field_name("function")?;
        if function.kind() != "member_access_expression"
            || function
                .child_by_field_name("name")
                .map(|n| text(self.file, n))
                != Some("Send")
        {
            return None;
        }
        let returned = node
            .parent()
            .is_some_and(|p| matches!(p.kind(), "arrow_expression_clause" | "return_statement"));
        if !(awaited || returned) {
            return None;
        }
        let target = function.child_by_field_name("expression")?;
        let (sender, Ty::Sender) = self.named(target)? else {
            return None;
        };
        let arguments = self.arguments(node)?;
        let (message, token) = match arguments.as_slice() {
            [message] => (*message, None),
            [message, token] => (*message, Some(*token)),
            _ => return None,
        };
        // Only the token handed in may follow the request.
        if token.is_some_and(|t| t.kind() != "identifier") {
            return None;
        }
        let (code, Ty::Class(request)) = self.expr(message, None)? else {
            return None;
        };
        let found = super::dispatch::of(&self.file.project, &request)?;
        let code = if self.last_use(message) || message.kind() != "identifier" {
            code
        } else {
            format!("{code}.clone()")
        };
        Some((
            format!("{sender}.{}({code}).await?", found.method),
            found.response,
        ))
    }

    /// `_service.Method(..)` on an injected object (see `wiring`).
    fn injected_call(&mut self, node: Node<'t>, awaited: bool) -> Option<Value> {
        let function = node.child_by_field_name("function")?;
        if function.kind() != "member_access_expression" {
            return None;
        }
        let target = function.child_by_field_name("expression")?;
        let (receiver, class) = self.shared(target)?;
        let name = text(self.file, function.child_by_field_name("name")?);
        let arguments = self.arguments(node)?;
        let callee = super::wiring::callee(&self.file.project, &class, name, arguments.len())?;
        let returned = node
            .parent()
            .is_some_and(|p| matches!(p.kind(), "arrow_expression_clause" | "return_statement"));
        let awaits = callee.is_async && (awaited || returned);
        if callee.is_async != awaits || (awaited && !callee.is_async) {
            return None;
        }
        let copies = self
            .file
            .project
            .symbol(&class)
            .is_some_and(|c| mapper::is_mapper(&self.file.project, c));
        // What the callee does not take may only be the token handed in.
        arguments
            .get(callee.params.len()..)?
            .iter()
            .all(|a| self.is_token(*a))
            .then_some(())?;
        let hasher = self.is_hasher(&class);
        let mut values = Vec::new();
        for (argument, ty) in arguments.into_iter().zip(&callee.params) {
            if hasher && let Some(word) = self.for_hasher(argument, ty) {
                values.push(word);
                continue;
            }
            if copies {
                let (code, found) = self.place(argument)?;
                (found == *ty).then_some(())?;
                values.push(format!("{code}.clone()"));
                continue;
            }
            values.push(self.typed(argument, ty)?);
        }
        let waits = if awaits { ".await" } else { "" };
        // A method of a trait is named through it: nothing imports the trait.
        let code = match callee.through {
            Some(path) => {
                values.insert(0, format!("&*{receiver}"));
                format!("{path}::{}({}){waits}?", callee.name, values.join(", "))
            }
            None => format!("{receiver}.{}({}){waits}?", callee.name, values.join(", ")),
        };
        Some((code, callee.ret))
    }

    /// An object the container made: a name that holds it, or a property of
    /// one that only returns what that class keeps.
    pub(super) fn shared(
        &mut self,
        node: Node<'t>,
    ) -> Option<(String, conv_core::model::SymbolId)> {
        if let Some((code, Ty::Shared(class))) = self.named(node) {
            return Some((code, class));
        }
        (node.kind() == "member_access_expression").then_some(())?;
        let (receiver, holder) = self.shared(node.child_by_field_name("expression")?)?;
        let property = text(self.file, node.child_by_field_name("name")?);
        let project = &self.file.project;
        let holder = project.symbol(&holder)?;
        let kept = project
            .facts()?
            .held
            .iter()
            .find(|h| h.class == holder.name && h.property == property)?;
        let fields = project.fields(holder);
        let field = fields.iter().find(|f| f.source == kept.name)?;
        match field.ty.as_ref()? {
            Ty::Shared(class) => Some((format!("{receiver}.{}", field.name), class.clone())),
            _ => None,
        }
    }

    /// `return context.Items.AnyAsync(..)` of a method that returns the task
    /// without awaiting it: nothing is between the read and the caller's await.
    fn handed_back(&mut self, node: Node<'t>) -> Option<Value> {
        let mut at = node.parent()?;
        if at.kind() == "return_statement" {
            let block = at.parent().filter(|b| children(*b).len() == 1)?;
            at = block.parent()?;
        } else if at.kind() == "arrow_expression_clause" {
            at = at.parent()?;
        } else {
            return None;
        }
        (at.id() == self.function.id() && at.kind() == "method_declaration").then_some(())?;
        let asynchronous = children(at)
            .iter()
            .any(|c| c.kind() == "modifier" && text(self.file, *c) == "async");
        let name = node
            .child_by_field_name("function")?
            .child_by_field_name("name")?;
        (!asynchronous && text(self.file, name).ends_with("Async")).then_some(())?;
        self.query(node)
    }

    fn own_call(&mut self, node: Node<'t>, awaited: bool) -> Option<Value> {
        if let Some(sent) = self.send(node, awaited) {
            return Some(sent);
        }
        if let Some(called) = self.injected_call(node, awaited) {
            return Some(called);
        }
        if let Some(called) = self.elsewhere(node, awaited) {
            return Some(called);
        }
        let function = node.child_by_field_name("function")?;
        let arguments = self.arguments(node)?;
        let (target, name) = match function.kind() {
            "identifier" => (None, text(self.file, function)),
            "member_access_expression" => (
                function.child_by_field_name("expression"),
                text(self.file, function.child_by_field_name("name")?),
            ),
            _ => return None,
        };
        let written = target.map_or("", |t| text(self.file, t));
        let class = match target {
            // A local of the name is called instead of the method.
            None if self.locals.contains_key(name) => return None,
            None => self.owner,
            Some(t) if t.kind() == "this_expression" => self.owner,
            Some(_) if self.locals.contains_key(written) || self.field(written).is_some() => {
                return None;
            }
            Some(_) => self.file.project.find(written, Some(self.owner))?,
        };
        if !class
            .id
            .0
            .starts_with(&format!("{}#", self.file.source.path))
        {
            return None;
        }
        let members = self.file.project.members(&class.id).to_vec();
        let mut found = members.iter().filter(|m| {
            m.kind == SymbolKind::Method && m.name == name && m.params.len() == arguments.len()
        });
        let callee = *found.next()?;
        if found.next().is_some()
            // A method of an interface is called through its trait.
            || class.bases.iter().any(|b| {
                self.file.project.find(b, Some(class)).is_some_and(|i| i.kind == SymbolKind::Interface)
            })
        {
            return None;
        }
        let instance = !has(callee, "static") && self.file.project.kind(class) != Kind::Static;
        if instance && (class.id != self.owner.id || self.is_static_method()) {
            return None;
        }
        let mutates = body::mutating(self.file, class, &members).contains(&callee.id);
        let sig = body::signature(self.file, class, callee, mutates).ok()?;
        if sig.is_async != awaited
            || sig.params.iter().any(|p| p.2)
            || sig.params.len() != arguments.len()
        {
            return None;
        }
        let mut values = Vec::new();
        for (argument, (_, ty, _)) in arguments.into_iter().zip(&sig.params) {
            values.push(self.typed(argument, ty)?);
        }
        let path = if instance {
            "self".to_owned()
        } else if class.id == self.owner.id {
            "Self".to_owned()
        } else {
            self.file.project.layout.type_path(&class.id)?
        };
        let dot = if instance { "." } else { "::" };
        let wait = if awaited { ".await" } else { "" };
        // An argument that reads `self` cannot sit beside `&mut self`.
        if sig.this == "&mut self" && values.iter().any(|v| v.contains("self.")) {
            return None;
        }
        Some((
            format!("{path}{dot}{}({}){wait}?", sig.name, values.join(", ")),
            sig.ret,
        ))
    }

    fn create(&mut self, node: Node<'t>, wanted: Option<&Ty>) -> Option<Value> {
        let initial = node.child_by_field_name("initializer").or_else(|| {
            children(node)
                .into_iter()
                .find(|c| c.kind() == "initializer_expression")
        });
        let given = self.named_arguments(node)?;
        let ty = match node.child_by_field_name("type") {
            Some(t) => {
                let written = text(self.file, t);
                match self.file.project.ty(written, Some(self.owner)) {
                    Some(ty) => ty,
                    None => return self.exception(written, &given, initial),
                }
            }
            None => wanted?.clone(),
        };
        if let Ty::Class(id) = &ty {
            let code = self.object(&id.clone(), &given, initial)?;
            return Some((code, ty));
        }
        // Names are matched against the parameters of a project type only.
        let arguments: Vec<Node<'t>> = given
            .into_iter()
            .map(|(name, value)| name.is_none().then_some(value))
            .collect::<Option<_>>()?;
        match &ty {
            Ty::Vec(_) | Ty::Map(..) | Ty::Set(_) if arguments.is_empty() && initial.is_none() => {
                let empty = match ty {
                    Ty::Vec(_) => "Vec::new()",
                    Ty::Map(..) => "std::collections::HashMap::new()",
                    _ => "std::collections::HashSet::new()",
                };
                Some((empty.into(), ty))
            }
            // Only in a body that saves (`return new List<int> { saved, id }`);
            // `{ Capacity = 4 }` and `{ { k, v } }` are not items.
            Ty::Vec(item) if arguments.is_empty() && self.saves() => {
                let item = (**item).clone();
                let values: Option<Vec<String>> = children(initial?)
                    .into_iter()
                    .map(|entry| {
                        let plain = !matches!(
                            entry.kind(),
                            "assignment_expression" | "initializer_expression"
                        );
                        plain.then(|| self.typed(entry, &item)).flatten()
                    })
                    .collect();
                Some((format!("vec![{}]", values?.join(", ")), ty))
            }
            _ => None,
        }
    }

    /// `new SomeException(..)`: an `AppError`.
    fn exception(
        &mut self,
        written: &str,
        given: &[Argument<'t>],
        initial: Option<Node<'t>>,
    ) -> Option<Value> {
        if initial.is_some() {
            return None;
        }
        let error = Ty::Response(None);
        if let Some(class) = self.file.project.find(written, Some(self.owner)) {
            if self.file.project.kind(class) != Kind::Exception {
                return None;
            }
            // Among constructors that take the arguments, an `HttpStatusCode`
            // one picks the one that takes it (C# converts neither way). As
            // C# does, one that needs no default goes before one that does.
            let file = self.file;
            let mut found: Vec<(&Symbol, Vec<Option<Node<'t>>>)> = file
                .project
                .members(&class.id)
                .iter()
                .copied()
                .filter(|m| m.kind == SymbolKind::Constructor)
                .filter_map(|m| Some((m, Self::placed_arguments(&m.params, given)?)))
                .filter(|(m, placed)| {
                    m.params.iter().zip(placed).all(|(p, argument)| {
                        argument.is_none_or(|a| {
                            super::exceptions::is_status(file, class, &p.type_name)
                                == text(file, a).starts_with("HttpStatusCode.")
                        })
                    })
                })
                .collect();
            if found.iter().any(|(_, p)| p.iter().all(Option::is_some)) {
                found.retain(|(_, p)| p.iter().all(Option::is_some));
            }
            let [(constructor, placed)] = found.as_slice() else {
                return None;
            };
            let constructor = *constructor;
            let mut values = Vec::new();
            for (argument, param) in placed.iter().zip(&constructor.params) {
                if super::exceptions::is_status(self.file, class, &param.type_name) {
                    let constant = body::status_of(text(self.file, (*argument)?))?;
                    values.push(format!("axum::http::StatusCode::{constant}"));
                    continue;
                }
                let ty = self.file.project.ty(&param.type_name, Some(class))?;
                values.push(match argument {
                    Some(argument) => self.typed(*argument, &ty)?,
                    None => self.default_value(class, param, &ty)?,
                });
            }
            // A status the caller chooses: the source says it, a handler sends it.
            if constructor
                .params
                .iter()
                .any(|p| matches!(p.type_name.as_str(), "int" | "HttpStatusCode"))
            {
                self.codes.insert("BE-W006");
            }
            let path = self.file.project.layout.type_path(&class.id)?;
            let name = &self.file.project.layout.placed(&constructor.id)?.name;
            // The status is read from the constructor's text; one in another
            // file cannot be read, so the warning stays on.
            let unmapped = self.file.node(constructor).is_some_and(|n| {
                !walk(n)
                    .into_iter()
                    .filter(|a| a.kind() == "argument")
                    .any(|a| {
                        body::status_of(text(self.file, a))
                            .is_some_and(|s| s != "INTERNAL_SERVER_ERROR")
                    })
            });
            if !unmapped {
                self.codes.insert("BE-W006");
            }
            return Some((format!("{path}::{name}({})", values.join(", ")), error));
        }
        if !written.ends_with("Exception") || !body::BCL.contains(&written) || given.len() > 1 {
            return None;
        }
        let message = match given.first() {
            Some((None, argument)) => self.typed(*argument, &Ty::Str)?,
            Some(_) => return None,
            None => "\"\"".into(),
        };
        Some((
            format!("AppError::new(StatusCode::INTERNAL_SERVER_ERROR, {written:?}, {message})"),
            error,
        ))
    }

    /// `new T(..) { .. }` of a class or record of the project.
    fn object(
        &mut self,
        id: &conv_core::model::SymbolId,
        given: &[Argument<'t>],
        initial: Option<Node<'t>>,
    ) -> Option<String> {
        let class = self.file.project.symbol(id)?;
        if self.file.project.kind(class) != Kind::Data {
            return None;
        }
        let fields = self.file.project.fields(class);
        if fields.iter().any(|f| f.ty.is_none()) {
            return None;
        }
        let path = self.rust(&Ty::Class(id.clone()));
        let mut set = Vec::new();
        for entry in initial.map(children).unwrap_or_default() {
            if entry.kind() != "assignment_expression" || operator(self.file, entry) != "=" {
                return None;
            }
            let name = text(self.file, entry.child_by_field_name("left")?);
            let field = fields.iter().find(|f| f.source == name)?;
            let right = entry.child_by_field_name("right")?;
            let wanted = field.ty.as_ref()?;
            let dated = (self.saves() && self.is_entity(&class.name))
                .then(|| self.date_written(right))
                .flatten();
            let value = match (dated, wanted) {
                (Some(date), Ty::DateTime) => date,
                (Some(date), Ty::Option(inner)) if **inner == Ty::DateTime => {
                    format!("Some({date})")
                }
                _ => self.typed(right, wanted)?,
            };
            set.push((field.name.clone(), value));
        }
        let constructors: Vec<&Symbol> = self
            .file
            .project
            .members(id)
            .iter()
            .copied()
            .filter(|m| m.kind == SymbolKind::Constructor && !has(m, "static"))
            .collect();
        if !constructors.is_empty() {
            // Its signature depends on its body, so only one of this file.
            if !id.0.starts_with(&format!("{}#", self.file.source.path)) {
                return None;
            }
            return None;
        }
        let mut values = Vec::new();
        if class.kind == SymbolKind::Record && !class.params.is_empty() {
            let placed = Self::placed_arguments(&class.params, given)?;
            if fields.len() != placed.len()
                || !fields
                    .iter()
                    .zip(&class.params)
                    .all(|(f, p)| f.source == p.name)
            {
                return None;
            }
            // An initializer sets, in order, what no argument before it or
            // after it gives: C# evaluates the arguments first.
            let mut next = placed
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |at| at + 1);
            for (name, _) in &set {
                let at = next + fields.get(next..)?.iter().position(|f| f.name == *name)?;
                next = at + 1;
            }
            for ((argument, field), param) in placed.iter().zip(&fields).zip(&class.params) {
                let ty = field.ty.as_ref()?;
                let value = match set.iter().find(|(name, _)| *name == field.name) {
                    Some((_, value)) => value.clone(),
                    None => match argument {
                        Some(argument) => self.typed(*argument, ty)?,
                        None => self.default_value(class, param, ty)?,
                    },
                };
                values.push(format!("{}: {value}", field.name));
            }
        } else {
            // With no constructor, a literal that names every field; an entity
            // of a body that saves takes the class's own start values.
            if !given.is_empty() {
                return None;
            }
            if set.len() != fields.len() && self.saves() && self.is_entity(&class.name) {
                for field in &fields {
                    if !set.iter().any(|(name, _)| *name == field.name) {
                        let ty = field.ty.as_ref()?;
                        let value = body::field_default(self.file, class, field.symbol, ty)?;
                        set.push((field.name.clone(), value));
                    }
                }
            }
            if set.len() != fields.len() {
                return None;
            }
            values = set.into_iter().map(|(n, v)| format!("{n}: {v}")).collect();
        }
        if values.is_empty() {
            return Some(format!("{path} {{}}"));
        }
        Some(format!("{path} {{ {} }}", values.join(", ")))
    }

    fn binary(&mut self, node: Node<'t>) -> Option<Value> {
        let left = node.child_by_field_name("left")?;
        let right = node.child_by_field_name("right")?;
        let op = operator(self.file, node);
        match op {
            "&&" | "||" => {
                let a = self.typed(left, &Ty::Bool)?;
                let b = self.typed(right, &Ty::Bool)?;
                Some((format!("{a} {op} {b}"), Ty::Bool))
            }
            "??" => {
                if right.kind() == "throw_expression" {
                    return self.or_refused(left, right);
                }
                let (a, Ty::Option(inner)) = self.expr(left, None)? else {
                    return None;
                };
                let (b, ty) = self.expr(right, Some(&inner))?;
                if b.contains('?') {
                    return None;
                }
                if ty == *inner {
                    Some((format!("{a}.unwrap_or_else(|| {b})"), ty))
                } else {
                    (ty == Ty::Option(inner)).then(|| (format!("{a}.or_else(|| {b})"), ty))
                }
            }
            "==" | "!=" => {
                if right.kind() == "null_literal" {
                    let (a, Ty::Option(_)) = self.place(left)? else {
                        return None;
                    };
                    let test = if op == "==" { "is_none" } else { "is_some" };
                    return Some((format!("{a}.{test}()"), Ty::Bool));
                }
                let (a, ty) = self.expr(left, None)?;
                let b = self.typed(right, &ty)?;
                // C#'s lifted comparison of two `int?` is `Option`'s own.
                let lifted = (self.graph.is_some() || self.session.is_some())
                    && matches!(&ty, Ty::Option(inner) if matches!(**inner, Ty::Int(_)));
                (ty.is_value() || lifted || self.same_texts(&ty))
                    .then(|| (format!("{a} {op} {b}"), Ty::Bool))
            }
            "<" | ">" | "<=" | ">=" | "+" | "-" | "*" | "/" | "%" => {
                let compare = matches!(op, "<" | ">" | "<=" | ">=");
                let (mut a, mut at) = self.expr(left, None)?;
                if op == "+" && at == Ty::Str {
                    let (b, bt) = self.expr(right, None)?;
                    let (spec, b) = self.shown(b, &bt)?;
                    return Some((format!("format!(\"{{}}{spec}\", {a}, {b})"), Ty::Str));
                }
                // A literal takes the type of the other side.
                let (mut b, mut bt) = self.expr(right, Some(&at))?;
                if at != bt {
                    if let Some(wider) = self.coerce(a.clone(), &at, &bt) {
                        (a, at) = (wider, bt.clone());
                    } else {
                        b = self.coerce(b, &bt, &at)?;
                        bt = at.clone();
                    }
                }
                if at != bt || !matches!(at, Ty::Int("i32" | "i64") | Ty::Float(_) | Ty::Decimal) {
                    return None;
                }
                if compare {
                    return Some((format!("{a} {op} {b}"), Ty::Bool));
                }
                let number = right.kind() == "integer_literal" || right.kind() == "real_literal";
                let zero = number
                    && text(self.file, right)
                        .trim_end_matches(['m', 'M', 'L'])
                        .parse::<f64>()
                        == Ok(0.0);
                if matches!(op, "/" | "%")
                    && !matches!(at, Ty::Float(_))
                    && (!number || zero || at == Ty::Decimal)
                {
                    self.raises = true;
                    let method = if op == "/" {
                        "checked_div"
                    } else {
                        "checked_rem"
                    };
                    return Some((
                        format!(
                            "{}.{method}({b}).ok_or_else(|| AppError::internal(\"DivideByZeroException\"))?",
                            if a.bytes().all(|c| c.is_ascii_digit()) {
                                receiver(&a, &at)
                            } else {
                                format!("({a})")
                            }
                        ),
                        at,
                    ));
                }
                Some((self.computed(&a, op, &b, &at)?, at))
            }
            _ => None,
        }
    }

    /// A value inside text: the format spec and the argument.
    fn shown(&mut self, code: String, ty: &Ty) -> Option<(&'static str, String)> {
        match ty {
            Ty::Str | Ty::Int(_) | Ty::Guid => Some(("{}", code)),
            // C# prints a decimal in the current culture.
            Ty::Decimal => {
                self.codes.insert("BE-W009");
                Some(("{}", code))
            }
            Ty::Bool => Some((
                "{}",
                format!("if {code} {{ \"True\" }} else {{ \"False\" }}"),
            )),
            Ty::Enum(_) => Some(("{:?}", code)),
            Ty::Option(inner) if **inner == Ty::Str => {
                Some(("{}", format!("{code}.as_deref().unwrap_or_default()")))
            }
            _ => None,
        }
    }

    fn interpolated(&mut self, node: Node<'t>) -> Option<Value> {
        // Only `$"..."`: not verbatim, not raw.
        let quotes = children(node)
            .into_iter()
            .filter(|c| matches!(c.kind(), "interpolation_start" | "interpolation_quote"));
        for quote in quotes {
            matches!(text(self.file, quote), "$" | "\"").then_some(())?;
        }
        let mut format = String::new();
        let mut values = Vec::new();
        for part in children(node) {
            match part.kind() {
                "interpolation_start" | "interpolation_quote" => {}
                "string_content" | "escape_sequence" | "string_literal_content" => {
                    let written = text(self.file, part);
                    format.push_str(
                        &syntax::decoded(written)?
                            .replace("{{", "{")
                            .replace("}}", "}")
                            .replace('{', "{{")
                            .replace('}', "}}"),
                    );
                }
                "interpolation" => {
                    let inner = children(part);
                    let expression = *inner
                        .iter()
                        .find(|c| !c.kind().starts_with("interpolation_"))?;
                    if inner
                        .iter()
                        .any(|c| c.kind() == "interpolation_alignment_clause")
                    {
                        return None;
                    }
                    let style = inner
                        .iter()
                        .find(|c| c.kind() == "interpolation_format_clause")
                        .map(|c| text(self.file, *c).trim_start_matches(':'));
                    let (code, ty) = self.expr(expression, None)?;
                    let (spec, value) = match (style, &ty) {
                        (None, _) => self.shown(code, &ty)?,
                        (Some("F2" | "0.00"), Ty::Decimal) => {
                            self.codes.insert("BE-W009");
                            (
                                "{:.2}",
                                format!(
                                    "({code}).round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero)"
                                ),
                            )
                        }
                        (Some("D5"), Ty::Int(kind)) => {
                            self.codes.insert("BE-W010");
                            // .NET pads the digits and puts the sign before.
                            if kind.starts_with('i') {
                                (
                                    "{}",
                                    format!(
                                        "{{ let n = {code}; format!(\"{{}}{{:05}}\", if n < 0 {{ \"-\" }} else {{ \"\" }}, n.unsigned_abs()) }}"
                                    ),
                                )
                            } else {
                                ("{:05}", code)
                            }
                        }
                        _ => return None,
                    };
                    format.push_str(spec);
                    values.push(value);
                }
                _ => return None,
            }
        }
        values.insert(0, syntax::rust_string(&format));
        Some((format!("format!({})", values.join(", ")), Ty::Str))
    }

    // ---- statements ----

    /// The lines of a method body, indented for an `impl`.
    pub(super) fn body(&mut self, body: Node<'t>) -> Option<String> {
        if let Some(lines) = self.current_user(body) {
            return Some(lines);
        }
        let unit = self.ret == Ty::Unit;
        let mut lines = String::new();
        if body.kind() == "arrow_expression_clause" {
            let value = body.named_child(0)?;
            if unit {
                lines.push_str(&self.effect(value, 8)?);
                lines.push_str("        Ok(())\n");
            } else {
                lines.push_str(&self.returned(Some(value), 8)?);
            }
            return Some(lines);
        }
        let statements = children(body);
        for statement in &statements {
            lines.push_str(&self.statement(*statement, 8)?);
        }
        let ends = statements.last().is_some_and(|s| self.leaves(*s));
        match (unit, ends) {
            (_, true) => Some(lines),
            (true, false) => {
                lines.push_str("        Ok(())\n");
                Some(lines)
            }
            (false, false) => None,
        }
    }

    /// Whether control never passes the statement.
    fn leaves(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "return_statement" | "throw_statement" => true,
            "block" => children(node).last().is_some_and(|s| self.leaves(*s)),
            "if_statement" => {
                node.child_by_field_name("consequence")
                    .is_some_and(|c| self.leaves(c))
                    && node
                        .child_by_field_name("alternative")
                        .is_some_and(|c| self.leaves(c))
            }
            _ => false,
        }
    }

    fn returned(&mut self, value: Option<Node<'t>>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        let Some(value) = value else {
            return (self.ret == Ty::Unit).then(|| format!("{pad}return Ok(());\n"));
        };
        if let Ty::Response(inner) = self.ret.clone() {
            let code = self.result_helper(value, inner.as_deref())?;
            return Some(format!("{pad}return {code};\n"));
        }
        // `Unit.Value` of the mediator, in a handler that answers nothing.
        if self.ret == Ty::Unit
            && text(self.file, value) == "Unit.Value"
            && !self.locals.contains_key("Unit")
            && self.field("Unit").is_none()
            && self.file.project.find("Unit", Some(self.owner)).is_none()
        {
            return Some(format!("{pad}return Ok(());\n"));
        }
        let ret = self.ret.clone();
        let code = self.typed(value, &ret)?;
        Some(format!("{pad}return Ok({code});\n"))
    }

    /// `Ok(..)`, `NotFound()` and the like, or a value (rule 2.14).
    fn result_helper(&mut self, node: Node<'t>, inner: Option<&Ty>) -> Option<String> {
        if let Some(written) = self.object_result(node) {
            return written;
        }
        let function = node.child_by_field_name("function");
        let name = function.map_or("", |f| text(self.file, f));
        if name.starts_with("TypedResults.") || name.starts_with("Results.") {
            return self.http_result(node, name);
        }
        let status = match name {
            "Ok" => "OK",
            "NoContent" => "NO_CONTENT",
            "Accepted" => "ACCEPTED",
            "BadRequest" => "BAD_REQUEST",
            "Unauthorized" => "UNAUTHORIZED",
            "NotFound" => "NOT_FOUND",
            "Conflict" => "CONFLICT",
            "UnprocessableEntity" => "UNPROCESSABLE_ENTITY",
            _ => "",
        };
        let declares = self
            .file
            .project
            .members(&self.owner.id)
            .iter()
            .any(|m| m.name == name);
        if name == "StatusCode" && !declares {
            return self.status_code(node, inner);
        }
        if status.is_empty() || declares {
            let (code, ty) = self.expr(node, inner)?;
            let code = match inner {
                Some(wanted) => self.coerce(code, &ty, wanted)?,
                None => code,
            };
            let ty = inner.unwrap_or(&ty);
            return self.body_of(code, ty, "OK");
        }
        let arguments = self.arguments(node)?;
        match (arguments.as_slice(), status) {
            ([], "OK") => {
                Some("Ok(axum::response::IntoResponse::into_response(StatusCode::OK))".into())
            }
            ([], "NO_CONTENT" | "ACCEPTED") => Some(format!(
                "Ok(axum::response::IntoResponse::into_response(StatusCode::{status}))"
            )),
            ([], _) => {
                self.codes.insert("BE-W003");
                Some(format!(
                    "Ok(crate::conv_runtime::problem(StatusCode::{status}))"
                ))
            }
            (
                [value],
                "OK"
                | "BAD_REQUEST"
                | "UNAUTHORIZED"
                | "NOT_FOUND"
                | "CONFLICT"
                | "UNPROCESSABLE_ENTITY",
            ) => {
                let (code, ty) = self.expr(*value, inner)?;
                if status != "OK" && (ty == Ty::Str || ty == Ty::Option(Box::new(Ty::Str))) {
                    // A string result is plain text, not JSON.
                    return None;
                }
                self.body_of(code, &ty, status)
            }
            _ => None,
        }
    }

    /// `TypedResults.Ok(..)` and the like (rule 2.14): no problem body and no
    /// plain text, unlike the helpers of a controller.
    fn http_result(&mut self, node: Node<'t>, name: &str) -> Option<String> {
        const EMPTY: &str = "axum::response::IntoResponse::into_response";
        let root = name.split('.').next().unwrap_or_default();
        if self.locals.contains_key(root) || self.file.project.declares(root) {
            return None;
        }
        let arguments = self.arguments(node)?;
        match super::handlers::helper(name, arguments.len())? {
            super::handlers::Helper::Empty(status) => {
                Some(format!("Ok({EMPTY}(axum::http::StatusCode::{status}))"))
            }
            super::handlers::Helper::Value(status) => {
                let (code, ty) = self.expr(arguments[0], None)?;
                self.http_json(&code, &ty, status)
            }
            super::handlers::Helper::Created => {
                let (place, ty) = self.expr(arguments[0], Some(&Ty::Str))?;
                (ty == Ty::Str).then_some(())?;
                let (code, ty) = self.expr(arguments[1], None)?;
                let answer = self.http_json(&code, &ty, "CREATED")?;
                Some(format!(
                    "{{ let location = axum::http::HeaderValue::try_from({place}).map_err(|_| crate::conv_runtime::AppError::internal(\"Location\"))?; {answer}.map(|mut answer| {{ answer.headers_mut().insert(axum::http::header::LOCATION, location); answer }}) }}"
                ))
            }
        }
    }

    /// The value as JSON, a string too; a null one writes nothing.
    fn http_json(&mut self, code: &str, ty: &Ty, status: &str) -> Option<String> {
        let inner = match ty {
            Ty::Option(t) => t.as_ref(),
            other => other,
        };
        self.file.project.serialisable(inner).then_some(())?;
        let status = format!("axum::http::StatusCode::{status}");
        Some(match ty {
            Ty::Option(_) => format!(
                "match &({code}) {{ Some(value) => crate::conv_runtime::json({status}, value), None => Ok(axum::response::IntoResponse::into_response({status})) }}"
            ),
            _ => format!("crate::conv_runtime::json({status}, &({code}))"),
        })
    }

    /// `StatusCode(code)` and `StatusCode(code, value)`, the code a number or
    /// a constant of `StatusCodes`.
    fn status_code(&mut self, node: Node<'t>, inner: Option<&Ty>) -> Option<String> {
        let arguments = self.arguments(node)?;
        let written = text(self.file, *arguments.first()?);
        let digits = match written.strip_prefix("StatusCodes.Status") {
            Some(rest) => {
                let own = self.locals.contains_key("StatusCodes")
                    || self.field("StatusCodes").is_some()
                    || self
                        .file
                        .project
                        .find("StatusCodes", Some(self.owner))
                        .is_some();
                rest.get(..3).filter(|_| !own)?
            }
            None => written,
        };
        let status = match digits {
            "200" => "OK",
            "201" => "CREATED",
            "202" => "ACCEPTED",
            "204" => "NO_CONTENT",
            "400" => "BAD_REQUEST",
            "401" => "UNAUTHORIZED",
            "403" => "FORBIDDEN",
            "404" => "NOT_FOUND",
            "409" => "CONFLICT",
            "422" => "UNPROCESSABLE_ENTITY",
            "500" => "INTERNAL_SERVER_ERROR",
            _ => return None,
        };
        match arguments.as_slice() {
            [_] if digits.starts_with('2') => Some(format!(
                "Ok(axum::response::IntoResponse::into_response(StatusCode::{status}))"
            )),
            [_] => {
                self.codes.insert("BE-W003");
                Some(format!(
                    "Ok(crate::conv_runtime::problem(StatusCode::{status}))"
                ))
            }
            // 204 has no body, and a string or a null is not sent as JSON.
            [_, value] if status != "NO_CONTENT" => {
                let (code, ty) = self.expr(*value, inner)?;
                if ty == Ty::Str || matches!(ty, Ty::Option(_)) {
                    return None;
                }
                self.body_of(code, &ty, status)
            }
            _ => None,
        }
    }

    fn body_of(&mut self, code: String, ty: &Ty, status: &str) -> Option<String> {
        let text_value = |t: &Ty| *t == Ty::Str;
        match ty {
            t if text_value(t) && status == "OK" => {
                Some(format!("Ok(crate::conv_runtime::text(Some({code})))"))
            }
            Ty::Option(t) if text_value(t) && status == "OK" => {
                Some(format!("Ok(crate::conv_runtime::text({code}))"))
            }
            t if !self.file.project.serialisable(t) => None,
            _ if status == "OK" => Some(format!("crate::conv_runtime::ok(&{code})")),
            _ => Some(format!(
                "crate::conv_runtime::json(StatusCode::{status}, &{code})"
            )),
        }
    }

    /// An expression used for what it does.
    fn effect(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        match node.kind() {
            "invocation_expression" => {
                if let Some(lines) = self.change_call(node, indent) {
                    return Some(lines);
                }
                (!self.lost_from_list(node)).then_some(())?;
                let (code, _) = self.call(node)?;
                Some(format!("{pad}{code};\n"))
            }
            "await_expression" => {
                let (code, _) = self.expr(node, None)?;
                Some(format!("{pad}{code};\n"))
            }
            "assignment_expression" => {
                if let Some(line) = self.built_narrow(node, indent) {
                    return Some(line);
                }
                let left = node.child_by_field_name("left")?;
                let root = body::root_name(self.file, left);
                let allowed = match self.locals.get(root) {
                    // The name itself can be set only if it is `let mut`.
                    Some(local) => local.owned && (left.kind() != "identifier" || local.assignable),
                    None => !self.is_static_method(),
                };
                allowed.then_some(())?;
                let (place, ty) = self.place(left)?;
                (!self.lost_change(left)).then_some(())?;
                let right = node.child_by_field_name("right")?;
                let op = operator(self.file, node);
                let value = self.typed(right, &ty)?;
                let fits = op == "="
                    || (matches!(op, "+=" | "-=" | "*=")
                        && matches!(ty, Ty::Int("i32" | "i64") | Ty::Float(_) | Ty::Decimal));
                fits.then_some(())?;
                let Some(plain) = op.strip_suffix('=').filter(|o| !o.is_empty()) else {
                    return Some(format!("{pad}{place} = {value};\n"));
                };
                // C# reads the target before the right side runs; `+=` of
                // Rust reads it after, so a call there is written out.
                Some(match ty {
                    Ty::Int(_) => {
                        let value = self.computed(&place, plain, &value, &ty)?;
                        format!("{pad}{place} = {value};\n")
                    }
                    _ if value.contains('?') => {
                        format!("{pad}{place} = {place} {plain} {value};\n")
                    }
                    _ => format!("{pad}{place} {op} {value};\n"),
                })
            }
            "postfix_unary_expression" | "prefix_unary_expression" => {
                let op = match syntax::operator_token(node) {
                    "++" => "+",
                    "--" => "-",
                    _ => return None,
                };
                let target = node.named_child(0)?;
                let root = body::root_name(self.file, target);
                let allowed = match self.locals.get(root) {
                    Some(local) => {
                        local.owned && (target.kind() != "identifier" || local.assignable)
                    }
                    None => !self.is_static_method(),
                };
                allowed.then_some(())?;
                (!self.lost_change(target)).then_some(())?;
                let (place, ty) = self.place(target)?;
                matches!(ty, Ty::Int(_)).then_some(())?;
                let value = self.computed(&place, op, "1", &ty)?;
                Some(format!("{pad}{place} = {value};\n"))
            }
            _ => None,
        }
    }

    /// `if (x == null) <leave>` with members of `x` read after it: from there
    /// on `x` is the object, not an `Option`.
    fn narrowed(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let condition = node.child_by_field_name("condition")?;
        let consequence = node.child_by_field_name("consequence")?;
        if node.child_by_field_name("alternative").is_some() || !self.leaves(consequence) {
            return None;
        }
        let tested = match condition.kind() {
            "binary_expression" => {
                (syntax::operator_token(condition) == "==").then_some(())?;
                let right = condition.child_by_field_name("right")?;
                (right.kind() == "null_literal").then_some(())?;
                condition.child_by_field_name("left")?
            }
            "is_pattern_expression" => {
                let pattern = condition.child_by_field_name("pattern")?;
                (text(self.file, pattern) == "null").then_some(())?;
                condition.child_by_field_name("expression")?
            }
            _ => return None,
        };
        (tested.kind() == "identifier").then_some(())?;
        let source = text(self.file, tested);
        let local = self.locals.get(source)?.clone();
        let Ty::Option(inner) = &local.ty else {
            return None;
        };
        let later: Vec<_> = walk(self.function)
            .into_iter()
            .filter(|n| n.start_byte() >= node.end_byte())
            .collect();
        let lowered = **inner == Ty::Str
            && later.iter().any(|n| {
                n.kind() == "member_access_expression"
                    && text(self.file, *n) == format!("{source}.ToLowerInvariant")
            });
        (matches!(**inner, Ty::Class(_)) || lowered).then_some(())?;
        let member = later.iter().any(|n| {
            n.kind() == "member_access_expression"
                && n.child_by_field_name("expression")
                    .is_some_and(|e| text(self.file, e) == source)
                // `new[] { x }` handed to a method that changes `x`.
                || n.kind() == "implicit_array_creation_expression"
                    && walk(*n).into_iter().any(|c| text(self.file, c) == source)
        });
        let assigned = later.iter().any(|n| {
            n.kind() == "assignment_expression"
                && n.child_by_field_name("left")
                    .is_some_and(|l| text(self.file, l) == source)
        });
        (member
            && (!assigned
                || self.only_replaced(source, &later)
                || self.reread_later(source, &later)))
        .then_some(())?;
        let pad = " ".repeat(indent);
        let body = self.block(consequence, indent + 4)?;
        let name = local.name.clone();
        let mutable = if local.assignable { "mut " } else { "" };
        let mut narrowed = local.clone();
        narrowed.ty = (**inner).clone();
        self.locals.insert(source.to_owned(), narrowed);
        let copy = self.guard_passed(source, inner, condition, indent)?;
        Some(format!(
            "{pad}let Some({mutable}{name}) = {name} else {{\n{body}{pad}}};\n{copy}"
        ))
    }

    fn block(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        if node.kind() != "block" {
            return self.statement(node, indent);
        }
        let outer = self.locals.clone();
        let mut lines = String::new();
        for statement in children(node) {
            lines.push_str(&self.statement(statement, indent)?);
        }
        self.locals = outer;
        Some(lines)
    }

    fn statement(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let lines = self.deeper(|tx| tx.one_statement(node, indent))?;
        self.written.push((node.start_byte(), lines.clone()));
        Some(lines)
    }

    fn one_statement(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        if let Some(written) = self.tracked_statement(node, indent) {
            return written;
        }
        if let Some(written) = self.session_statement(node, indent) {
            return written;
        }
        if let Some(written) = self.write_statement(node, indent) {
            return written;
        }
        match node.kind() {
            "return_statement" => self.returned(node.named_child(0), indent),
            "expression_statement" => self.effect(node.named_child(0)?, indent),
            "break_statement" => Some(format!("{pad}break;\n")),
            "continue_statement" => Some(format!("{pad}continue;\n")),
            "block" => {
                let inner = self.block(node, indent + 4)?;
                Some(format!("{pad}{{\n{inner}{pad}}}\n"))
            }
            "throw_statement" => {
                let (code, ty) = self.expr(node.named_child(0)?, None)?;
                (ty == Ty::Response(None)).then(|| format!("{pad}return Err({code});\n"))
            }
            "local_declaration_statement" => match self.built_declare(node, indent) {
                Some(lines) => Some(lines),
                None => self.local(node, indent),
            },
            "if_statement" => {
                if let Some(narrowed) = self.narrowed(node, indent) {
                    return Some(narrowed);
                }
                let test = self.typed(node.child_by_field_name("condition")?, &Ty::Bool)?;
                let first = self.block(node.child_by_field_name("consequence")?, indent + 4)?;
                let mut lines = format!("{pad}if {test} {{\n{first}{pad}}}");
                if let Some(other) = node.child_by_field_name("alternative") {
                    let other = self.block(other, indent + 4)?;
                    lines.push_str(&format!(" else {{\n{other}{pad}}}"));
                }
                lines.push('\n');
                Some(lines)
            }
            "foreach_statement" => {
                let left = node.child_by_field_name("left")?;
                let right = node.child_by_field_name("right")?;
                let source = text(self.file, left);
                let (list, Ty::Vec(item)) = self.place(right)? else {
                    return None;
                };
                // The objects of a list a method changes are changed where
                // they are, not in a copy.
                if let Some(lines) = self.changing(node, &list, &item, indent) {
                    return Some(lines);
                }
                // The list must not change while it is walked.
                let walked = body::root_name(self.file, right);
                let inside = node.child_by_field_name("body")?;
                if walk(inside)
                    .into_iter()
                    .any(|n| n.kind() == "identifier" && text(self.file, n) == walked)
                    || (list.starts_with("self.") && self.calls_a_change(inside))
                {
                    return None;
                }
                // C# hands out the object itself; the loop gets a copy.
                if !item.is_value() {
                    self.codes.insert("BE-W005");
                }
                let name = ident(source);
                // A written type converts every item, or cuts it to fit.
                let written = text(self.file, node.child_by_field_name("type")?);
                let mut first = String::new();
                let mut ty = *item;
                if written != "var" {
                    let wanted = self.file.project.ty(written, Some(self.owner))?;
                    if wanted != ty {
                        let value = self.coerce(name.clone(), &ty, &wanted)?;
                        first = format!("{pad}    let {name} = {value};\n");
                        ty = wanted;
                    }
                }
                let outer = self.locals.clone();
                self.declare(source, name.clone(), ty, false);
                let inner = self.block(inside, indent + 4)?;
                self.locals = outer;
                Some(format!(
                    "{pad}for {name} in {list}.clone() {{\n{first}{inner}{pad}}}\n"
                ))
            }
            _ => None,
        }
    }

    /// Whether the node calls a method of this class that changes it.
    fn calls_a_change(&self, node: Node<'t>) -> bool {
        let members = self.file.project.members(&self.owner.id).to_vec();
        let mutating = body::mutating(self.file, self.owner, &members);
        walk(node)
            .into_iter()
            .filter(|n| n.kind() == "invocation_expression")
            .filter_map(|n| n.child_by_field_name("function"))
            .any(|f| {
                let name = text(self.file, f).trim_start_matches("this.");
                members
                    .iter()
                    .any(|m| m.name == name && mutating.contains(&m.id))
            })
    }

    fn local(&mut self, node: Node<'t>, indent: usize) -> Option<String> {
        let pad = " ".repeat(indent);
        let declaration = children(node)
            .into_iter()
            .find(|c| c.kind() == "variable_declaration")?;
        let written = text(self.file, declaration.child_by_field_name("type")?);
        let mut lines = String::new();
        for declarator in children(declaration) {
            if declarator.kind() != "variable_declarator" {
                continue;
            }
            let source = text(self.file, declarator.child_by_field_name("name")?);
            let value = children(declarator).into_iter().nth(1)?;
            let declared = match written {
                "var" => None,
                other => Some(self.file.project.ty(other, Some(self.owner))?),
            };
            // `var x = a ?? throw e;`: there afterwards, or the body is left.
            let thrown = self.or_thrown(value);
            let (code, ty) = match thrown {
                Some((left, error, waited)) => {
                    let (code, ty) = if waited {
                        self.query(left)?
                    } else {
                        self.expr(left, None)?
                    };
                    let Ty::Option(inner) = ty else { return None };
                    let (error, raised) = self.expr(error, None)?;
                    (raised == Ty::Response(None)).then_some(())?;
                    (
                        format!(
                            "match {code} {{ Some(conv_row) => conv_row, None => return Err({error}) }}"
                        ),
                        *inner,
                    )
                }
                None => self.expr(value, declared.as_ref())?,
            };
            // What the value is made of, `?? throw` aside.
            let read = thrown.map_or(value, |(left, _, waited)| if waited { value } else { left });
            let (code, ty) = match declared {
                Some(wanted) => (self.coerce(code, &ty, &wanted)?, wanted),
                None => (code, ty),
            };
            if matches!(ty, Ty::Response(_) | Ty::Unit) {
                return None;
            }
            // An object made here is owned here.
            let made = matches!(
                value.kind(),
                "object_creation_expression" | "implicit_object_creation_expression"
            )
            // Rows of a query are new objects, and nothing writes them back.
            || (read.kind() == "await_expression" && code.contains("conv_rows"))
            // A chain over a list ends in a new one.
            || code.starts_with("{ let conv_list = ")
            || self.made_by_mapper(value);
            let name = ident(source);
            // A number is always typed: Rust would pick `i32` on its own.
            let number = self
                .file
                .project
                .holds(&ty, |t| matches!(t, Ty::Int(_) | Ty::Float(_)));
            let note = if ty == Ty::Str || (ty.is_copy() && !number) {
                String::new()
            } else {
                format!(": {}", self.rust(&ty))
            };
            let allow = crate::rustgen::allow_lint(&name)
                .map(|a| format!("{pad}{a}"))
                .unwrap_or_default();
            lines.push_str(&format!("{allow}{pad}let mut {name}{note} = {code};\n"));
            let owned = made || ty.is_value();
            self.declare(source, name, ty.clone(), owned);
            if let Some(local) = self.locals.get_mut(source) {
                local.assignable = true;
            }
            self.note_local(source, &ty, value)?;
            lines.push_str(&self.loaded_copy(source, indent));
        }
        Some(lines)
    }

    // ---- constructors ----

    /// The body as `(field, value)` if it only assigns fields.
    pub(super) fn assignments(&mut self, body: Node<'t>) -> Option<Vec<(String, String)>> {
        let mut assigned: Vec<(String, String)> = Vec::new();
        for statement in children(body) {
            let node = (statement.kind() == "expression_statement")
                .then(|| statement.named_child(0))??;
            if node.kind() != "assignment_expression" || operator(self.file, node) != "=" {
                return None;
            }
            let left = text(self.file, node.child_by_field_name("left")?);
            let name = left.strip_prefix("this.").unwrap_or(left);
            if !left.starts_with("this.") && self.locals.contains_key(name) {
                return None;
            }
            let (field, ty) = self.field(name)?;
            let right = node.child_by_field_name("right")?;
            // A field is not there to read before the object is.
            if walk(right).into_iter().any(|n| {
                let word = text(self.file, n);
                n.kind() == "identifier"
                    && !self.locals.contains_key(word)
                    && self.field(word).is_some()
            }) {
                return None;
            }
            let value = self.typed(right, &ty)?;
            if assigned.iter().any(|(f, _)| *f == field) {
                return None;
            }
            assigned.push((field, value));
        }
        Some(assigned)
    }

    /// `Self { .. }` with the assigned values and the start value of the rest.
    pub(super) fn object_literal(&mut self, assigned: Vec<(String, String)>) -> Option<String> {
        let mut parts = Vec::new();
        for field in self.file.project.fields(self.owner) {
            let Some(ty) = &field.ty else { continue };
            let value = match assigned.iter().find(|(n, _)| *n == field.name) {
                Some((_, value)) => value.clone(),
                None => body::field_default(self.file, self.owner, field.symbol, ty)?,
            };
            parts.push(format!("            {}: {value},\n", field.name));
        }
        Some(format!("        Self {{\n{}        }}\n", parts.concat()))
    }

    /// `: this(..)`.
    pub(super) fn chain(&mut self, chain: Node<'t>) -> Option<String> {
        if !chains_this(chain) {
            return None;
        }
        let list = children(chain)
            .into_iter()
            .find(|c| c.kind() == "argument_list")?;
        let arguments = children(list);
        let mut found = self
            .file
            .project
            .members(&self.owner.id)
            .iter()
            .copied()
            .filter(|m| m.kind == SymbolKind::Constructor && m.params.len() == arguments.len());
        let target = found.next()?;
        if found.next().is_some() {
            return None;
        }
        // Only a constructor that is `-> Self`: no parameters, assignments only.
        let node = self.file.node(target)?;
        let simple = target.params.is_empty()
            && children(node)
                .into_iter()
                .all(|c| c.kind() != "constructor_initializer");
        let body = node.child_by_field_name("body")?;
        if !simple
            || Tx::new(self.file, self.owner, node, Ty::Unit)
                .literal_of(body)
                .is_none()
        {
            return None;
        }
        let name = &self.file.project.layout.placed(&target.id)?.name;
        Some(format!("Self::{name}()"))
    }

    fn literal_of(&mut self, body: Node<'t>) -> Option<()> {
        self.assignments(body).map(|_| ())
    }
}
