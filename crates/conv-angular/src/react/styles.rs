//! The styles of one component, kept to its own elements the way Angular does
//! it: `[_ngcontent-x]` on each selector, `:host` as `[_nghost-x]`.

use std::fs;

use conv_core::model::Project;
use oxc_ast::ast::Expression;

use super::classes::{self, Decorated};
use crate::source::{Sources, prop, text_of};

#[derive(Default)]
pub(crate) struct Sheet {
    pub scope: String,
    pub css: String,
    pub problems: Vec<String>,
}

/// `url` as written in the file `from`.
pub(crate) fn beside(from: &str, url: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in url.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub(crate) fn component(
    project: &Project,
    src: &Sources<'_>,
    d: &Decorated<'_>,
    scope: &str,
) -> Sheet {
    let mut sheet = Sheet {
        scope: scope.to_owned(),
        ..Default::default()
    };
    let Some(meta) = d.meta else { return sheet };
    let listed = |name: &str| -> Vec<Option<String>> {
        match prop(meta, name) {
            Some(Expression::ArrayExpression(a)) => a
                .elements
                .iter()
                .map(|e| e.as_expression().and_then(text_of))
                .collect(),
            Some(e) => vec![text_of(e)],
            None => Vec::new(),
        }
    };
    let mut texts = listed("styles");
    for url in listed("styleUrls").into_iter().chain(listed("styleUrl")) {
        let Some(url) = url else {
            texts.push(None);
            continue;
        };
        let path = beside(src.files[d.file].path, &url);
        if !url.ends_with(".css") {
            sheet
                .problems
                .push(format!("{url}: only plain CSS is converted"));
            continue;
        }
        match super::plain_file(&project.root, &path).and_then(|p| fs::read_to_string(p).ok()) {
            Some(text) => texts.push(Some(text)),
            None => sheet.problems.push(format!("{url} could not be read")),
        }
    }
    let none = matches!(prop(meta, "encapsulation"), Some(Expression::StaticMemberExpression(m)) if m.property.name == "None");
    for text in texts {
        let Some(text) = text else {
            sheet
                .problems
                .push("a style that is not written as plain text".into());
            continue;
        };
        let (text, _) = classes::redact_text(&text);
        if none {
            sheet.css.push_str(&text);
        } else if text.contains(":host-context") {
            sheet.problems.push("a style with :host-context".into());
        } else {
            sheet.css.push_str(&scoped(&text, scope));
        }
    }
    sheet
}

fn without_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// Splits at `by` outside brackets and quotes.
fn split(text: &str, by: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut parts, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None, 0);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, c) if depth == 0 && by(c) => {
                parts.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn selector(one: &str, scope: &str) -> String {
    let mut out = Vec::new();
    let mut deep = false;
    for word in split(one.trim(), char::is_whitespace) {
        if word.is_empty() {
            continue;
        }
        if word == "::ng-deep" {
            deep = true;
        } else if deep || matches!(word, ">" | "+" | "~") {
            out.push(word.to_owned());
        } else if let Some(rest) = word.strip_prefix(":host") {
            let (inside, after) = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
                Some(found) => found,
                None => ("", rest),
            };
            out.push(format!("{inside}[_nghost-{scope}]{after}"));
        } else {
            // Before the first pseudo part of the compound.
            let at = split(word, |c| c == ':')[0].len();
            out.push(format!(
                "{}[_ngcontent-{scope}]{}",
                &word[..at],
                &word[at..]
            ));
        }
    }
    out.join(" ")
}

pub(crate) fn scoped(css: &str, scope: &str) -> String {
    let css = without_comments(css);
    let mut out = String::new();
    let mut rest = css.as_str();
    while let Some(open) = rest.find(['{', ';']) {
        if rest.as_bytes()[open] == b';' {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        }
        let head = rest[..open].trim();
        let mut depth = 0;
        let close = rest[open..]
            .char_indices()
            .find(|(_, c)| {
                depth += match c {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                depth == 0
            })
            .map_or(rest.len(), |(i, _)| open + i);
        let body = rest.get(open + 1..close).unwrap_or_default();
        if head.starts_with("@media") || head.starts_with("@supports") {
            out.push_str(&format!("{head} {{\n{}}}\n", scoped(body, scope)));
        } else if head.starts_with('@') {
            out.push_str(&format!("{head} {{{body}}}\n"));
        } else {
            let selectors: Vec<String> = split(head, |c| c == ',')
                .into_iter()
                .map(|s| selector(s, scope))
                .collect();
            out.push_str(&format!("{} {{{body}}}\n", selectors.join(", ")));
        }
        rest = rest.get(close + 1..).unwrap_or_default();
    }
    out
}
