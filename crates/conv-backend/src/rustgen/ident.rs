//! Source names as Rust identifiers. Rule book 2.1 and 2.2.

use proc_macro2::Ident;

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let",
    "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return",
    "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "use",
    "virtual", "where", "while", "yield",
];

/// A character an identifier may hold (`first`: may start with).
fn allowed(c: char, first: bool) -> bool {
    if c == '_' || c.is_ascii_alphabetic() || (!first && c.is_ascii_digit()) {
        return true;
    }
    if c.is_ascii() {
        return false;
    }
    let probe = if first {
        c.to_string()
    } else {
        format!("a{c}")
    };
    syn::parse_str::<Ident>(&probe).is_ok_and(|i| i == probe.as_str())
}

/// The Rust identifier for a source name: keywords become `r#name`, the four
/// that have no raw form get `_`, and characters Rust refuses become `_`.
/// Use it for every name taken from the source, parameters and locals included.
pub fn ident(name: &str) -> String {
    let name = name.strip_prefix('@').unwrap_or(name);
    let mut out: String = name
        .chars()
        .map(|c| if allowed(c, false) { c } else { '_' })
        .collect();
    if !out.chars().next().is_some_and(|c| allowed(c, true)) {
        out.insert(0, '_');
    }
    // `macro_rules` is what the safety check on the written code refuses.
    if matches!(
        out.as_str(),
        "self" | "Self" | "super" | "crate" | "_" | "macro_rules"
    ) {
        out.push('_');
    } else if KEYWORDS.contains(&out.as_str()) {
        out.insert_str(0, "r#");
    }
    out
}

/// The name without `r#`: what two identifiers are compared by.
pub(super) fn bare(ident: &str) -> &str {
    ident.strip_prefix("r#").unwrap_or(ident)
}

/// The attribute line above a function, field, module or static whose kept C#
/// name breaks a Rust naming lint.
pub fn allow_lint(name: &str) -> Option<&'static str> {
    let name = bare(name);
    let snake = !name.chars().any(char::is_uppercase) && !name.trim_matches('_').contains("__");
    (!snake).then_some("#[allow(non_snake_case, non_upper_case_globals)]\n")
}

/// The same for a struct, enum, trait or enum member.
pub fn allow_type_lint(name: &str) -> Option<&'static str> {
    let name = bare(name);
    let camel = name.starts_with(char::is_uppercase)
        && !name.contains('_')
        && name.chars().any(char::is_lowercase);
    (!camel).then_some("#[allow(non_camel_case_types, clippy::upper_case_acronyms)]\n")
}
