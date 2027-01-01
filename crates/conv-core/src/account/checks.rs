//! A weaker or different check of the same value: what the source tests, and
//! whether the body tests the same. Each kind is read from the text alone, and
//! nothing is said where the text can be read in two ways.
//!
//! Not read: a dropped `!`, `==` against `!=`, a bound against a name, "take
//! one of them" where the source takes the first, integer against floating
//! division, and how two texts are compared.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Token, behind, mark, word};

/// `x < n`, `x <= n`, `x > n`, `x >= n`, with the number on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Below,
    AtMost,
    Above,
    AtLeast,
}

impl Order {
    fn of(less: bool, equal: bool) -> Self {
        match (less, equal) {
            (true, false) => Self::Below,
            (true, true) => Self::AtMost,
            (false, false) => Self::Above,
            (false, true) => Self::AtLeast,
        }
    }

    /// Whether the number belongs to the lower side of the split. `< n` and
    /// `>= n` split below it, `<= n` and `> n` above it.
    fn keeps_below(self) -> bool {
        matches!(self, Self::AtMost | Self::Above)
    }

    fn pair(lower: bool) -> &'static str {
        if lower { "`<=` or `>`" } else { "`<` or `>=`" }
    }
}

/// The checks a converter found in the source of one function.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checks {
    /// Tests for "missing, empty or only white space".
    pub blank: u32,
    /// Tests for "missing or empty".
    pub empty: u32,
    /// Tests for "missing".
    pub null: u32,
    /// Other things that look at whether there is anything: a count, a
    /// comparison with `""`, taking one element.
    pub size: u32,
    /// Order comparisons with a whole number.
    pub bounds: BTreeSet<(i64, Order)>,
    /// "Is there one" and "are they all".
    pub any: u32,
    pub all: u32,
    /// Looks for a given element: it may be written as "is there one".
    pub contains: bool,
    pub and: bool,
    pub or: bool,
    /// Something a body may turn round without a sign of it: a `!` or `!=`,
    /// a test of a truth value or pattern, an order comparison with a name.
    pub turned: bool,
    /// Takes the only one and fails on a second, and nowhere the first one.
    pub single: bool,
}

/// Messages for the ways the body differs.
pub(super) fn compare(source: &Checks, tokens: &[Token]) -> Vec<String> {
    let mut found = Vec::new();
    found.extend(emptiness(source, tokens));
    found.extend(bounds(source, tokens));
    found.extend(quantifiers(source, tokens));
    found.extend(connectives(source, tokens));
    found.extend(single(source, tokens));
    found
}

fn text(tokens: &[Token], i: usize) -> Option<&str> {
    match tokens.get(i) {
        Some(Token::Text(t)) => Some(t),
        _ => None,
    }
}

/// `name(` after a `.`.
fn method(tokens: &[Token], i: usize, names: &[&str]) -> bool {
    i > 0
        && mark(tokens, i - 1, '.')
        && mark(tokens, i + 1, '(')
        && names.contains(&word(tokens, i))
}

fn has_method(tokens: &[Token], names: &[&str]) -> bool {
    (0..tokens.len()).any(|i| method(tokens, i, names))
}

// ---- missing, empty, blank ----

const TRIMS: [&str; 4] = ["trim", "trim_start", "trim_end", "split_whitespace"];

/// From the start of the statement of `at` to `at`.
fn statement(tokens: &[Token], at: usize) -> &[Token] {
    let start = (0..at)
        .rev()
        .find(|&i| matches!(tokens.get(i), Some(Token::Mark(';' | '{' | '}'))))
        .map_or(0, |i| i + 1);
    &tokens[start..at]
}

fn names_a_trim(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .any(|t| matches!(t, Token::Word(w) if TRIMS.contains(&w.as_str())))
}

/// Whether what the test at `at` looks at was trimmed. A closure's own name
/// says nothing, so there the statement is read.
fn trimmed(tokens: &[Token], at: usize) -> bool {
    if !mark(tokens, at.wrapping_sub(1), '.') {
        return names_a_trim(statement(tokens, at));
    }
    let names = behind(tokens, at);
    if names.iter().any(|n| TRIMS.contains(n)) {
        return true;
    }
    let closure = (0..at).any(|i| {
        mark(tokens, i, '|')
            && names.contains(word(tokens, i + 1))
            && (mark(tokens, i + 2, '|') || mark(tokens, i + 2, ':'))
    });
    closure && names_a_trim(statement(tokens, at))
}

/// Where the body looks at whether there is anything in a value, and whether
/// that value was trimmed first.
fn emptiness_tests(tokens: &[Token]) -> Vec<bool> {
    let mut found = Vec::new();
    for i in 0..tokens.len() {
        let at_end_of_call = mark(tokens, i + 1, '(') && mark(tokens, i + 2, ')');
        match word(tokens, i) {
            "is_empty" => found.push(trimmed(tokens, i)),
            // `len() == 0`, `len() > 0`, `len() >= 1`, `len() < 1`
            "len" | "count" if at_end_of_call => {
                let value = |at: usize| word(tokens, at);
                let zero_or_one = match tokens.get(i + 3) {
                    Some(Token::Mark('=' | '!')) => value(i + 5) == "0",
                    Some(Token::Mark('>')) if mark(tokens, i + 4, '=') => value(i + 5) == "1",
                    Some(Token::Mark('<')) if mark(tokens, i + 4, '=') => value(i + 5) == "0",
                    Some(Token::Mark('>')) => value(i + 4) == "0",
                    Some(Token::Mark('<')) => value(i + 4) == "1",
                    _ => false,
                };
                if zero_or_one {
                    found.push(trimmed(tokens, i));
                }
            }
            "is_none" | "is_some"
                if i >= 4
                    && mark(tokens, i - 1, '.')
                    && matches!(word(tokens, i - 4), "first" | "next" | "last") =>
            {
                found.push(trimmed(tokens, i));
            }
            // `String::new()`, in a comparison.
            "new"
                if word(tokens, i.wrapping_sub(3)) == "String"
                    && mark(tokens, i.wrapping_sub(5), '=') =>
            {
                found.push(names_a_trim(statement(tokens, i)));
            }
            _ => {}
        }
        // `== ""`, `"" ==`, and as a pattern: `"" =>`, `Some("") |`
        if text(tokens, i) == Some("") {
            let sign = |a: usize, b: usize| {
                (mark(tokens, a, '=') || mark(tokens, a, '!')) && mark(tokens, b, '=')
            };
            let compared = sign(i.wrapping_sub(2), i.wrapping_sub(1)) || sign(i + 1, i + 2);
            let after = i + 1 + usize::from(word(tokens, i.wrapping_sub(2)) == "Some");
            let pattern = mark(tokens, after, '|')
                || mark(tokens, after, '=') && mark(tokens, after + 1, '>');
            if compared || pattern {
                found.push(names_a_trim(statement(tokens, i)));
            }
        }
    }
    found
}

fn emptiness(source: &Checks, tokens: &[Token]) -> Option<String> {
    let tests = emptiness_tests(tokens);
    let by_character = (0..tokens.len())
        .filter(|&i| word(tokens, i) == "is_whitespace")
        .count();
    let trimmed = tests.iter().filter(|&&t| t).count() + by_character;
    let plain = tests.iter().filter(|&&t| !t).count();
    let blank = source.blank as usize;
    // Plain tests the source has of its own.
    let own = source.empty as usize + source.size as usize;
    if blank > 0 && (trimmed == 0 || (trimmed < blank && plain > own)) {
        return Some(
            "the source tests for null, empty or only white space and the code lets a text of \
             blanks pass: use `s.trim().is_empty()`"
                .into(),
        );
    }
    if source.empty > 0 && tests.is_empty() && trimmed == 0 {
        return Some(
            "the source tests for null or empty and the code does not test for empty: use \
             `s.is_empty()`"
                .into(),
        );
    }
    (source.null > 0 && blank == 0 && own == 0 && !tests.is_empty()).then(|| {
        "the source tests only for null and the code tests for an empty text or collection: a \
         missing value is `is_none()`"
            .into()
    })
}

// ---- order against a number ----

/// The whole number at `at`, with its sign, when nothing else is done to it.
fn number(tokens: &[Token], at: usize) -> Option<i64> {
    let (sign, at) = if mark(tokens, at, '-') {
        (-1, at + 1)
    } else {
        (1, at)
    };
    let written = word(tokens, at);
    let digits: String = written
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '_')
        .filter(|&c| c != '_')
        .collect();
    let rest = written.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
    const TYPES: [&str; 13] = [
        "", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    ];
    let more = matches!(
        tokens.get(at + 1),
        Some(Token::Mark('+' | '-' | '*' | '/' | '%' | '.' | '<' | '>'))
    );
    if !TYPES.contains(&rest) || more {
        return None;
    }
    digits.parse::<i64>().ok().map(|n| sign * n)
}

/// Every order comparison of the body with a whole number.
fn compared(tokens: &[Token]) -> BTreeSet<(i64, Order)> {
    let mut found = BTreeSet::new();
    for i in 0..tokens.len() {
        let less = mark(tokens, i, '<');
        if !less && !mark(tokens, i, '>') {
            continue;
        }
        // `->`, `=>`, `<<`, `>>`
        let joined = |at: usize| matches!(tokens.get(at), Some(Token::Mark('-' | '=' | '<' | '>')));
        if joined(i.wrapping_sub(1)) || mark(tokens, i + 1, '<') || mark(tokens, i + 1, '>') {
            continue;
        }
        let equal = mark(tokens, i + 1, '=');
        if let Some(n) = number(tokens, i + 1 + usize::from(equal)) {
            found.insert((n, Order::of(less, equal)));
        }
        // `n < x` is `x > n`.
        let left = i.checked_sub(1).filter(|&l| !word(tokens, l).is_empty());
        if let Some(left) = left {
            let start = left
                .checked_sub(1)
                .filter(|&m| mark(tokens, m, '-'))
                .unwrap_or(left);
            let alone = start.checked_sub(1).is_none_or(|b| {
                !matches!(
                    tokens.get(b),
                    Some(Token::Mark('+' | '-' | '*' | '/' | '%' | '.' | ':'))
                )
            });
            let written = word(tokens, left);
            let digits = written.split(['i', 'u']).next().unwrap_or("");
            if alone && let Ok(n) = digits.replace('_', "").parse::<i64>() {
                let n = if start < left { -n } else { n };
                found.insert((n, Order::of(!less, equal)));
            }
        }
    }
    found
}

fn bounds(source: &Checks, tokens: &[Token]) -> Vec<String> {
    let splits = |all: &BTreeSet<(i64, Order)>| -> BTreeSet<(i64, bool)> {
        all.iter().map(|&(n, o)| (n, o.keeps_below())).collect()
    };
    let (wanted, written) = (splits(&source.bounds), splits(&compared(tokens)));
    wanted
        .iter()
        .filter(|&&(n, lower)| {
            !written.contains(&(n, lower))
                && written.contains(&(n, !lower))
                && !wanted.contains(&(n, !lower))
        })
        .map(|&(n, lower)| {
            format!(
                "the source compares with {n} as {} and the code as {}: keep the bound",
                Order::pair(lower),
                Order::pair(!lower)
            )
        })
        .collect()
}

// ---- any and all, `&&` and `||` ----

/// A `!` or a `!=` that is not a macro, or a test of a truth value: the body
/// may say the same thing the other way round.
fn turns(tokens: &[Token]) -> bool {
    (0..tokens.len()).any(|i| {
        let not = mark(tokens, i, '!')
            && (i == 0 || word(tokens, i - 1).is_empty() || keyword(word(tokens, i - 1)));
        not || matches!(
            word(tokens, i),
            "is_none" | "is_some" | "is_ok" | "is_err" | "false" | "true"
        )
    })
}

fn keyword(name: &str) -> bool {
    matches!(name, "if" | "return" | "while" | "match" | "in" | "else")
}

fn quantifiers(source: &Checks, tokens: &[Token]) -> Option<String> {
    let asks = |name: &str| {
        (0..tokens.len())
            .filter(|&i| method(tokens, i, &[name]))
            // `all(char::is_whitespace)` is a blank test, not a question of
            // the source.
            .any(|i| word(tokens, i + 2) != "char")
    };
    let (any, all) = (asks("any"), asks("all"));
    if turns(tokens) {
        return None;
    }
    if source.any > 0 && source.all == 0 && !source.contains && all && !any {
        return Some(
            "the source asks whether any element matches and the code whether all do: use \
             `.any(..)`"
                .into(),
        );
    }
    (source.all > 0
        && source.any == 0
        && !source.contains
        && any
        && !all
        && !has_method(tokens, &["contains"]))
    .then(|| {
        "the source asks whether every element matches and the code whether one does: use \
         `.all(..)`"
            .into()
    })
}

/// `a && b`, `a || b`: not `&&x` and not the `||` of a closure.
fn joins(tokens: &[Token], sign: char) -> bool {
    (1..tokens.len()).any(|i| {
        let operand = match tokens.get(i - 1) {
            Some(Token::Word(w)) => !matches!(w.as_str(), "move" | "return" | "in" | "if" | "else"),
            Some(Token::Text(_) | Token::Mark(')' | ']' | '?')) => true,
            _ => false,
        };
        operand && mark(tokens, i, sign) && mark(tokens, i + 1, sign)
    })
}

fn connectives(source: &Checks, tokens: &[Token]) -> Option<String> {
    let (and, or) = (joins(tokens, '&'), joins(tokens, '|'));
    let (wanted, used) = match (source.and, source.or) {
        (true, false) if or && !and => ("&&", "||"),
        (false, true) if and && !or => ("||", "&&"),
        _ => return None,
    };
    // Turned round (`!(a && b)` is `!a || !b`), one becomes the other. So say
    // nothing where either side has something that can be turned.
    let turned = source.turned
        || turns(tokens)
        || has_method(tokens, &["contains", "contains_key"])
        || !emptiness_tests(tokens).is_empty()
        || !compared(tokens).is_subset(&source.bounds)
        // `x > 0` turned round can be `x == 0`.
        || !source.bounds.is_empty() && equals_a_number(tokens);
    (!turned).then(|| {
        format!(
            "the source joins its conditions with `{wanted}` and the code with `{used}`: use \
             `{wanted}`"
        )
    })
}

fn equals_a_number(tokens: &[Token]) -> bool {
    (0..tokens.len()).any(|i| {
        mark(tokens, i, '=') && mark(tokens, i + 1, '=') && number(tokens, i + 2).is_some()
    })
}

// ---- the only one ----

fn single(source: &Checks, tokens: &[Token]) -> Option<String> {
    let nexts = (0..tokens.len())
        .filter(|&i| method(tokens, i, &["next"]))
        .count();
    let takes = nexts == 1
        || has_method(
            tokens,
            &["find", "find_map", "first", "position", "next_back"],
        );
    let counts = nexts > 1 || has_method(tokens, &["count", "len", "take", "partition", "nth"]);
    (source.single && takes && !counts).then(|| {
        "the source takes the only match and fails on a second one, and the code takes the first: \
         refuse a second match"
            .into()
    })
}
