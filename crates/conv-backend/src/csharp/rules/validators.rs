//! The rules of a FluentValidation validator (rule book 2.15c). The whole
//! constructor is written or none of it: a rule left out would let input
//! through. The default texts are the English ones of the library.

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::body::children;
use super::items::File;
use super::path;
use super::types::{Ty, attribute_names, has};

/// The rules this module writes.
const RULES: &[&str] = &[
    "NotNull",
    "NotEmpty",
    "MinimumLength",
    "MaximumLength",
    "Length",
    "EmailAddress",
    "GreaterThan",
    "WithMessage",
    "SetValidator",
    "Cascade",
    "When",
    "Unless",
    "WithName",
    "Matches",
    "RuleForEach",
];

/// `T` of `AbstractValidator<T>`, the only base.
pub(super) fn target(class: &Symbol) -> Option<&str> {
    let [base] = class.bases.as_slice() else {
        return None;
    };
    base.strip_prefix("AbstractValidator<")?.strip_suffix('>')
}

/// The methods of a converted validator: `new` and `conv_validate`.
pub(super) fn write(file: &File<'_, '_>, class: &Symbol) -> Result<String, String> {
    let application = path::read(file.index.settings.get(path::AROUND).map(String::as_str));
    let (message, lines) = validate(file, class, &application, 0)?;
    Ok(format!(
        "    pub fn new() -> AppResult<Self> {{\n        Ok(Self)\n    }}\n    #[allow(unused_variables, clippy::all)]\n    pub fn conv_validate(&self, value: &{message}, prefix: &str, failures: &mut Vec<crate::conv_runtime::ValidationFailure>) -> AppResult<()> {{\n{lines}        Ok(())\n    }}\n"
    ))
}

/// The type validated, and the statements that validate it.
fn validate(
    file: &File<'_, '_>,
    class: &Symbol,
    application: &path::Application,
    depth: usize,
) -> Result<(String, String), String> {
    let no = |why: &str| Err(format!("{}: {why}", class.name));
    if application.unwritten_rules {
        return no("the project changes the options or the language of FluentValidation");
    }
    if file
        .project
        .find("AbstractValidator", Some(class))
        .is_some()
    {
        return no("`AbstractValidator` is a type of the project");
    }
    if let Some(name) = file
        .project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .find(|s| {
            s.kind == SymbolKind::Method
                && (RULES.contains(&s.name.as_str()) || s.name == "RuleFor")
                && !s.params.is_empty()
        })
    {
        return no(&format!("the project has its own `{}`", name.name));
    }
    if ["abstract", "partial", "static", "#if"]
        .iter()
        .any(|m| has(class, m))
        || !class.type_params.is_empty()
        || !has(class, "public")
        || depth > 2
    {
        return no("it is not a plain public class");
    }
    let members = file.project.members(&class.id);
    let [constructor] = members else {
        return no("it has members besides its constructor");
    };
    if constructor.kind != SymbolKind::Constructor
        || !constructor.params.is_empty()
        || !has(constructor, "public")
    {
        return no("its constructor is not public and without parameters");
    }
    let Some(written) = target(class) else {
        return no("its base is not `AbstractValidator<T>` alone");
    };
    let Some(Ty::Class(id)) = file.project.ty(written, Some(class)) else {
        return no("the validated type is not a class of the project");
    };
    let Some(validated) = file.project.symbol(&id) else {
        return no("the validated type is not read");
    };
    // The constructor may be in another file: it is read again from there.
    let other;
    let (node, src) = match file.node(constructor) {
        Some(node) => (Some(node), file.source.text.as_str()),
        None => {
            let path = constructor
                .id
                .0
                .split_once('#')
                .map_or("", |(path, _)| path);
            let Some(text) = application.pipeline.validator_files.get(path) else {
                return no("its file cannot be read");
            };
            other = crate::csharp::syntax::parse(text);
            let span = constructor.span.start_byte..constructor.span.end_byte;
            let node = other
                .as_ref()
                .and_then(|tree| found(tree.root_node(), &span));
            (node, text.as_str())
        }
    };
    let Some(node) = node else {
        return no("its constructor cannot be found");
    };
    if node.has_error()
        || children(node)
            .iter()
            .any(|c| c.kind() == "constructor_initializer")
    {
        return no("its constructor cannot be read");
    }
    let Some(body) = node.child_by_field_name("body") else {
        return no("its constructor has no body");
    };
    let statements: Vec<Node<'_>> = match body.kind() {
        "block" => children(body),
        _ => vec![body],
    };
    let scope = Scope {
        src,
        file,
        class,
        validated,
        application,
        depth,
    };
    let mut read = Read::default();
    for statement in statements {
        scope.statement(statement, &[], true, &mut read)?;
    }
    let mut lines = String::new();
    if read.class_stops && read.rules.len() > 1 {
        lines.push_str("        let conv_class = failures.len();\n");
    }
    for (at, (conditions, rule)) in read.rules.iter().enumerate() {
        if read.class_stops && at > 0 {
            lines.push_str(
                "        if failures.len() > conv_class {\n            return Ok(());\n        }\n",
            );
        }
        lines.push_str(&scope.rule(*rule, conditions, read.rules_stop)?);
    }
    let message = file.project.rust(&Ty::Class(id), &file.uses);
    Ok((message, lines))
}

fn said_in<'a>(src: &'a str, node: Node<'_>) -> &'a str {
    src.get(node.byte_range()).unwrap_or("")
}

/// The outermost node with exactly this span.
fn found<'t>(root: Node<'t>, span: &std::ops::Range<usize>) -> Option<Node<'t>> {
    let mut at = root;
    loop {
        if at.byte_range() == *span {
            return Some(at);
        }
        let mut walk = at.walk();
        at = at
            .named_children(&mut walk)
            .find(|c| c.start_byte() <= span.start && c.end_byte() >= span.end)?;
    }
}

/// Each call of a chain, with its arguments.
type Calls<'t> = Vec<(String, Vec<Node<'t>>)>;

/// `RuleFor(x => x.A).X().Y()`: `RuleFor` or `RuleForEach`, the lambda, then
/// each call with its arguments.
fn chain<'t>(src: &str, mut node: Node<'t>) -> Option<(bool, Node<'t>, Calls<'t>)> {
    let mut calls = Vec::new();
    loop {
        if node.kind() != "invocation_expression" {
            return None;
        }
        let function = node.child_by_field_name("function")?;
        let arguments = arguments(node)?;
        match function.kind() {
            "identifier" if arguments.len() == 1 => {
                let each = match said_in(src, function) {
                    "RuleFor" => false,
                    "RuleForEach" => true,
                    _ => return None,
                };
                calls.reverse();
                return Some((each, arguments[0], calls));
            }
            "member_access_expression" => {
                let name = said_in(src, function.child_by_field_name("name")?);
                calls.push((name.to_owned(), arguments));
                node = function.child_by_field_name("expression")?;
            }
            _ => return None,
        }
    }
}

/// The arguments of a call, none of them named or `ref`.
fn arguments(call: Node<'_>) -> Option<Vec<Node<'_>>> {
    call.child_by_field_name("arguments")
        .map(children)?
        .into_iter()
        .map(|a| a.named_child(0).filter(|_| a.named_child_count() == 1))
        .collect()
}

/// The name the library puts in a text: `SplitPascalCase` of the whole path, so
/// `User.UserName` is `User User Name`. Only for names of ASCII letters,
/// digits and `_`.
fn split_words(path: &str) -> Option<String> {
    let all: Vec<char> = path.chars().collect();
    if all.is_empty()
        || !all
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
    {
        return None;
    }
    let upper = |at: usize| all.get(at).is_some_and(char::is_ascii_uppercase);
    let mut out = String::new();
    for (at, c) in all.iter().enumerate() {
        if c.is_ascii_uppercase()
            && ((at > 1 && !upper(at - 1)) || (at + 1 < all.len() && !upper(at + 1)))
        {
            out.push(' ');
        }
        if *c != '.' || !upper(at + 1) {
            out.push(*c);
        }
    }
    Some(out.trim().to_owned())
}

/// A literal string, or a constant of the project that is one. No text with a
/// placeholder or an escape.
fn message(src: &str, node: Node<'_>, application: &path::Application) -> Option<String> {
    let written = said_in(src, node);
    let value = if node.kind() == "string_literal" {
        written.strip_prefix('"')?.strip_suffix('"')?.to_owned()
    } else {
        let asked = format!(".{written}");
        let mut found = application
            .constants
            .iter()
            .filter(|(name, _)| format!(".{name}").ends_with(&asked));
        let (_, value) = found.next()?;
        if found.next().is_some() || !written.contains('.') {
            return None;
        }
        value.clone()
    };
    (!value.contains(['{', '}', '\\', '"'])).then_some(value)
}

fn number(src: &str, node: Node<'_>) -> Option<i32> {
    said_in(src, node)
        .parse()
        .ok()
        .filter(|_| node.kind() == "integer_literal")
}

/// The test that fails `Matches`, for the patterns that need no regex engine:
/// `^`, one set of ASCII characters, a count, then `$` or `\z`.
fn pattern(src: &str, node: Node<'_>) -> Option<String> {
    let written = said_in(src, node);
    let regex = match node.kind() {
        "string_literal" => written
            .strip_prefix('"')?
            .strip_suffix('"')?
            .replace("\\\\", "\\"),
        "verbatim_string_literal" => written.strip_prefix("@\"")?.strip_suffix('"')?.to_owned(),
        _ => return None,
    };
    // `$` of .NET also matches before a last line feed.
    let (body, last_line) = match regex.strip_suffix('$') {
        Some(body) => (body, true),
        None => (regex.strip_suffix("\\z")?, false),
    };
    let (set, count) = body.strip_prefix("^[")?.split_once(']')?;
    let mut set: Vec<char> = set.chars().collect();
    let mut parts = Vec::new();
    // A `-` first or last is itself.
    for at_end in [true, false] {
        let dash = if at_end { set.last() } else { set.first() };
        if dash == Some(&'-') {
            if at_end {
                set.pop();
            } else {
                set.remove(0);
            }
            parts.push("b'-'".to_owned());
        }
    }
    let mut at = 0;
    while at < set.len() {
        let from = set[at];
        if set.get(at + 1) == Some(&'-') {
            let to = *set.get(at + 2)?;
            let same = (from.is_ascii_digit() && to.is_ascii_digit())
                || (from.is_ascii_lowercase() && to.is_ascii_lowercase())
                || (from.is_ascii_uppercase() && to.is_ascii_uppercase());
            if !same || from > to {
                return None;
            }
            parts.push(format!("b'{from}'..=b'{to}'"));
            at += 3;
        } else if from.is_ascii_alphanumeric() || "_.@ ".contains(from) {
            parts.push(format!("b'{from}'"));
            at += 1;
        } else {
            return None;
        }
    }
    if parts.is_empty() {
        return None;
    }
    let digits = |s: &str| -> Option<u32> {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    let length = match count {
        "" => "t.len() == 1".to_owned(),
        "+" => "!t.is_empty()".to_owned(),
        "*" => String::new(),
        _ => {
            let inner = count.strip_prefix('{')?.strip_suffix('}')?;
            match inner.split_once(',') {
                None => format!("t.len() == {}", digits(inner)?),
                Some((min, "")) => format!("t.len() >= {}", digits(min)?),
                Some((min, max)) => {
                    format!("({}..={}).contains(&t.len())", digits(min)?, digits(max)?)
                }
            }
        }
    };
    let text = if last_line {
        "v.strip_suffix('\\n').unwrap_or(v.as_str())"
    } else {
        "v.as_str()"
    };
    let all = format!("t.bytes().all(|b| matches!(b, {}))", parts.join(" | "));
    let whole = if length.is_empty() {
        all
    } else {
        format!("{length} && {all}")
    };
    Some(format!("{{ let t = {text}; !({whole}) }}"))
}

/// A test that runs `reach` first.
fn after(reach: &str, test: String) -> String {
    if reach.is_empty() {
        test
    } else {
        format!("{{ {reach}{test} }}")
    }
}

/// The statements of a constructor, read but not yet written.
#[derive(Default)]
struct Read<'t> {
    class_stops: bool,
    rules_stop: bool,
    /// Each rule with the conditions of the blocks around it.
    rules: Vec<(Vec<String>, Node<'t>)>,
}

/// One validator of a chain: the test that fails it (`None`: it never does),
/// its own or its default text, and its conditions.
#[derive(Default)]
struct Check {
    test: Option<String>,
    own: Option<String>,
    /// With `{0}` for the name.
    default: Option<String>,
    conditions: Vec<String>,
    /// `SetValidator`: the call of the other validator.
    nested: Option<String>,
}

/// Where a path of properties leads.
struct Leaf {
    /// The statements that fail as C# does on a `null` on the way.
    reach: String,
    value: String,
    optional: bool,
    ty: Ty,
    attributes: Vec<String>,
}

/// What every statement of one constructor is read with.
struct Scope<'s, 'a, 'b> {
    src: &'s str,
    file: &'s File<'a, 'b>,
    class: &'s Symbol,
    validated: &'s Symbol,
    application: &'s path::Application,
    depth: usize,
}

impl Scope<'_, '_, '_> {
    fn no<T>(&self, why: &str) -> Result<T, String> {
        Err(format!("{}: {why}", self.class.name))
    }

    /// A rule, a `When` or `Unless` block, or a cascade mode of the class.
    fn statement<'t>(
        &self,
        statement: Node<'t>,
        conditions: &[String],
        top: bool,
        read: &mut Read<'t>,
    ) -> Result<(), String> {
        let expression = match statement.kind() {
            "expression_statement" | "arrow_expression_clause" => statement.named_child(0),
            "invocation_expression" | "assignment_expression" => Some(statement),
            _ => None,
        };
        let Some(expression) = expression else {
            return self.no("it holds a statement that is not a rule");
        };
        if expression.kind() == "assignment_expression" && top {
            let said: String = said_in(self.src, expression).split_whitespace().collect();
            let (stops, mode) = match said.split_once('=') {
                Some(("ClassLevelCascadeMode", mode)) => (&mut read.class_stops, mode),
                Some(("RuleLevelCascadeMode", mode)) => (&mut read.rules_stop, mode),
                _ => return self.no("it holds an assignment that is not a cascade mode"),
            };
            *stops = match mode {
                "CascadeMode.Stop" => true,
                "CascadeMode.Continue" => false,
                _ => return self.no("a cascade mode is not written there"),
            };
            return Ok(());
        }
        let function = expression.child_by_field_name("function");
        let block = function
            .filter(|f| f.kind() == "identifier")
            .map(|f| said_in(self.src, f));
        let Some(word @ ("When" | "Unless")) = block else {
            read.rules.push((conditions.to_vec(), expression));
            return Ok(());
        };
        let Some([predicate, rules]) =
            arguments(expression).and_then(|a| <[Node<'_>; 2]>::try_from(a).ok())
        else {
            return self.no("a `When` block takes other arguments");
        };
        let mut conditions = conditions.to_vec();
        conditions.push(self.condition(predicate, word == "Unless")?);
        let body = (rules.kind() == "lambda_expression"
            && said_in(self.src, rules)
                .split_once("=>")
                .is_some_and(|(taken, _)| taken.trim() == "()"))
        .then(|| rules.child_by_field_name("body"))
        .flatten();
        let Some(body) = body else {
            return self.no("a `When` block holds no plain lambda");
        };
        let inner = match body.kind() {
            "block" => children(body),
            _ => vec![body],
        };
        for statement in inner {
            self.statement(statement, &conditions, false, read)?;
        }
        Ok(())
    }

    /// `x => <a test of the message>` as a Rust expression.
    fn condition(&self, lambda: Node<'_>, unless: bool) -> Result<String, String> {
        let parameter = said_in(self.src, lambda)
            .split_once("=>")
            .map(|(p, _)| p.trim());
        let body = lambda.child_by_field_name("body");
        let (true, Some(parameter), Some(body)) =
            (lambda.kind() == "lambda_expression", parameter, body)
        else {
            return self.no("a condition is no plain lambda");
        };
        let test = self.test(parameter, body)?;
        Ok(if unless { format!("!({test})") } else { test })
    }

    fn test(&self, parameter: &str, node: Node<'_>) -> Result<String, String> {
        let no = || self.no("a condition is not converted");
        let said = |n: Node<'_>| said_in(self.src, n).trim();
        match node.kind() {
            "parenthesized_expression" => match node.named_child(0) {
                Some(inner) => self.test(parameter, inner),
                None => no(),
            },
            "prefix_unary_expression" => match node.named_child(0) {
                Some(inner) if said(node).starts_with('!') => {
                    Ok(format!("!({})", self.test(parameter, inner)?))
                }
                _ => no(),
            },
            "binary_expression" => {
                let (Some(left), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) else {
                    return no();
                };
                let operator = self
                    .src
                    .get(left.end_byte()..right.start_byte())
                    .unwrap_or("")
                    .trim();
                match operator {
                    "&&" | "||" => Ok(format!(
                        "({} {operator} {})",
                        self.test(parameter, left)?,
                        self.test(parameter, right)?
                    )),
                    "==" | "!=" if said(right) == "null" => {
                        self.is_null(parameter, left, operator == "!=")
                    }
                    _ => no(),
                }
            }
            "is_pattern_expression" => {
                let (Some(left), Some(right)) = (
                    node.child_by_field_name("expression"),
                    node.child_by_field_name("pattern"),
                ) else {
                    return no();
                };
                let written: String = said(right).split_whitespace().collect();
                match written.as_str() {
                    "null" => self.is_null(parameter, left, false),
                    "notnull" => self.is_null(parameter, left, true),
                    _ => {
                        let (not, written) = match written.strip_prefix("not{") {
                            Some(rest) => (true, format!("{{{rest}")),
                            None => (false, written),
                        };
                        let flag = written
                            .strip_prefix('{')
                            .and_then(|w| w.strip_suffix('}'))
                            .and_then(|w| w.trim_end_matches(',').split_once(':'));
                        let Some((name, wanted @ ("true" | "false" | "null"))) = flag else {
                            return no();
                        };
                        if wanted == "null" {
                            return no();
                        }
                        let leaf = self.leaf(parameter, left, Some((name, wanted == "true")))?;
                        let test = match (&leaf.ty, leaf.optional) {
                            (Ty::Bool, false) => leaf.value.clone(),
                            _ => return no(),
                        };
                        let test = if not { format!("!({test})") } else { test };
                        Ok(after(&leaf.reach, test))
                    }
                }
            }
            "member_access_expression" => {
                let leaf = self.leaf(parameter, node, None)?;
                match (&leaf.ty, leaf.optional) {
                    (Ty::Bool, false) => Ok(after(&leaf.reach, leaf.value)),
                    _ => no(),
                }
            }
            "invocation_expression" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return no();
                };
                let (Some([argument]), name) = (
                    arguments(node).and_then(|a| <[Node<'_>; 1]>::try_from(a).ok()),
                    said(function),
                ) else {
                    return no();
                };
                let empty = match name {
                    "string.IsNullOrEmpty" => "v.is_empty()",
                    "string.IsNullOrWhiteSpace" => "v.chars().all(char::is_whitespace)",
                    _ => return no(),
                };
                let leaf = self.leaf(parameter, argument, None)?;
                if leaf.ty != Ty::Str {
                    return no();
                }
                let test = if leaf.optional {
                    format!("{}.as_ref().is_none_or(|v| {empty})", leaf.value)
                } else {
                    format!("{{ let v = &{}; {empty} }}", leaf.value)
                };
                Ok(after(&leaf.reach, test))
            }
            _ => no(),
        }
    }

    fn is_null(&self, parameter: &str, node: Node<'_>, not: bool) -> Result<String, String> {
        let leaf = self.leaf(parameter, node, None)?;
        // A value that cannot be null is never null.
        let test = match (leaf.optional, not) {
            (true, false) => format!("{}.is_none()", leaf.value),
            (true, true) => format!("{}.is_some()", leaf.value),
            (false, _) => not.to_string(),
        };
        Ok(after(&leaf.reach, test))
    }

    /// `x.A.B`; with `flag`, whether there is an object there whose property
    /// of that name has that value. No object matches neither value.
    fn leaf(
        &self,
        parameter: &str,
        node: Node<'_>,
        flag: Option<(&str, bool)>,
    ) -> Result<Leaf, String> {
        let written: String = said_in(self.src, node).split_whitespace().collect();
        let mut parts = written.split('.');
        if parts.next() != Some(parameter) {
            return self.no("a path does not start at the message");
        }
        let parts: Vec<&str> = parts.collect();
        if parts.is_empty() {
            return self.no("a path names no property");
        }
        let mut leaf = self.path(&parts)?;
        if let Some((flag, wanted)) = flag {
            let Ty::Class(id) = &leaf.ty else {
                return self.no("a pattern is not on an object of the project");
            };
            let found = self.file.project.symbol(id).and_then(|owner| {
                self.file
                    .project
                    .fields(owner)
                    .into_iter()
                    .find(|f| f.source == flag)
            });
            let Some((name, Some(Ty::Bool))) = found.map(|f| (f.name, f.ty)) else {
                return self.no("a pattern does not test a `bool` property");
            };
            let not = if wanted { "" } else { "!" };
            leaf.value = if leaf.optional {
                format!("{}.as_ref().is_some_and(|o| {not}o.{name})", leaf.value)
            } else {
                format!("{not}{}.{name}", leaf.value)
            };
            (leaf.optional, leaf.ty) = (false, Ty::Bool);
        }
        Ok(leaf)
    }

    fn path(&self, parts: &[&str]) -> Result<Leaf, String> {
        let mut owner = self.validated;
        let mut value = "value".to_owned();
        let mut reach = String::new();
        for (at, part) in parts.iter().enumerate() {
            let field = self
                .file
                .project
                .fields(owner)
                .into_iter()
                .find(|f| f.source == *part);
            // A property with a setter that only stores is read where it is
            // stored.
            let stored = || {
                let owner = self.file.project.symbol(&owner.id)?;
                super::inputs::bound(self.file, &self.application.inputs, owner)?
                    .into_iter()
                    .find(|b| b.source == *part)
                    .map(|b| {
                        (
                            b.field,
                            Some(Ty::Option(Box::new(b.ty))),
                            b.property.attributes.clone(),
                        )
                    })
            };
            let found = field.map(|f| (f.name, f.ty, f.attributes)).or_else(stored);
            let Some((name, Some(ty), attributes)) = found else {
                return self.no(&format!("`{part}` is not a property that is read"));
            };
            value = format!("{value}.{name}");
            if at + 1 == parts.len() {
                let (optional, ty) = match ty {
                    Ty::Option(inner) => (true, *inner),
                    other => (false, other),
                };
                return Ok(Leaf {
                    reach,
                    value,
                    optional,
                    ty,
                    attributes: attribute_names(&attributes),
                });
            }
            let next = match &ty {
                Ty::Class(id) => Some(id),
                Ty::Option(inner) => match inner.as_ref() {
                    Ty::Class(id) => {
                        // C# throws `NullReferenceException` inside the validator.
                        reach.push_str(&format!(
                            "let Some(v{at}) = &{value} else {{ return Err(AppError::internal(\"NullReferenceException\")); }};\n            "
                        ));
                        value = format!("v{at}");
                        Some(id)
                    }
                    _ => None,
                },
                _ => None,
            };
            let Some(found) = next.and_then(|id| self.file.project.symbol(id)) else {
                return self.no(&format!("`{part}` is not a class of the project"));
            };
            owner = found;
        }
        self.no("`RuleFor` names no property")
    }

    /// One `RuleFor` or `RuleForEach` statement.
    fn rule(&self, expression: Node<'_>, around: &[String], stops: bool) -> Result<String, String> {
        let Some((each, lambda, calls)) = chain(self.src, expression) else {
            return self.no("it holds a statement that is not a `RuleFor` chain");
        };
        // `x => x.A.B`, and nothing else.
        let Some((parameter, path)) = said_in(self.src, lambda).split_once("=>") else {
            return self.no("`RuleFor` takes no plain lambda");
        };
        let mut parts = path.trim().split('.');
        if lambda.kind() != "lambda_expression" || parts.next() != Some(parameter.trim()) {
            return self.no("`RuleFor` does not name a property of the message");
        }
        let parts: Vec<&str> = parts.map(str::trim).collect();
        if parts.is_empty() {
            return self.no("`RuleFor` names no property");
        }
        let property = parts.join(".");
        let mut leaf = self.path(&parts)?;
        // The collection of `RuleForEach`; the rules see one element.
        let collection = if each {
            let Ty::Vec(item) = leaf.ty.clone() else {
                return self.no("`RuleForEach` is not on a list");
            };
            let all = (leaf.value.clone(), leaf.optional);
            leaf.value = "(*item)".to_owned();
            (leaf.optional, leaf.ty) = match *item {
                Ty::Option(inner) => (true, *inner),
                other => (false, other),
            };
            Some(all)
        } else {
            None
        };
        let element = if each { "[{at}]" } else { "" };
        let (value, optional, ty) = (&leaf.value, leaf.optional, &leaf.ty);
        // `v` in the tests below is the value, never null.
        let present = |test: String| {
            if optional {
                format!("{value}.as_ref().is_some_and(|v| {test})")
            } else {
                format!("{{ let v = &{value}; {test} }}")
            }
        };
        let null_or = |test: Option<String>| match (optional, test) {
            (true, Some(test)) => Some(format!("{value}.as_ref().is_none_or(|v| {test})")),
            (true, None) => Some(format!("{value}.is_none()")),
            (false, Some(test)) => Some(format!("{{ let v = &{value}; {test} }}")),
            (false, None) => None,
        };
        let mut stop = stops;
        let mut named = None;
        let mut checks: Vec<Check> = Vec::new();
        for (name, arguments) in &calls {
            let name = name.as_str();
            let numbers: Vec<i32> = arguments
                .iter()
                .filter_map(|a| number(self.src, *a))
                .collect();
            let failing = |test: Option<String>, default: String| Check {
                test,
                default: Some(default),
                ..Check::default()
            };
            let length = "v.encode_utf16().count()";
            match (name, ty, arguments.as_slice()) {
                ("Cascade", _, [mode]) => {
                    stop = match said_in(self.src, *mode) {
                        "CascadeMode.Stop" => true,
                        "CascadeMode.Continue" => false,
                        _ => return self.no("a cascade mode is not written there"),
                    };
                }
                ("NotNull", Ty::Str | Ty::Class(_) | Ty::Vec(_) | Ty::Int(_), []) => {
                    // A value that cannot be null never fails.
                    checks.push(failing(null_or(None), "'{0}' must not be empty.".into()));
                }
                ("NotEmpty", Ty::Str | Ty::Vec(_) | Ty::Int(_), []) => {
                    let test = match ty {
                        Ty::Str => Some("v.chars().all(char::is_whitespace)".to_owned()),
                        Ty::Vec(_) => Some("v.is_empty()".to_owned()),
                        // Zero is not the default of `int?`.
                        _ if optional => None,
                        _ => Some("*v == 0".to_owned()),
                    };
                    checks.push(failing(null_or(test), "'{0}' must not be empty.".into()));
                }
                ("MinimumLength" | "MaximumLength" | "Length", Ty::Str, _) => {
                    let (test, said) = match (name, numbers.as_slice(), arguments.len()) {
                        ("MinimumLength", [min], 1) => (
                            format!("{length} < {min}"),
                            format!(
                                "The length of '{{0}}' must be at least {min} characters. You entered {{len}} characters."
                            ),
                        ),
                        ("MaximumLength", [max], 1) => (
                            format!("{length} > {max}"),
                            format!(
                                "The length of '{{0}}' must be {max} characters or fewer. You entered {{len}} characters."
                            ),
                        ),
                        ("Length", [min, max], 2) => (
                            format!("!({min}..={max}).contains(&{length})"),
                            format!(
                                "'{{0}}' must be between {min} and {max} characters. You entered {{len}} characters."
                            ),
                        ),
                        _ => return self.no("a length is not a number written there"),
                    };
                    checks.push(failing(Some(present(test)), said));
                }
                ("EmailAddress", Ty::Str, []) => {
                    let test = "!v.find('@').is_some_and(|i| i > 0 && i != v.len() - 1 && v.rfind('@') == Some(i))";
                    checks.push(failing(
                        Some(present(test.to_owned())),
                        "'{0}' is not a valid email address.".into(),
                    ));
                }
                ("Matches", Ty::Str, [argument]) => {
                    let Some(test) = pattern(self.src, *argument) else {
                        return self.no("this pattern of `Matches` is not converted");
                    };
                    checks.push(failing(
                        Some(present(test)),
                        "'{0}' is not in the correct format.".into(),
                    ));
                }
                ("GreaterThan", Ty::Int(_), [_]) if numbers.len() == 1 => {
                    let n = numbers[0];
                    checks.push(failing(
                        Some(present(format!("*v <= {n}"))),
                        format!("'{{0}}' must be greater than '{n}'."),
                    ));
                }
                ("WithName", _, [argument]) => {
                    let Some(said) = message(self.src, *argument, self.application) else {
                        return self.no("a name is not a plain text of the project");
                    };
                    named = Some(said);
                }
                ("WithMessage", _, [argument]) => {
                    let Some(said) = message(self.src, *argument, self.application) else {
                        return self.no("a message is not a plain text of the project");
                    };
                    match checks.last_mut() {
                        Some(last) if last.test.is_some() && last.own.is_none() => {
                            last.own = Some(said);
                        }
                        _ => {
                            return self.no("`WithMessage` does not follow a rule that is written");
                        }
                    }
                }
                ("When" | "Unless", _, [predicate, rest @ ..]) => {
                    let condition = self.condition(*predicate, name == "Unless")?;
                    let only_last = match rest {
                        [] => false,
                        [to] => match said_in(self.src, *to) {
                            "ApplyConditionTo.AllValidators" => false,
                            "ApplyConditionTo.CurrentValidator" => true,
                            _ => return self.no("what a condition applies to is not written"),
                        },
                        _ => return self.no("a condition takes other arguments"),
                    };
                    let from = if only_last {
                        checks.len().saturating_sub(1)
                    } else {
                        0
                    };
                    for check in &mut checks[from..] {
                        check.conditions.push(condition.clone());
                    }
                }
                ("SetValidator", Ty::Class(_), [argument]) => {
                    let made = said_in(self.src, *argument);
                    let child = made
                        .strip_prefix("new ")
                        .and_then(|m| m.strip_suffix("()"))
                        .and_then(|name| self.file.project.find(name.trim(), Some(self.class)))
                        .filter(|child| {
                            target(child)
                                .and_then(|t| self.file.project.ty(t, Some(child)))
                                .is_some_and(|t| t == *ty)
                        });
                    let Some(child) = child else {
                        return self.no("the nested validator is not found for this type");
                    };
                    // It must itself be written, or the call would not exist.
                    validate(self.file, child, self.application, self.depth + 1)?;
                    let Some(path) = self.file.project.layout.type_path(&child.id) else {
                        return self.no("the nested validator has no place in the output");
                    };
                    let prefix = format!("&format!(\"{{prefix}}{property}{element}.\")");
                    let call = |v: &str| {
                        format!("{path}::new()?.conv_validate({v}, {prefix}, failures)?;")
                    };
                    let call = if optional {
                        format!("if let Some(v) = &{value} {{ {} }}", call("v"))
                    } else {
                        call(&format!("&{value}"))
                    };
                    checks.push(Check {
                        nested: Some(call),
                        ..Check::default()
                    });
                }
                _ => return self.no(&format!("`{name}` is not converted for this property")),
            }
        }
        if stop && checks.iter().any(|c| c.nested.is_some()) {
            return self.no("a nested validator under `CascadeMode.Stop` is not converted");
        }
        // An attribute may give the property another name.
        let renamed = leaf
            .attributes
            .iter()
            .any(|a| a == "Display" || a == "DisplayName");
        let shown = named.or_else(|| split_words(&property).filter(|_| !renamed));
        let checks: Vec<Check> = checks
            .into_iter()
            .filter(|c| c.test.is_some() || c.nested.is_some())
            .collect();
        // One condition for the whole rule is written around it.
        let shared = checks
            .first()
            .filter(|first| checks.iter().all(|c| c.conditions == first.conditions))
            .map(|first| first.conditions.clone());
        let mixed = shared.is_none() && !checks.is_empty();
        if mixed && each && !leaf.reach.is_empty() {
            return self.no("conditions of one element rule differ on a nested list");
        }
        let around: Vec<String> = around
            .iter()
            .cloned()
            .chain(shared.unwrap_or_default())
            .collect();
        let mut body = String::new();
        for check in &checks {
            let code = match (&check.test, &check.nested) {
                (_, Some(call)) => format!("            {call}\n"),
                (Some(test), None) => {
                    let said = check.own.clone().or_else(|| {
                        let shown = shown.as_ref()?;
                        check.default.as_ref().map(|d| d.replace("{0}", shown))
                    });
                    let Some(said) = said else {
                        return self.no("the default text of this property is not certain");
                    };
                    let said = if said.contains("{len}") {
                        let counted = if optional {
                            format!("{value}.as_ref().map_or(0, |v| v.encode_utf16().count())")
                        } else {
                            format!("{value}.encode_utf16().count()")
                        };
                        format!("format!({said:?}, len = {counted})")
                    } else {
                        format!("String::from({said:?})")
                    };
                    let guard = if stop {
                        "failures.len() == before && "
                    } else {
                        ""
                    };
                    let key = format!("{{prefix}}{property}{element}");
                    format!(
                        "            if {guard}{test} {{\n                failures.push(crate::conv_runtime::ValidationFailure {{ property_name: format!(\"{key}\"), error_message: {said} }});\n            }}\n"
                    )
                }
                (None, None) => continue,
            };
            if mixed && !check.conditions.is_empty() {
                let guard = if stop {
                    "failures.len() == before && "
                } else {
                    ""
                };
                // The property is read only when the condition holds.
                body.push_str(&format!(
                    "            if {guard}{} {{\n            {}{code}            }}\n",
                    check.conditions.join(" && "),
                    if each { "" } else { &leaf.reach },
                ));
            } else {
                if mixed && !each && !leaf.reach.is_empty() {
                    body.push_str(&format!(
                        "            {{\n            {}{code}            }}\n",
                        leaf.reach
                    ));
                } else {
                    body.push_str(&code);
                }
            }
        }
        let before = if stop {
            "            let before = failures.len();\n"
        } else {
            ""
        };
        let mut out = String::from("        {\n");
        if !mixed && !leaf.reach.is_empty() {
            out.push_str(&format!("            {}\n", leaf.reach.trim_end()));
        }
        match &collection {
            None => {
                out.push_str(before);
                out.push_str(&body);
            }
            Some((all, optional)) => {
                let all = if *optional {
                    format!("{all}.iter().flatten()")
                } else {
                    format!("{all}.iter()")
                };
                out.push_str(&format!(
                    "{before}            for (at, item) in {all}.enumerate() {{\n{body}            }}\n"
                ));
            }
        }
        out.push_str("        }\n");
        if !around.is_empty() {
            out = format!("        if {} {}", around.join(" && "), out.trim_start());
        }
        Ok(out)
    }
}
