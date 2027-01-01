//! Source text for the screen, without what stands in quotes and comments, so
//! that a password written into code is not shown. Line numbers are kept.
//!
//! For C# the places come from a reading of its own (`lexical`) and from the
//! parser; where the two disagree, or one is not sure, no code is shown. Lines
//! inside `#if` are never shown.

use std::ops::Range;

use conv_backend::csharp::CSharp;
use conv_core::convert::Converter;
use conv_core::llm::names_secret;
use conv_core::model::{LiteralKind, SourceFile};

use lexical::Kind;

pub(crate) mod lexical;

pub struct Shown {
    pub text: String,
    /// What was hidden, to hide it on the Rust side too.
    pub values: Vec<String>,
}

/// Stands for a line that is left out.
pub const NOT_SHOWN: &str = "…";

fn newlines(text: &str) -> String {
    "\n".repeat(text.matches('\n').count())
}

/// `None`: the file is not read surely.
pub fn csharp(path: &str, code: &str) -> Option<Shown> {
    let (literals, whole) = CSharp.literals(&SourceFile::new(path, code));
    if !whole {
        return None;
    }
    let reading = lexical::read(code)?;
    let branch_of = |line: usize| reading.branches.iter().any(|b| b.contains(&line));
    let mut values = Vec::new();
    // What is cut out, and what stands there.
    let mut cuts: Vec<(Range<usize>, String)> = Vec::new();
    for (range, kind) in &reading.quoted {
        let written = code.get(range.clone())?;
        let with = match kind {
            Kind::LineComment | Kind::BlockComment => "",
            Kind::Char => "'…'",
            Kind::Text if written == "\"\"" => continue,
            Kind::Text => "\"…\"",
        };
        cuts.push((range.clone(), format!("{with}{}", newlines(written))));
    }
    for range in &reading.directives {
        cuts.push((range.clone(), String::new()));
    }
    for literal in literals {
        let quoted = reading
            .quoted
            .iter()
            .any(|(r, _)| r.start <= literal.start && literal.end <= r.end);
        match literal.kind {
            // The parser and this reading must agree on every text.
            LiteralKind::Text | LiteralKind::Char if !quoted => return None,
            LiteralKind::Number if !quoted && names_secret(&literal.names) => {
                cuts.push((literal.start..literal.end, "…".into()));
                values.extend(literal.value);
            }
            LiteralKind::Number => {}
            _ => values.extend(literal.value),
        }
    }
    cuts.sort_by_key(|(r, _)| r.start);
    let mut masked = String::with_capacity(code.len());
    let mut done = 0;
    for (range, with) in cuts {
        masked.push_str(code.get(done..range.start)?);
        masked.push_str(&with);
        done = range.end;
    }
    masked.push_str(code.get(done..)?);
    // Numbers of a branch may be secrets the parser did not name.
    for (line, written) in code.split('\n').enumerate() {
        if branch_of(line) {
            values.extend(
                written
                    .split(|c: char| !word(c))
                    .filter(|w| w.len() >= 4 && w.starts_with(|c: char| c.is_ascii_digit()))
                    .map(str::to_owned),
            );
        }
    }
    let lines: Vec<String> = masked
        .split('\n')
        .enumerate()
        .map(|(line, shown)| {
            let shown = shown.trim_end();
            let indent = &shown[..shown.len() - shown.trim_start().len()];
            if reading.branches.iter().any(|b| b.start == line) {
                format!("{indent}// lines inside #if are not shown")
            } else if branch_of(line) && !shown.is_empty() {
                format!("{indent}{NOT_SHOWN}")
            } else {
                shown.to_owned()
            }
        })
        .collect();
    Some(Shown {
        text: lines.join("\n"),
        values,
    })
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Rust code without any text, character or comment, and without the hidden
/// values of the C#. `None`: a text or comment has no end.
pub fn rust_code(code: &str, values: &[String]) -> Option<String> {
    let chars: Vec<char> = code.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let mut out = String::with_capacity(code.len());
    let mut i = 0;
    // Past the closing quote of a literal with `\` escapes.
    let closing = |mut i: usize, quote: char| {
        while i < chars.len() {
            match chars[i] {
                '\\' => i += 2,
                c if c == quote => return Some(i + 1),
                _ => i += 1,
            }
        }
        None
    };
    let lines = |from: usize, to: usize| {
        "\n".repeat(chars[from..to].iter().filter(|&&c| c == '\n').count())
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            let from = i;
            let mut depth = 0usize;
            loop {
                if i >= chars.len() {
                    return None;
                }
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
            out.push_str(&lines(from, i));
        } else if c == '"' {
            let end = closing(i + 1, '"')?;
            out.push_str("\"…\"");
            out.push_str(&lines(i, end));
            i = end;
        } else if c == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'') {
            i = closing(i + 1, '\'')?;
            out.push_str("'…'");
        } else if word(c) {
            let from = i;
            while word(at(i)) {
                i += 1;
            }
            let found: String = chars[from..i].iter().collect();
            let mut hashes = 0;
            while at(i + hashes) == '#' {
                hashes += 1;
            }
            if matches!(found.as_str(), "r" | "br" | "cr") && at(i + hashes) == '"' {
                let start = i + hashes + 1;
                let end = (start..chars.len())
                    .find(|&q| chars[q] == '"' && (1..=hashes).all(|h| at(q + h) == '#'))?;
                out.push_str(&found);
                out.push_str(&"#".repeat(hashes));
                out.push_str("\"…\"");
                out.push_str(&"#".repeat(hashes));
                out.push_str(&lines(i, end));
                i = end + 1 + hashes;
            } else if c.is_ascii_digit() && values.iter().any(|v| same_number(&found, v)) {
                out.push('…');
            } else {
                out.push_str(&found);
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    for value in values {
        if value.chars().count() >= 4 && value.chars().any(|c| c.is_ascii_digit() || c == '-') {
            out = out.replace(value.as_str(), "…");
        }
    }
    Some(out)
}

/// `987_654_321_i64` is `987654321`.
fn same_number(written: &str, value: &str) -> bool {
    let plain = written.replace('_', "");
    plain
        .strip_prefix(value)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['i', 'u', 'f']))
}

#[cfg(test)]
mod tests;
