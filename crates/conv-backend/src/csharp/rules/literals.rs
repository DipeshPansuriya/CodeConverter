//! Where the literals and comments of one C# function are, read from the parse
//! tree: what `conv_core` hides from a model, and what a stub comment leaves
//! out. Nothing here is found line by line.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use conv_core::llm::names_secret;
use conv_core::model::{Literal, LiteralKind};
use tree_sitter::Node;

use super::super::lexical;

/// What stands at one place of the source.
enum Piece {
    /// A comment or a directive line.
    Drop,
    Literal {
        kind: LiteralKind,
        value: Option<String>,
        before: String,
        after: String,
        names: Vec<String>,
    },
}

struct Found {
    at: Range<usize>,
    piece: Piece,
}

/// The source of the function at `span`, without comments and directives, and
/// where its literals are. `None` if that cannot be told for sure: the parser
/// found an error, or the plain lexical reading sees a text where it sees none.
pub(super) fn of(
    text: &str,
    reading: Option<&lexical::Reading>,
    node: Node<'_>,
    span: Range<usize>,
) -> Option<(String, Vec<Literal>)> {
    let found = pieces(text, reading?, node, &span)?;
    let mut source = String::new();
    let mut literals = Vec::new();
    let mut done = span.start;
    for Found { at, piece } in found {
        source.push_str(text.get(done..at.start)?);
        done = at.end;
        if let Piece::Literal {
            kind,
            value,
            before,
            after,
            names,
        } = piece
        {
            let start = source.len();
            source.push_str(text.get(at)?);
            let (names, kinds) = told_apart(names);
            literals.push(Literal {
                start,
                end: source.len(),
                kind,
                value,
                before,
                after,
                names,
                kinds,
            });
        }
    }
    source.push_str(text.get(done..span.end)?);
    Some((source, literals))
}

/// The same source for a comment of the output: in place of every string,
/// comment and secret number stands where it is to be read. `None` as for
/// [`of`].
pub(super) fn for_comment(
    text: &str,
    reading: Option<&lexical::Reading>,
    node: Node<'_>,
    span: Range<usize>,
    path: &str,
) -> Option<String> {
    let found = pieces(text, reading?, node, &span)?;
    let mut out = String::new();
    let mut done = span.start;
    let mut line = 1;
    let mut counted = 0;
    for Found { at, piece } in found {
        line += text.get(counted..at.start)?.matches('\n').count();
        counted = at.start;
        let see = format!("<hidden, see {path}:{line}>");
        let written = text.get(at.clone())?;
        let with = match piece {
            Piece::Drop if written.starts_with('#') => String::new(),
            Piece::Drop => format!("/* {see} */"),
            Piece::Literal {
                kind, names, value, ..
            } => match kind {
                LiteralKind::Text if value.as_deref() != Some("") => {
                    if written.contains(['"', '\'']) && !written.starts_with(':') {
                        format!("\"{see}\"")
                    } else {
                        see
                    }
                }
                LiteralKind::Char | LiteralKind::Number if names_secret(&names) => see,
                _ => written.to_owned(),
            },
        };
        out.push_str(text.get(done..at.start)?);
        out.push_str(&with);
        done = at.end;
    }
    out.push_str(text.get(done..span.end)?);
    Some(out)
}

/// Every literal under `node`, with the names around it. What the parser does
/// not understand gives no literal here, so the caller says so.
pub(super) fn all(text: &str, node: Node<'_>) -> Option<Vec<Literal>> {
    let (found, _) = walk(text, node)?;
    let literals = found
        .into_iter()
        .filter_map(|Found { at, piece }| match piece {
            Piece::Drop => None,
            Piece::Literal {
                kind,
                value,
                before,
                after,
                names,
            } => {
                let (names, kinds) = told_apart(names);
                Some(Literal {
                    start: at.start,
                    end: at.end,
                    kind,
                    value,
                    before,
                    after,
                    names,
                    kinds,
                })
            }
        });
    Some(literals.collect())
}

/// The comments and literals under `node`, and what the parser calls quoted.
fn walk<'t>(text: &str, node: Node<'t>) -> Option<(Vec<Found>, Vec<Range<usize>>)> {
    let mut found = Vec::new();
    // What the parser calls a comment or a literal, as a whole.
    let mut quoted: Vec<Range<usize>> = Vec::new();
    let mut names = Names::default();
    let mut work = vec![node];
    while let Some(node) = work.pop() {
        let at = node.byte_range();
        let written = text.get(at.clone())?;
        let mut literal = |kind, value, names| {
            found.push(Found {
                at: at.clone(),
                piece: Piece::Literal {
                    kind,
                    value,
                    before: quote(kind).into(),
                    after: quote(kind).into(),
                    names,
                },
            });
        };
        match node.kind() {
            "comment" => {
                quoted.push(at.clone());
                found.push(Found {
                    at,
                    piece: Piece::Drop,
                });
                continue;
            }
            "string_literal" => {
                literal(LiteralKind::Text, plain(written), names.around(text, node));
                quoted.push(at);
                continue;
            }
            "verbatim_string_literal" => {
                literal(
                    LiteralKind::Text,
                    verbatim(written),
                    names.around(text, node),
                );
                quoted.push(at);
                continue;
            }
            "raw_string_literal" => {
                literal(LiteralKind::Text, raw(written), names.around(text, node));
                quoted.push(at);
                continue;
            }
            "character_literal" => {
                literal(
                    LiteralKind::Char,
                    character(written),
                    names.around(text, node),
                );
                quoted.push(at);
                continue;
            }
            "integer_literal" | "real_literal" => {
                literal(
                    LiteralKind::Number,
                    number(written),
                    names.around(text, node),
                );
                continue;
            }
            "interpolated_string_expression" => {
                quoted.push(at);
                interpolated(text, node, &mut names, &mut found)?;
            }
            _ => {}
        }
        for child in node.children(&mut node.walk()) {
            names.parents.insert(child.id(), node);
            work.push(child);
        }
    }
    Some((found, quoted))
}

/// In the order of the source, none inside another.
fn pieces<'t>(
    text: &str,
    reading: &lexical::Reading,
    node: Node<'t>,
    span: &Range<usize>,
) -> Option<Vec<Found>> {
    if node.has_error() {
        return None;
    }
    let (mut found, mut quoted) = walk(text, node)?;
    // Directive lines: `#region` carries free text.
    let mut at = span.start;
    while at < span.end {
        let directive = |i: usize| reading.directive.get(i).copied().unwrap_or(false);
        if directive(at) {
            let from = at;
            while at < span.end && directive(at) {
                at += 1;
            }
            found.push(Found {
                at: from..at,
                piece: Piece::Drop,
            });
        } else {
            at += 1;
        }
    }
    quoted.sort_by_key(|r| r.start);
    let mut next = quoted.iter().peekable();
    let mut inside = 0;
    for at in span.clone() {
        while let Some(range) = next.peek().filter(|r| r.start <= at) {
            inside = inside.max(range.end);
            next.next();
        }
        if reading.opaque.get(at) == Some(&true) && at >= inside {
            return None;
        }
    }
    found.sort_by_key(|f| f.at.start);
    let mut done = span.start;
    for piece in &found {
        if piece.at.start < done || piece.at.end > span.end {
            return None;
        }
        done = piece.at.end;
    }
    Some(found)
}

fn quote(kind: LiteralKind) -> &'static str {
    match kind {
        LiteralKind::Text => "\"",
        LiteralKind::Char => "'",
        LiteralKind::Number => "",
    }
}

/// The text parts and format clauses of `$"..."`. A part is shown to a model as
/// a hole with a string in it, so that it is a whole literal there too.
fn interpolated<'t>(
    text: &str,
    node: Node<'t>,
    names: &mut Names<'t>,
    found: &mut Vec<Found>,
) -> Option<()> {
    let written = text.get(node.byte_range())?;
    let dollars = written.bytes().take_while(|b| matches!(b, b'$' | b'@'));
    let dollars = dollars.filter(|b| *b == b'$').count();
    let is_verbatim = written.get(..3)?.contains('@');
    let is_raw = written.trim_start_matches(['$', '@']).starts_with("\"\"\"");
    let around = names.around(text, node);
    let children: Vec<Node<'_>> = node.children(&mut node.walk()).collect();
    let part = |n: &Node<'_>| matches!(n.kind(), "string_content" | "escape_sequence");
    let mut i = 0;
    while i < children.len() {
        let child = children[i];
        if part(&child) {
            let start = child.start_byte();
            let mut end = child.end_byte();
            while children.get(i + 1).is_some_and(part) {
                i += 1;
                end = children[i].end_byte();
            }
            let inner = text.get(start..end)?;
            let value = if is_raw {
                // Over lines the indentation is cut: not read here.
                (!written.contains('\n')).then(|| inner.to_owned())
            } else {
                let braces = inner.replace("{{", "{").replace("}}", "}");
                if is_verbatim {
                    Some(braces.replace("\"\"", "\""))
                } else {
                    unescaped(&braces)
                }
            };
            let open = if is_raw { dollars } else { 1 };
            found.push(Found {
                at: start..end,
                piece: Piece::Literal {
                    kind: LiteralKind::Text,
                    value,
                    before: format!("{}\"", "{".repeat(open)),
                    after: format!("\"{}", "}".repeat(open)),
                    names: around.clone(),
                },
            });
        } else if child.kind() == "interpolation" {
            let clause = (0..child.child_count())
                .filter_map(|i| child.child(i))
                .find(|c| c.kind() == "interpolation_format_clause");
            if let Some(clause) = clause
                && !plain_format(text.get(clause.byte_range())?)
            {
                found.push(Found {
                    at: clause.byte_range(),
                    piece: Piece::Literal {
                        kind: LiteralKind::Text,
                        value: None,
                        before: ":".into(),
                        after: String::new(),
                        names: around.clone(),
                    },
                });
            }
        }
        i += 1;
    }
    Some(())
}

/// `:N2`, `:yyyy-MM-dd`, `:0.00`: a format, not a text.
fn plain_format(clause: &str) -> bool {
    let format = clause.strip_prefix(':').unwrap_or(clause);
    let standard = format.len() <= 3
        && format.starts_with(|c: char| c.is_ascii_alphabetic())
        && format.chars().skip(1).all(|c| c.is_ascii_digit());
    standard
        || (format.len() <= 24
            && format
                .chars()
                .all(|c| "0#.,;%-/: yMdHhmsfFtzKT".contains(c)))
}

/// In front of a name that is only the kind given to a setting.
const KIND: char = '\u{1}';

/// All names, and those that are a kind and nowhere a name of their own.
fn told_apart(marked: Vec<String>) -> (Vec<String>, Vec<String>) {
    let own: BTreeSet<&str> = marked
        .iter()
        .map(String::as_str)
        .filter(|n| !n.starts_with(KIND))
        .collect();
    let kinds: Vec<String> = marked
        .iter()
        .filter_map(|n| n.strip_prefix(KIND))
        .filter(|n| !own.contains(n))
        .map(str::to_owned)
        .collect();
    let names = own.iter().map(|n| (*n).to_owned()).chain(kinds.clone());
    (names.collect(), kinds)
}

/// Whether `node` is `name = SomeTypes.Member`: the member says what kind the
/// setting is. It does not name a text that stands beside the setting.
fn gives_a_kind(text: &str, node: Node<'_>) -> Option<usize> {
    if node.kind() != "assignment_expression" {
        return None;
    }
    let right = node.child_by_field_name("right")?;
    if right.kind() != "member_access_expression" {
        return None;
    }
    let of = text.get(right.child_by_field_name("expression")?.byte_range())?;
    (of.ends_with("Type") || of.ends_with("Types")).then(|| right.id())
}

/// The names around a literal that say it is a secret: those of its statement
/// or declaration, and of the members it stands in.
#[derive(Default)]
struct Names<'t> {
    /// The secret names at and below each node read so far.
    seen: HashMap<usize, Rc<BTreeSet<String>>>,
    /// The node each node is in, as far as the walk has been.
    parents: HashMap<usize, Node<'t>>,
    /// What stands above each node, so that no level is climbed twice:
    /// `Node::parent` starts from the root, and a long chain is deep.
    above: HashMap<usize, Above<'t>>,
}

#[derive(Default, Clone)]
struct Above<'t> {
    /// The secret names of the declarations around.
    declared: Rc<BTreeSet<String>>,
    /// The nearest statement, declaration or attribute around.
    statement: Option<Node<'t>>,
}

impl<'t> Names<'t> {
    fn above(&mut self, text: &str, node: Node<'t>) -> Above<'t> {
        let mut path = Vec::new();
        let mut at = node;
        let mut found = loop {
            if let Some(known) = self.above.get(&at.id()) {
                break known.clone();
            }
            let parent = self.parents.get(&at.id()).copied();
            match parent.or_else(|| at.parent()) {
                Some(parent) => {
                    path.push((at, parent));
                    at = parent;
                }
                None => break Above::default(),
            }
        };
        for (child, parent) in path.into_iter().rev() {
            let kind = parent.kind();
            if let Some(name) = parent.child_by_field_name("name")
                && kind.ends_with("_declaration")
                && let Some(name) = text.get(name.byte_range())
                && names_secret(&[name.to_owned()])
                && !found.declared.contains(name)
            {
                Rc::make_mut(&mut found.declared).insert(name.to_owned());
            }
            if kind.ends_with("_statement") || kind.ends_with("_declaration") || kind == "attribute"
            {
                found.statement = Some(parent);
            }
            self.above.insert(child.id(), found.clone());
        }
        found
    }

    fn around(&mut self, text: &str, node: Node<'t>) -> Vec<String> {
        let above = self.above(text, node);
        let mut all = BTreeSet::clone(&above.declared);
        if let Some(statement) = above.statement {
            all.extend(secrets(text, statement, &mut self.seen).iter().cloned());
        }
        all.into_iter().collect()
    }
}

/// The secret names in `node` and below. Every node passed is remembered, so a
/// statement inside another is read once.
fn secrets(
    text: &str,
    node: Node<'_>,
    seen: &mut HashMap<usize, Rc<BTreeSet<String>>>,
) -> Rc<BTreeSet<String>> {
    // Each node twice: first for its children, then to put them together.
    let mut work = vec![(node, false)];
    while let Some((node, read)) = work.pop() {
        if seen.contains_key(&node.id()) {
            continue;
        }
        if !read {
            work.push((node, true));
            work.extend(node.children(&mut node.walk()).map(|c| (c, false)));
            continue;
        }
        let mut all: Rc<BTreeSet<String>> = Rc::default();
        if node.kind() == "identifier"
            && let Some(name) = text.get(node.byte_range())
            && names_secret(&[name.to_owned()])
        {
            Rc::make_mut(&mut all).insert(name.to_owned());
        }
        let kind = gives_a_kind(text, node);
        for child in node.children(&mut node.walk()) {
            let Some(found) = seen.get(&child.id()).filter(|f| !f.is_empty()) else {
                continue;
            };
            if kind == Some(child.id()) {
                let marked = found
                    .iter()
                    .map(|n| format!("{KIND}{}", n.trim_start_matches(KIND)));
                Rc::make_mut(&mut all).extend(marked);
                continue;
            }
            if all.is_empty() {
                all = Rc::clone(found);
            } else if !found.is_subset(&all) {
                Rc::make_mut(&mut all).extend(found.iter().cloned());
            }
        }
        seen.insert(node.id(), all);
    }
    seen.get(&node.id()).cloned().unwrap_or_default()
}

/// The escapes of a C# `"..."` or `'...'`, decoded.
fn unescaped(inner: &str) -> Option<String> {
    let mut units: Vec<u16> = Vec::new();
    let mut chars = inner.chars().peekable();
    let mut out = String::new();
    // `\u` can give the two halves of one character.
    let flush = |units: &mut Vec<u16>, out: &mut String| {
        let text = String::from_utf16(units).ok()?;
        out.push_str(&text);
        units.clear();
        Some(())
    };
    while let Some(c) = chars.next() {
        if c != '\\' {
            flush(&mut units, &mut out)?;
            out.push(c);
            continue;
        }
        let escape = chars.next()?;
        let mut hex = |least: usize, most: usize| {
            let mut digits = String::new();
            while digits.len() < most
                && let Some(c) = chars.next_if(char::is_ascii_hexdigit)
            {
                digits.push(c);
            }
            (digits.len() >= least).then(|| u32::from_str_radix(&digits, 16).ok())?
        };
        let code = match escape {
            '\'' | '"' | '\\' => u32::from(escape),
            '0' => 0,
            'a' => 7,
            'b' => 8,
            'e' => 27,
            'f' => 12,
            'n' => 10,
            'r' => 13,
            't' => 9,
            'v' => 11,
            'x' => hex(1, 4)?,
            'u' => hex(4, 4)?,
            'U' => hex(8, 8)?,
            _ => return None,
        };
        match u16::try_from(code) {
            Ok(unit) => units.push(unit),
            Err(_) => {
                flush(&mut units, &mut out)?;
                out.push(char::from_u32(code)?);
            }
        }
    }
    flush(&mut units, &mut out)?;
    Some(out)
}

/// `"..."`, and `"..."u8`.
fn plain(written: &str) -> Option<String> {
    let written = written
        .strip_suffix("u8")
        .or_else(|| written.strip_suffix("U8"))
        .unwrap_or(written);
    unescaped(written.strip_prefix('"')?.strip_suffix('"')?)
}

/// `@"..."`, where only `""` is not itself.
fn verbatim(written: &str) -> Option<String> {
    let written = written
        .strip_suffix("u8")
        .or_else(|| written.strip_suffix("U8"))
        .unwrap_or(written);
    let inner = written.strip_prefix("@\"")?.strip_suffix('"')?;
    Some(inner.replace("\"\"", "\""))
}

/// `"""..."""`: over lines, the line breaks at both ends and the indentation of
/// the closing quotes are not part of the text.
fn raw(written: &str) -> Option<String> {
    let written = written
        .strip_suffix("u8")
        .or_else(|| written.strip_suffix("U8"))
        .unwrap_or(written);
    let quotes = written.bytes().take_while(|b| *b == b'"').count();
    let inner = written.get(quotes..written.len().checked_sub(quotes)?)?;
    if !inner.contains('\n') {
        return Some(inner.to_owned());
    }
    let (first, rest) = inner.split_once('\n')?;
    let (body, indent) = rest.rsplit_once('\n').unwrap_or(("", rest));
    if !first.trim().is_empty() || !indent.trim().is_empty() {
        return None;
    }
    let body = body.strip_suffix('\r').unwrap_or(body);
    let lines: Option<Vec<&str>> = body
        .split('\n')
        .map(|line| {
            line.strip_prefix(indent).or_else(|| {
                let end = if line.ends_with('\r') { "\r" } else { "" };
                line.trim().is_empty().then_some(end)
            })
        })
        .collect();
    Some(lines?.join("\n"))
}

fn character(written: &str) -> Option<String> {
    let value = unescaped(written.strip_prefix('\'')?.strip_suffix('\'')?)?;
    (value.chars().count() == 1).then_some(value)
}

/// The number as Rust writes it.
fn number(written: &str) -> Option<String> {
    let plain = written.replace('_', "");
    let lower = plain.to_ascii_lowercase();
    if lower.starts_with("0x") || lower.starts_with("0b") {
        let digits = lower.trim_end_matches(['u', 'l']);
        return (digits.len() > 2 && digits[2..].bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| digits.to_owned());
    }
    let digits = lower.trim_end_matches(['u', 'l', 'f', 'd', 'm']);
    let real = lower[digits.len()..].contains(['f', 'd', 'm']);
    let mut digits = digits.to_owned();
    if digits.starts_with('.') {
        digits.insert(0, '0');
    }
    if !digits
        .bytes()
        .all(|b| b.is_ascii_digit() || b"e.+-".contains(&b))
    {
        return None;
    }
    if real && !digits.contains(['.', 'e']) {
        digits.push_str(".0");
    }
    digits
        .starts_with(|c: char| c.is_ascii_digit())
        .then_some(digits)
}

#[cfg(test)]
mod tests;
