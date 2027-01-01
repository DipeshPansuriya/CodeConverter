//! The literals of a function are swapped for placeholders before a prompt is
//! built, sent or saved, and put back into the reply.
//!
//! The rule: every string literal is hidden, and every number whose statement
//! names a secret. Shown are only a character literal, a text of at most three
//! characters without a letter or digit, and a date or time pattern such as
//! `yyyy-MM-dd`, and none of these where the statement names a secret. Comments
//! are not in the source of a hole at all.
//!
//! The price: the model does not see what a text says (SQL, a route, a message),
//! only where it is used.

use crate::model::{Diagnostic, Hole, Literal, LiteralKind, LlmReply};

/// Start of every placeholder. Code that still holds it is never accepted.
pub const PLACEHOLDER: &str = "__SECRET_";

/// Words of a name that mean a secret, as whole words.
const WORDS: &[&str] = &[
    "pass", "passcode", "pin", "otp", "salt", "cvv", "secret", "secrets", "token", "key", "apikey",
];

/// And those that count wherever they stand in a name.
const NAMED: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "secret",
    "apikey",
    "api_key",
    "connectionstring",
    "credential",
    "privatekey",
    "signingkey",
    "symmetricsecuritykey",
];

/// The words of `camelCase`, `PascalCase` and `snake_case` names.
pub(crate) fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut lower = false;
    for c in name.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && lower) {
            words.push(String::new());
        }
        lower = c.is_lowercase();
        if c.is_alphabetic()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    words
}

/// Whether one of the names says that what stands by it is a secret.
pub fn names_secret(names: &[String]) -> bool {
    names.iter().any(|name| {
        let lower = name.to_lowercase();
        NAMED.iter().any(|part| lower.contains(part))
            || words(name).iter().any(|w| WORDS.contains(&w.as_str()))
    })
}

/// A separator such as `", "`, or a date or time pattern.
fn harmless(value: &str) -> bool {
    let separator = value.chars().count() <= 3 && !value.chars().any(char::is_alphanumeric);
    let date = value.chars().count() <= 24
        && value.chars().all(|c| "yMdHhmsfFtzK-/:. ,T'".contains(c))
        && ["yy", "MM", "dd", "HH", "hh", "mm", "ss"]
            .iter()
            .any(|p| value.contains(p));
    separator || date
}

fn shown(literal: &Literal) -> bool {
    !names_secret(&literal.names)
        && match literal.kind {
            LiteralKind::Number | LiteralKind::Char => true,
            LiteralKind::Text => literal.value.as_deref().is_some_and(harmless),
        }
}

/// Whether a literal is kept from a model, and so from every message.
pub fn is_hidden(literal: &Literal) -> bool {
    !shown(literal)
}

/// Whether a literal is a secret by its name or by its shape. A long text of
/// words and dots, a type name say, is not one.
pub fn is_secret(literal: &Literal) -> bool {
    let Some(value) = &literal.value else {
        return false;
    };
    let told = |value: &str| {
        value
            .chars()
            .any(|c| c.is_ascii_digit() || "=@-".contains(c))
    };
    match literal.kind {
        LiteralKind::Number => names_secret(&literal.names),
        LiteralKind::Char => false,
        LiteralKind::Text => {
            !harmless(value) && (names_secret(&literal.names) || looks_secret(value) && told(value))
        }
    }
}

/// Every quoted text of `text` that is not harmless or a placeholder becomes
/// `"..."`, one without an end up to the end of its line. For messages that
/// quote code: it errs on the side of hiding.
pub fn hide_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c != '"' {
            continue;
        }
        let mut inner = String::new();
        let mut closed = false;
        while let Some(&next) = chars.peek() {
            if next == '\n' {
                break;
            }
            chars.next();
            if next == '"' {
                closed = true;
                break;
            }
            inner.push(next);
            if next == '\\'
                && let Some(escaped) = chars.next()
            {
                inner.push(escaped);
            }
        }
        if harmless(&inner) || placeholder_number(&inner).is_some() {
            out.push_str(&inner);
        } else {
            out.push_str("...");
        }
        if closed {
            out.push('"');
        }
    }
    out
}

/// `n` of a text that is exactly `__SECRET_n__`.
fn placeholder_number(text: &str) -> Option<usize> {
    let digits = text.strip_prefix(PLACEHOLDER)?.strip_suffix("__")?;
    let plain = digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
    plain.then(|| digits.parse().ok()).flatten()
}

fn placeholder(index: usize) -> String {
    format!("{PLACEHOLDER}{}__", index + 1)
}

/// Whether `text` holds any placeholder, however it is written.
pub fn holds_placeholder(text: &str) -> bool {
    text.to_ascii_uppercase().contains(PLACEHOLDER)
}

/// Replaces `word` where no letter, digit or `_` touches it.
pub(crate) fn replace_word(text: &str, word: &str, with: &str) -> String {
    let joined = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, found) in text.match_indices(word) {
        if joined(text[..at].chars().next_back()) || joined(text[at + found.len()..].chars().next())
        {
            continue;
        }
        out.push_str(&text[from..at]);
        out.push_str(with);
        from = at + found.len();
    }
    out.push_str(&text[from..]);
    out
}

/// The logging macros, where any string may be the format string.
const LOGS: &[&str] = &["trace", "debug", "info", "warn", "error", "event"];

#[derive(Clone, Copy, PartialEq)]
enum Macro {
    No,
    /// Its first string may be a format string.
    First,
    Log,
}

#[derive(Debug)]
struct Hidden {
    kind: LiteralKind,
    value: Option<String>,
}

/// The values taken out of one hole.
#[derive(Debug, Default)]
pub(super) struct Masked {
    /// `__SECRET_1__` is the first.
    hidden: Vec<Hidden>,
    /// The source as the model sees it.
    source: String,
    /// Other ways a hidden value can be written, longest first.
    forms: Vec<(String, usize)>,
    /// Values that look or are named secret: hidden wherever they stand.
    bare: Vec<(String, usize)>,
}

impl Masked {
    /// `None` if the hole does not say where its literals are.
    pub(super) fn of(hole: &Hole) -> Option<Self> {
        let source = &hole.source;
        let mut literals: Vec<&Literal> = hole.literals.as_ref()?.iter().collect();
        literals.sort_by_key(|l| l.start);
        let mut masked = Self::default();
        let mut done = 0;
        for literal in literals {
            let between = source.get(done..literal.start)?;
            let written = source.get(literal.start..literal.end)?;
            masked.source.push_str(between);
            done = literal.end;
            if shown(literal) {
                masked.source.push_str(written);
                continue;
            }
            let index = masked.index(literal);
            masked.source.push_str(&literal.before);
            masked.source.push_str(&placeholder(index));
            masked.source.push_str(&literal.after);
            masked.remember(literal, written, index);
        }
        masked.source.push_str(source.get(done..)?);
        let longest = |list: &mut Vec<(String, usize)>| {
            list.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        };
        longest(&mut masked.forms);
        longest(&mut masked.bare);
        Some(masked)
    }

    /// The same value of the same kind keeps its placeholder.
    fn index(&mut self, literal: &Literal) -> usize {
        let same = |h: &Hidden| {
            literal.value.is_some() && h.kind == literal.kind && h.value == literal.value
        };
        if let Some(index) = self.hidden.iter().position(same) {
            return index;
        }
        self.hidden.push(Hidden {
            kind: literal.kind,
            value: literal.value.clone(),
        });
        self.hidden.len() - 1
    }

    fn remember(&mut self, literal: &Literal, written: &str, index: usize) {
        if literal.kind == LiteralKind::Number {
            return;
        }
        // A whole literal carries its quotes; a part of one is bare text.
        if written.contains(['"', '\'']) {
            self.forms.push((written.to_owned(), index));
        }
        let Some(value) = &literal.value else { return };
        self.forms.push((format!("{value:?}"), index));
        if value.chars().count() >= 4 && (names_secret(&literal.names) || looks_secret(value)) {
            self.bare.push((value.clone(), index));
        }
    }

    fn hide(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (form, index) in &self.forms {
            text = text.replace(form.as_str(), &format!("\"{}\"", placeholder(*index)));
        }
        for (value, index) in &self.bare {
            text = text.replace(value.as_str(), &placeholder(*index));
        }
        text
    }

    /// What goes into the prompt.
    pub(super) fn hole(&self, hole: &Hole) -> Hole {
        let mut hole = hole.clone();
        hole.source.clone_from(&self.source);
        hole.signature = self.hide(&hole.signature);
        hole.context = hole.context.iter().map(|c| self.hide(c)).collect();
        hole.literals = None;
        hole.facts = Default::default();
        hole
    }

    pub(super) fn errors(&self, errors: &[Diagnostic]) -> Vec<Diagnostic> {
        errors
            .iter()
            .map(|e| {
                let mut e = e.clone();
                let mut message = hide_quoted(&self.hide(&e.message));
                for (i, hidden) in self.hidden.iter().enumerate() {
                    if let (LiteralKind::Number, Some(number)) = (hidden.kind, &hidden.value) {
                        message = replace_word(&message, number, &placeholder(i));
                    }
                }
                e.message = message;
                e
            })
            .collect()
    }

    /// Only a placeholder that is a whole literal gets its value back, written
    /// anew as a Rust literal of the value, so a value never turns into code.
    /// `Err` says what to write instead; a reply with any other placeholder is
    /// never used.
    pub(super) fn restore(&self, reply: &LlmReply) -> Result<LlmReply, String> {
        let code = &reply.code;
        let mut out = String::with_capacity(code.len());
        let mut copied = 0;
        // One entry per open bracket: whether the next string in it may be a
        // format string.
        let mut open: Vec<Macro> = Vec::new();
        let mut before = [' ', ' '];
        let mut last_word = "";
        for token in tokens(code) {
            let text = &code[token.start..token.end];
            let (number, quoted) = match token.kind {
                Kind::Mark(c) => {
                    match c {
                        '(' | '[' | '{' => {
                            open.push(if before[1] != '!' || !word_char(before[0]) {
                                Macro::No
                            } else if LOGS.contains(&last_word) {
                                Macro::Log
                            } else {
                                Macro::First
                            });
                        }
                        ')' | ']' | '}' => {
                            open.pop();
                        }
                        _ => {}
                    }
                    before = [before[1], c];
                    continue;
                }
                Kind::Word => {
                    last_word = text;
                    before = [before[1], text.chars().next_back().unwrap_or(' ')];
                    (placeholder_number(text), None)
                }
                Kind::Str => {
                    before = [before[1], '"'];
                    let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
                    (inner.and_then(placeholder_number), Some('"'))
                }
                Kind::Char => {
                    before = [before[1], '\''];
                    let inner = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\''));
                    (inner.and_then(placeholder_number), Some('\''))
                }
                // Comments are dropped before the code is written.
                Kind::Comment => continue,
            };
            let mut format = false;
            if quoted == Some('"')
                && let Some(top) = open.last_mut()
            {
                format = *top != Macro::No;
                if *top == Macro::First {
                    *top = Macro::No;
                }
            }
            let inside = || {
                format!(
                    "a {PLACEHOLDER}n__ stands inside other text: write each only as the whole \
                     string literal \"{PLACEHOLDER}n__\" (join with format!(\"{{}}{{}}\", a, b)), \
                     or bare if the source has it bare"
                )
            };
            let Some(number) = number else {
                if holds_placeholder(text) {
                    return Err(inside());
                }
                continue;
            };
            let mark = placeholder(number - 1);
            let Some(hidden) = self.hidden.get(number - 1) else {
                return Err(format!("{mark} is not in the source: do not write it"));
            };
            let Some(value) = &hidden.value else {
                return Err(format!("the text behind {mark} cannot be put back"));
            };
            let literal = match (hidden.kind, quoted) {
                (LiteralKind::Number, None) => value.clone(),
                (LiteralKind::Number, _) => {
                    return Err(format!("{mark} is a number: write it bare, without quotes"));
                }
                (LiteralKind::Char, Some('\'')) if value.chars().count() == 1 => {
                    value.chars().map(|c| format!("{c:?}")).collect::<String>()
                }
                (_, Some('"')) => {
                    if format && value.contains(['{', '}']) {
                        return Err(format!(
                            "{mark} cannot be a format string: write format!(\"{{}}\", \"{mark}\")"
                        ));
                    }
                    format!("{value:?}")
                }
                _ => return Err(inside()),
            };
            out.push_str(&code[copied..token.start]);
            out.push_str(&literal);
            copied = token.end;
        }
        out.push_str(&code[copied..]);
        Ok(LlmReply { code: out })
    }
}

/// Text that is secret whatever it is called.
fn looks_secret(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let carries = [
        "password=",
        "pwd=",
        "accountkey=",
        "sharedaccesskey=",
        "secret=",
        "-----begin",
    ];
    let url = lower.contains("://") && lower.contains('@');
    let opaque = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "+/=_-.".contains(c));
    let mixed =
        value.chars().any(|c| c.is_ascii_alphabetic()) && value.chars().any(|c| c.is_ascii_digit());
    url || carries.iter().any(|part| lower.contains(part))
        || (opaque && (value.len() >= 32 || (value.len() >= 16 && mixed)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Str,
    Char,
    Word,
    Comment,
    Mark(char),
}

struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The tokens of Rust code, as far as literals need: strings with their
/// prefixes, characters, words, comments and marks.
fn tokens(code: &str) -> Vec<Token> {
    let c: Vec<(usize, char)> = code.char_indices().collect();
    let at = |i: usize| c.get(i).map_or('\0', |p| p.1);
    let byte = |i: usize| c.get(i).map_or(code.len(), |p| p.0);
    // Past the closing quote of a literal with `\` escapes.
    let quoted = |mut i: usize, quote: char| {
        while i < c.len() && at(i) != quote {
            i += if at(i) == '\\' { 2 } else { 1 };
        }
        (i + 1).min(c.len())
    };
    let mut found = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        let first = at(i);
        let kind = if first.is_whitespace() {
            i += 1;
            continue;
        } else if first == '/' && at(i + 1) == '/' {
            while i < c.len() && at(i) != '\n' {
                i += 1;
            }
            Kind::Comment
        } else if first == '/' && at(i + 1) == '*' {
            let mut depth = 0usize;
            while i < c.len() {
                if at(i) == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if at(i) == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            Kind::Comment
        } else if first == '"' {
            i = quoted(i + 1, '"');
            Kind::Str
        } else if first == '\'' {
            // `'a'`, `'\n'` and a placeholder; anything else is a lifetime.
            let mut end = i + 1;
            while word_char(at(end)) {
                end += 1;
            }
            if at(i + 1) == '\\' {
                i = quoted(i + 1, '\'');
                Kind::Char
            } else if at(i + 2) == '\'' {
                i += 3;
                Kind::Char
            } else if at(end) == '\'' && end > i + 1 {
                i = end + 1;
                Kind::Char
            } else {
                i += 1;
                Kind::Mark('\'')
            }
        } else if word_char(first) {
            while word_char(at(i)) {
                i += 1;
            }
            let word = &code[byte(start)..byte(i)];
            let mut hashes = 0;
            while at(i + hashes) == '#' {
                hashes += 1;
            }
            if matches!(word, "r" | "br" | "cr") && at(i + hashes) == '"' {
                let close = format!("\"{}", "#".repeat(hashes));
                let from = byte(i + hashes + 1);
                let end = code[from..]
                    .find(&close)
                    .map_or(code.len(), |f| from + f + close.len());
                i = c.partition_point(|p| p.0 < end);
                Kind::Str
            } else if matches!(word, "b" | "c") && at(i) == '"' {
                i = quoted(i + 1, '"');
                Kind::Str
            } else {
                Kind::Word
            }
        } else {
            i += 1;
            Kind::Mark(first)
        };
        found.push(Token {
            kind,
            start: byte(start),
            end: byte(i),
        });
    }
    found
}

/// The strings of Rust code, without their quotes, each with its line; and the
/// code with strings and comments blanked, for what stands bare.
pub(crate) fn strings(code: &str) -> (Vec<(u32, &str)>, String) {
    let mut found = Vec::new();
    let mut bare = code.as_bytes().to_vec();
    let mut line = 1;
    let mut counted = 0;
    for token in tokens(code) {
        if !matches!(token.kind, Kind::Str | Kind::Comment) {
            continue;
        }
        for byte in &mut bare[token.start..token.end] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        if token.kind == Kind::Str {
            let newlines = code[counted..token.start].matches('\n').count();
            line += u32::try_from(newlines).unwrap_or(0);
            counted = token.start;
            let text = &code[token.start..token.end];
            let inner = text.find('"').zip(text.rfind('"'));
            if let Some((from, to)) = inner.filter(|(from, to)| from < to) {
                found.push((line, &text[from + 1..to]));
            }
        }
    }
    (found, String::from_utf8_lossy(&bare).into_owned())
}

#[cfg(test)]
mod tests;
