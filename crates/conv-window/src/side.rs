//! One function side by side: the C# as it is, the Rust as written, each
//! opened at the function and with its lines marked.

use std::ops::Range;
use std::path::Path;

use conv_backend::csharp::CSharp;
use conv_core::convert::Converter;
use conv_core::model::{NameEntry, NameMap, SourceFile};

use crate::hide;
use crate::logic::Left;

/// Lines shown before the function, and most lines shown.
const BEFORE: usize = 1;
const MOST: usize = 400;

pub struct Side {
    /// What has to be said about this side.
    pub note: Option<String>,
    /// No line: no code is shown.
    pub lines: Vec<String>,
    /// The number of the first line in the file; `None`: not numbered.
    pub first: Option<usize>,
    /// The lines of the function, as places in `lines`.
    pub mark: Range<usize>,
}

impl Side {
    fn only(note: String) -> Self {
        Self {
            note: Some(note),
            lines: Vec::new(),
            first: None,
            mark: 0..0,
        }
    }

    /// The part of `text` around the lines `from..to` (from 0).
    fn around(text: &str, from: usize, to: usize, note: Option<String>) -> Self {
        let all: Vec<&str> = text.lines().collect();
        let start = from.saturating_sub(BEFORE);
        let end = all.len().min(to + BEFORE).min(start + MOST);
        Self {
            note,
            lines: all[start.min(end)..end]
                .iter()
                .map(|l| (*l).to_owned())
                .collect(),
            first: Some(start + 1),
            mark: from - start..to.min(end).saturating_sub(start),
        }
    }
}

const IN_BRANCH: &str =
    "Lines inside #if are not shown. Open the file in your editor to read them.";

const UNSURE: &str =
    "This file could not be read surely, so none of its code is shown. Open it in your editor.";

/// The C# side, and what was hidden in it.
pub fn old(source: &Path, left: &Left) -> (Side, Vec<String>) {
    let Ok(text) = conv_core::fsio::read_text(&source.join(&left.source_path)) else {
        return (Side::only("This file cannot be read.".into()), Vec::new());
    };
    let Some(shown) = hide::csharp(&left.source_path, &text) else {
        return (Side::only(UNSURE.into()), Vec::new());
    };
    let index = CSharp.index(&SourceFile::new(left.source_path.as_str(), text));
    let span = index
        .value
        .symbols
        .iter()
        .find(|s| s.id.0 == left.symbol)
        .map(|s| s.span);
    let mut side = match span {
        Some(span) => {
            let from = (span.start_line as usize).saturating_sub(1);
            Side::around(&shown.text, from, span.end_line as usize, None)
        }
        None => Side::around(
            &shown.text,
            0,
            0,
            Some("I could not find the function; this is the start of its file.".into()),
        ),
    };
    let marked = side.lines.get(side.mark.clone()).unwrap_or_default();
    if marked.iter().any(|l| l.trim() == hide::NOT_SHOWN) {
        side.note = Some(IN_BRANCH.into());
    }
    (side, shown.values)
}

/// The Rust side.
pub fn new(out: &Path, left: &Left, values: &[String]) -> Side {
    let state = if left.written {
        format!("Written, please check. {}", left.what)
    } else {
        format!("Not written yet: {}. {}", left.title, left.what)
    };
    let Ok(text) = conv_core::fsio::read_text(&out.join(&left.output_path)) else {
        return Side::only(state);
    };
    let Some(shown) = hide::rust_code(&text, values) else {
        return Side::only(format!("{state} {UNSURE}"));
    };
    // Where only a comment stood, no empty line is left.
    let lines: Vec<&str> = shown
        .lines()
        .zip(text.lines())
        .filter(|(shown, was)| !shown.trim().is_empty() || was.trim().is_empty())
        .map(|(shown, _)| shown)
        .collect();
    let Some(mut found) = entry(out, left).and_then(|e| function(&lines, &e)) else {
        return Side::only(state);
    };
    let body = lines.get(found.clone()).unwrap_or_default();
    let stub = body
        .iter()
        .any(|l| l.contains("unimplemented!(") || l.contains("not_converted("));
    // A body can be there and still be counted as left: do not deny it.
    let state = if left.written || stub {
        state
    } else {
        format!(
            "Left for you: {}. There is code here, but it cannot be counted on.",
            left.title
        )
    };
    let mut lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    // The stub's comments are gone with all others: say it where the body is.
    if !left.written && stub {
        let at = (found.start + 1).min(found.end);
        lines.insert(at, format!("    // Not written yet: {}.", left.title));
        found.end += 1;
    }
    let mut side = Side::around(&lines.join("\n"), found.start, found.end, Some(state));
    // Lines were left out, so the numbers of the file would be wrong.
    side.first = None;
    side
}

fn entry(out: &Path, left: &Left) -> Option<NameEntry> {
    let text = conv_core::fsio::read_text(&out.join(".converter/name-map.json")).ok()?;
    let map: NameMap = serde_json::from_str(&text).ok()?;
    map.entries
        .into_iter()
        .find(|e| e.symbol.as_ref().is_some_and(|s| s.0 == left.symbol))
}

/// Whether `line` declares `name` after one of `keys`.
fn declares(line: &str, keys: &[&str], name: &str) -> bool {
    let words: Vec<&str> = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty() && *w != "r")
        .collect();
    let name = name.trim_start_matches("r#");
    words
        .iter()
        .position(|w| keys.contains(w))
        .is_some_and(|at| words[at + 1..].first() == Some(&name))
}

/// The lines of the function of `entry`; braces are exact here, as no text or
/// comment is left.
fn function(lines: &[&str], entry: &NameEntry) -> Option<Range<usize>> {
    let mut from = 0;
    for module in &entry.output_module {
        from += lines[from..]
            .iter()
            .position(|l| declares(l, &["mod", "impl", "struct"], module))
            .unwrap_or(0);
    }
    let start = from
        + lines[from..]
            .iter()
            .position(|l| declares(l, &["fn"], &entry.output_name))?;
    let mut depth = 0usize;
    let mut opened = false;
    for (at, line) in lines.iter().enumerate().skip(start) {
        for c in line.chars() {
            match c {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if (opened && depth == 0) || (!opened && line.trim_end().ends_with(';')) {
            return Some(start..at + 1);
        }
    }
    Some(start..lines.len())
}

#[cfg(test)]
mod tests;
