//! Statement accounting and the drift check (PLAN-V2 section 5, point 4).
//!
//! A converter says what each statement of a function shows ([`Need`]) and
//! what its source does ([`Facts`]). The body that comes back is compared with
//! that, by what can be read on both sides: calls, literals, returns, throws,
//! writes, loops and branches. The writer of the body is asked for nothing.
//! No source language is named here.
//!
//! **Accounted does not mean same behaviour.** It says that the signs of a
//! statement are in the body, read as text.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

mod checks;
pub use checks::{Checks, Order};

/// Problems listed per function; the rest is only counted.
const MAX_PROBLEMS: usize = 12;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Statement {
    /// Line in the source file.
    pub line: u32,
    /// The statement as written, on one line.
    pub text: String,
    /// What the body must show for this statement. Empty: nothing can be read.
    #[serde(default)]
    pub needs: Vec<Need>,
    /// Needs no code in the output, such as a log call.
    #[serde(default)]
    pub no_code: bool,
}

/// What can be read of a statement on both sides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    /// A call of a function of the project, by its output name.
    #[default]
    Call,
    /// A text literal.
    Literal,
    /// A number literal.
    Number,
    Return,
    Throw,
    /// A change to something that outlives the statement.
    Write,
    Loop,
    Branch,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Need {
    #[serde(default)]
    pub shows: Shows,
    /// For the message: what it is, without source text.
    pub what: String,
    /// The names or literals that stand for it. Empty for a shape.
    #[serde(default)]
    pub any_of: Vec<String>,
    /// Its absence means the statement is missing; otherwise the body may
    /// say it in another way.
    #[serde(default)]
    pub firm: bool,
}

/// Behaviour that a translation can add without anyone asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drift {
    CaseFold,
    NullDefault,
    Rounding,
    Trim,
    Sort,
    Dedup,
    SwallowedError,
    Cast,
    /// A way to fail that the source does not have.
    AddedError,
}

impl Drift {
    fn said(self) -> &'static str {
        match self {
            Self::CaseFold => "changes letter case",
            Self::NullDefault => "puts a default where a value is missing",
            Self::Rounding => "rounds",
            Self::Trim => "trims text",
            Self::Sort => "sorts",
            Self::Dedup => "removes duplicates",
            Self::SwallowedError => "swallows an error",
            Self::Cast => "casts with `as`",
            Self::AddedError => "can fail",
        }
    }
}

/// What a converter knows about the source of one function.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    /// Statement `n` is `statements[n - 1]`.
    #[serde(default)]
    pub statements: Vec<Statement>,
    /// How often the body may do each of these. Absent: never.
    #[serde(default)]
    pub allowed: BTreeMap<Drift, u32>,
    /// HTTP statuses the source states.
    #[serde(default)]
    pub statuses: BTreeSet<u16>,
    /// The source throws: what it throws may carry a status that is not
    /// written here.
    #[serde(default)]
    pub throws: bool,
    /// What the source tests, so that a weaker test is seen.
    #[serde(default)]
    pub checks: Checks,
    /// Whether the drift and status checks apply. False: nothing is known.
    #[serde(default)]
    pub known: bool,
}

/// Who wrote the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WrittenBy {
    /// Recorded while the body was written.
    Rules,
    /// Judged from the body.
    Model,
}

/// What a body was found to account for. Every statement is matched, missing
/// or one that cannot be told.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub by: WrittenBy,
    pub statements: u32,
    #[serde(default)]
    pub matched: u32,
    /// Statements that are not in the body, named; a long list is cut.
    #[serde(default)]
    pub missing: Vec<String>,
    /// Source lines of the statements of which nothing sure can be said.
    #[serde(default)]
    pub cannot_tell: Vec<u32>,
    /// Behaviour the source does not have.
    pub drift: Vec<String>,
    /// The drift check flagged the first reply and this body is from a retry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corrected: bool,
}

impl Account {
    /// Every statement is matched. One that cannot be told never counts.
    pub fn accounted(&self) -> bool {
        self.matched == self.statements
    }

    pub fn missing_count(&self) -> u32 {
        self.statements
            .saturating_sub(self.matched)
            .saturating_sub(count(self.cannot_tell.len()))
    }

    /// What is wrong with the body; "cannot tell" is not a fault of it.
    pub fn findings(&self) -> impl Iterator<Item = &String> {
        self.missing.iter().chain(&self.drift)
    }

    /// The account of a body written by rule: the source line of every
    /// statement, and whether text was made for it.
    pub fn of_rules(statements: &[(u32, bool)]) -> Self {
        let missing: Vec<String> = statements
            .iter()
            .enumerate()
            .filter(|(_, (_, placed))| !placed)
            .map(|(i, (line, _))| format!("{} has no line in the output", place(i + 1, *line)))
            .collect();
        Self {
            by: WrittenBy::Rules,
            statements: count(statements.len()),
            matched: count(statements.len() - missing.len()),
            missing: capped(missing),
            cannot_tell: Vec::new(),
            drift: Vec::new(),
            corrected: false,
        }
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Checks a body against the facts. `code` is untrusted.
pub fn check(facts: &Facts, code: &str) -> Account {
    let tokens = lex(code);
    let mut drift = Vec::new();
    if facts.known {
        drift = added(facts, &tokens);
        drift.extend(statuses(facts, &tokens));
        drift.extend(checks::compare(&facts.checks, &tokens));
    }
    let mut found = Account {
        by: WrittenBy::Model,
        statements: count(facts.statements.len()),
        matched: 0,
        missing: Vec::new(),
        cannot_tell: Vec::new(),
        drift,
        corrected: false,
    };
    let body = Body::of(code, &tokens);
    // How many statements have already taken one of each sign.
    let mut taken: BTreeMap<(Shows, &[String]), usize> = BTreeMap::new();
    for (i, statement) in facts.statements.iter().enumerate() {
        let mut absent = Vec::new();
        let mut unsure = statement.needs.is_empty();
        for need in &statement.needs {
            let there = body.times(need);
            let used = taken.entry((need.shows, &need.any_of)).or_default();
            if there == 0 && need.firm {
                absent.push(need.what.as_str());
            } else if *used >= there {
                unsure = true;
            } else {
                *used += 1;
            }
        }
        if statement.no_code {
            found.matched += 1;
        } else if !absent.is_empty() {
            found.missing.push(format!(
                "{}: {} is nowhere in the code",
                place(i + 1, statement.line),
                absent.join(" and ")
            ));
        } else if unsure {
            found.cannot_tell.push(statement.line);
        } else {
            found.matched += 1;
        }
    }
    found.missing = capped(found.missing);
    found
}

fn capped(mut problems: Vec<String>) -> Vec<String> {
    if problems.len() > MAX_PROBLEMS {
        let more = problems.len() - MAX_PROBLEMS;
        problems.truncate(MAX_PROBLEMS);
        problems.push(format!("and {more} more statement(s) missing"));
    }
    problems
}

fn place(number: usize, line: u32) -> String {
    format!("statement {number} (source line {line})")
}

/// Methods that go through a collection.
const ITERATES: [&str; 29] = [
    "iter",
    "into_iter",
    "iter_mut",
    "map",
    "filter",
    "filter_map",
    "flat_map",
    "fold",
    "try_fold",
    "sum",
    "product",
    "collect",
    "any",
    "all",
    "find",
    "find_map",
    "position",
    "for_each",
    "retain",
    "keys",
    "values",
    "chars",
    "count",
    "extend",
    "max_by_key",
    "min_by_key",
    "reduce",
    "drain",
    "contains",
];
/// Methods that choose by a condition.
const CHOOSES: [&str; 17] = [
    "ok_or",
    "ok_or_else",
    "filter",
    "then",
    "then_some",
    "map_or",
    "map_or_else",
    "and_then",
    "unwrap_or",
    "unwrap_or_else",
    "unwrap_or_default",
    "is_some_and",
    "retain",
    "find",
    "position",
    "any",
    "all",
];
/// Methods that change what they are called on.
const CHANGES: [&str; 20] = [
    "push",
    "push_str",
    "push_back",
    "push_front",
    "insert",
    "remove",
    "remove_entry",
    "retain",
    "retain_mut",
    "clear",
    "extend",
    "drain",
    "pop",
    "truncate",
    "append",
    "swap_remove",
    "split_off",
    "entry",
    "iter_mut",
    "get_mut",
];

/// The signs of the written code.
struct Body<'t> {
    tokens: &'t [Token],
    returns: usize,
    raises: usize,
    writes: usize,
    loops: usize,
    branches: usize,
}

impl<'t> Body<'t> {
    fn of(code: &str, tokens: &'t [Token]) -> Self {
        let named = |names: &[&str], i: usize| {
            i > 0 && mark(tokens, i - 1, '.') && names.contains(&word(tokens, i))
        };
        let every = 0..tokens.len();
        let is = |wanted: &[&str]| {
            every
                .clone()
                .filter(|&i| wanted.contains(&word(tokens, i)))
                .count()
        };
        let methods = |names: &[&str]| every.clone().filter(|&i| named(names, i)).count();
        // A body that does not end with `;` gives its last value back.
        let tail = !code.trim_end().is_empty() && !code.trim_end().ends_with(';');
        let constructed = raises(tokens).len();
        let chosen = is(&["if", "match"]) + methods(&CHOOSES);
        Self {
            tokens,
            returns: is(&["return"]) + usize::from(tail),
            raises: if constructed > 0 {
                constructed
            } else {
                usize::from(is(&["AppError"]) > 0) + methods(&["map_err"])
            },
            writes: every.clone().filter(|&i| assigns(tokens, i)).count() + methods(&CHANGES),
            loops: is(&["for", "while", "loop"]) + methods(&ITERATES),
            // `let .. else`
            branches: if chosen > 0 { chosen } else { is(&["else"]) },
        }
    }

    /// How often the body shows what `need` asks for.
    fn times(&self, need: &Need) -> usize {
        let words = |wanted: &dyn Fn(&str) -> bool| {
            self.tokens
                .iter()
                .filter(|t| matches!(t, Token::Word(w) if wanted(w)))
                .count()
        };
        let named = |name: &str| need.any_of.iter().any(|n| n == name);
        match need.shows {
            Shows::Call => words(&named),
            Shows::Literal => self
                .tokens
                .iter()
                .filter(|t| {
                    matches!(t, Token::Text(s) if need.any_of.iter().any(|n| s.contains(n.as_str())))
                })
                .count(),
            // `60`, `60i64`
            Shows::Number => words(&|w| {
                need.any_of.iter().any(|n| {
                    w.strip_prefix(n.as_str())
                        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
                })
            }),
            Shows::Return => self.returns,
            Shows::Throw => self.raises,
            Shows::Write => {
                // What is written must be named, as itself or by its setter.
                let there = need.any_of.is_empty()
                    || words(&|w| named(w) || w.strip_prefix("set_").is_some_and(&named)) > 0;
                if there { self.writes } else { 0 }
            }
            Shows::Loop => self.loops,
            Shows::Branch => self.branches,
        }
    }
}

/// `=` that changes something: not a comparison, a `let` or a match arm.
fn assigns(tokens: &[Token], i: usize) -> bool {
    let before = |c| i > 0 && mark(tokens, i - 1, c);
    if !mark(tokens, i, '=')
        || mark(tokens, i + 1, '=')
        || mark(tokens, i + 1, '>')
        || ['=', '<', '>', '!', '.'].into_iter().any(before)
    {
        return false;
    }
    !tokens[..i]
        .iter()
        .rev()
        .take_while(|t| !matches!(t, Token::Mark(';' | '{' | '}')))
        .any(|t| matches!(t, Token::Word(w) if w == "let"))
}

// ---- ways to fail ----

/// The `)` of the `(` at `open`.
fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in open..tokens.len() {
        if mark(tokens, i, '(') {
            depth += 1;
        } else if mark(tokens, i, ')') {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Where an error is made: `Err(..)` that is not a pattern, `ok_or`,
/// `ok_or_else`. The flag is set for `Err(name)`, which passes one on.
fn raises(tokens: &[Token]) -> Vec<(usize, bool)> {
    let mut found = Vec::new();
    for i in 0..tokens.len() {
        let call = mark(tokens, i + 1, '(');
        match word(tokens, i) {
            "Err" if call => {
                let Some(mut end) = closing(tokens, i + 1) else {
                    continue;
                };
                while mark(tokens, end + 1, ')') {
                    end += 1;
                }
                let pattern = word(tokens, i + 2) == "_"
                    || mark(tokens, end + 1, '=')
                    || mark(tokens, end + 1, '|')
                    || word(tokens, i.wrapping_sub(1)) == "let";
                if !pattern {
                    let passed = !word(tokens, i + 2).is_empty() && mark(tokens, i + 3, ')');
                    found.push((i, passed));
                }
            }
            "ok_or" | "ok_or_else" if call => found.push((i, false)),
            _ => {}
        }
    }
    found
}

/// The words of the value a method is called on, not those of its arguments.
fn receiver(tokens: &[Token], method: usize) -> BTreeSet<&str> {
    const PLAIN: [&str; 16] = [
        "self", "as_ref", "as_mut", "as_str", "as_deref", "get", "get_mut", "next", "last",
        "first", "nth", "iter", "chars", "clone", "cloned", "lock",
    ];
    let mut names = BTreeSet::new();
    let mut at = method;
    while at >= 2 && mark(tokens, at - 1, '.') {
        at -= 2;
        if mark(tokens, at, ')') {
            let Some(open) = opening(tokens, at).filter(|&o| o > 0) else {
                break;
            };
            at = open - 1;
        }
        let name = word(tokens, at);
        if name.is_empty() {
            break;
        }
        if !PLAIN.contains(&name) {
            names.insert(name);
        }
    }
    names
}

/// The receiver, and what a `let` made each of its names from.
fn behind(tokens: &[Token], method: usize) -> BTreeSet<&str> {
    let mut names = receiver(tokens, method);
    for i in 0..tokens.len() {
        if word(tokens, i) != "let" {
            continue;
        }
        let at = if word(tokens, i + 1) == "mut" {
            i + 2
        } else {
            i + 1
        };
        if names.contains(word(tokens, at)) && mark(tokens, at + 1, '=') {
            names.extend(
                tokens[at + 2..]
                    .iter()
                    .take_while(|t| **t != Token::Mark(';'))
                    .filter_map(|t| match t {
                        Token::Word(w) if w != "self" && w != "chars" => Some(w.as_str()),
                        _ => None,
                    }),
            );
        }
    }
    names
}

/// An earlier test of the same value: `is_empty`, `is_some`, `contains_key`.
fn guarded(tokens: &[Token], unwrap: usize) -> bool {
    let names = behind(tokens, unwrap);
    (0..unwrap).any(|i| {
        matches!(
            word(tokens, i),
            "is_some" | "is_none" | "is_empty" | "contains_key" | "contains" | "is_ok" | "len"
        ) && !receiver(tokens, i).is_disjoint(&names)
    })
}

/// `checked_add(..).ok_or_else(..)`: how the converter itself writes an
/// overflow.
fn after_checked(tokens: &[Token], call: usize) -> bool {
    call.checked_sub(2)
        .filter(|&close| mark(tokens, close, ')'))
        .and_then(|close| opening(tokens, close))
        .and_then(|open| open.checked_sub(1))
        .is_some_and(|name| word(tokens, name).starts_with("checked_"))
}

/// The ways to fail that the body itself brings. `?` is not one: every
/// converted call returns a result, and an own check raises where it is made.
fn failures(tokens: &[Token]) -> usize {
    let made = raises(tokens)
        .into_iter()
        .filter(|&(i, passed)| !passed && !after_checked(tokens, i))
        .count();
    let panics = (0..tokens.len())
        .filter(|&i| match word(tokens, i) {
            "unwrap" | "expect" | "unwrap_err" | "expect_err" => {
                i > 0
                    && mark(tokens, i - 1, '.')
                    && !after_a_split(tokens, i)
                    && !guarded(tokens, i)
            }
            "panic" | "unreachable" | "todo" | "unimplemented" | "assert" | "assert_eq"
            | "assert_ne" => mark(tokens, i + 1, '!'),
            _ => false,
        })
        .count();
    made + panics
}

// ---- reading the written code ----

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    /// The inside of a string literal, as written.
    Text(String),
    Mark(char),
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Words, string literals and marks; comments and character literals are gone.
/// Enough to count calls in code that the reply filter has parsed; it is not a
/// parser and never fails.
fn lex(code: &str) -> Vec<Token> {
    let c: Vec<char> = code.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let next = c[i];
        if next == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if next == '/' && at(i + 1) == '*' {
            let mut depth = 0usize;
            while i < c.len() {
                if c[i] == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if next == '"' {
            let start = i + 1;
            i = start;
            while i < c.len() && c[i] != '"' {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            tokens.push(Token::Text(c[start..i.min(c.len())].iter().collect()));
            i += 1;
        } else if next == '\'' {
            // `'a'` and `'\n'` are characters; `'a` is a label or lifetime.
            if at(i + 1) == '\\' {
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
            }
        } else if word_char(next) {
            let start = i;
            while i < c.len() && word_char(c[i]) {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            let hashes = c[i..].iter().take_while(|&&h| h == '#').count();
            if matches!(word.as_str(), "r" | "br") && at(i + hashes) == '"' {
                // A raw string ends at a quote followed by as many `#`.
                let start = i + hashes + 1;
                let mut end = start;
                while end < c.len() && !(c[end] == '"' && (1..=hashes).all(|n| at(end + n) == '#'))
                {
                    end += 1;
                }
                tokens.push(Token::Text(c[start..end.min(c.len())].iter().collect()));
                i = end + 1 + hashes;
            } else if word == "r" && hashes == 1 {
                // `r#name`: the name follows.
                i += 1;
            } else {
                tokens.push(Token::Word(word));
            }
        } else {
            if !next.is_whitespace() {
                tokens.push(Token::Mark(next));
            }
            i += 1;
        }
    }
    tokens
}

fn mark(tokens: &[Token], i: usize, wanted: char) -> bool {
    matches!(tokens.get(i), Some(Token::Mark(m)) if *m == wanted)
}

fn word(tokens: &[Token], i: usize) -> &str {
    match tokens.get(i) {
        Some(Token::Word(w)) => w,
        _ => "",
    }
}

/// The `(` of the `)` at `close`.
fn opening(tokens: &[Token], close: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (0..=close).rev() {
        if mark(tokens, i, ')') {
            depth += 1;
        } else if mark(tokens, i, '(') {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `.split(..).last().unwrap_or(..)`: a split always gives a part, so the
/// default is never used.
fn after_a_split(tokens: &[Token], call: usize) -> bool {
    let method_before = |at: usize| -> Option<usize> {
        // `at` is the name of a method; its receiver ends before the `.`.
        let close = at.checked_sub(2).filter(|&i| mark(tokens, i, ')'))?;
        opening(tokens, close)?.checked_sub(1)
    };
    method_before(call)
        .filter(|&last| matches!(word(tokens, last), "last" | "next" | "next_back"))
        .and_then(method_before)
        .is_some_and(|split| {
            let name = word(tokens, split);
            name.starts_with("split") || name.starts_with("rsplit")
        })
}

/// Whether the arguments of the call at `call` name `wanted`.
fn argument(tokens: &[Token], call: usize, wanted: &str) -> bool {
    let mut depth = 0usize;
    for i in call + 1..tokens.len() {
        if mark(tokens, i, '(') {
            depth += 1;
        } else if mark(tokens, i, ')') {
            depth = depth.saturating_sub(1);
        }
        if word(tokens, i) == wanted {
            return true;
        }
        if depth == 0 {
            break;
        }
    }
    false
}

/// `let _ = f(..);`, not `let _ = name;`.
fn discards_a_call(tokens: &[Token], start: usize) -> bool {
    tokens[start..]
        .iter()
        .take_while(|t| **t != Token::Mark(';'))
        .any(|t| *t == Token::Mark('('))
}

/// How often the code does each kind of thing.
fn uses(tokens: &[Token]) -> BTreeMap<Drift, u32> {
    let mut found: BTreeMap<Drift, u32> = BTreeMap::new();
    let mut add = |kind| *found.entry(kind).or_default() += 1;
    let (mut in_use, mut sorted_kind, mut set_kind) = (false, false, false);
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Mark(';') => in_use = false,
            Token::Text(text) => {
                // `{:.2}` and `{value:.2}` round what they print.
                let rounds = text.split('{').skip(1).any(|part| {
                    part.split_once(":.").is_some_and(|(name, rest)| {
                        !name.contains('}') && rest.starts_with(|c: char| c.is_ascii_digit())
                    })
                });
                if rounds {
                    add(Drift::Rounding);
                }
            }
            Token::Word(name) => {
                let method = i > 0
                    && (mark(tokens, i - 1, '.')
                        && (mark(tokens, i + 1, '(') || mark(tokens, i + 1, ':'))
                        || mark(tokens, i - 1, ':'));
                match name.as_str() {
                    "use" => in_use = true,
                    "as" if !in_use => add(Drift::Cast),
                    "ordinal_upper" if !in_use => add(Drift::CaseFold),
                    "BTreeMap" | "BTreeSet" | "HashSet" if !in_use => {
                        sorted_kind |= name != "HashSet";
                        set_kind |= name != "BTreeMap";
                    }
                    "Ok" if word(tokens, i.wrapping_sub(1)) == "let"
                        && matches!(word(tokens, i.wrapping_sub(2)), "if" | "while") =>
                    {
                        add(Drift::SwallowedError);
                    }
                    // `Err(_) => ..`
                    "Err"
                        if mark(tokens, i + 1, '(')
                            && word(tokens, i + 2) == "_"
                            && mark(tokens, i + 3, ')')
                            && mark(tokens, i + 4, '=') =>
                    {
                        add(Drift::SwallowedError);
                    }
                    "let"
                        if word(tokens, i + 1) == "_"
                            && mark(tokens, i + 2, '=')
                            && discards_a_call(tokens, i) =>
                    {
                        add(Drift::SwallowedError);
                    }
                    "to_lowercase"
                    | "to_uppercase"
                    | "to_ascii_lowercase"
                    | "to_ascii_uppercase"
                    | "make_ascii_lowercase"
                    | "make_ascii_uppercase"
                    | "eq_ignore_ascii_case"
                        if method =>
                    {
                        add(Drift::CaseFold);
                    }
                    "unwrap_or" | "unwrap_or_default" | "unwrap_or_else" | "map_or"
                    | "map_or_else"
                        if method =>
                    {
                        // A test of a missing value is not a default for it.
                        let test =
                            name == "map_or" && matches!(word(tokens, i + 2), "true" | "false");
                        if !test && !after_a_split(tokens, i) && !argument(tokens, i, "into_inner")
                        {
                            add(Drift::NullDefault);
                        }
                    }
                    "round"
                    | "round_ties_even"
                    | "round_dp"
                    | "round_dp_with_strategy"
                    | "round_sf"
                    | "rescale"
                    | "trunc"
                    | "floor"
                    | "ceil"
                        if method =>
                    {
                        add(Drift::Rounding);
                    }
                    "trim" | "trim_start" | "trim_end" | "trim_matches" | "trim_start_matches"
                    | "trim_end_matches"
                        if method =>
                    {
                        add(Drift::Trim);
                    }
                    "ok" | "is_ok" | "is_err" if method => add(Drift::SwallowedError),
                    n if method && (n.starts_with("sort") || n.starts_with("select_nth")) => {
                        add(Drift::Sort);
                    }
                    n if method && (n.starts_with("dedup") || n == "distinct" || n == "unique") => {
                        add(Drift::Dedup);
                    }
                    _ => {}
                }
            }
            Token::Mark(_) => {}
        }
    }
    // A sorted or unique collection counts once, however often it is named.
    if sorted_kind {
        add(Drift::Sort);
    }
    if set_kind {
        add(Drift::Dedup);
    }
    let failures = u32::try_from(failures(tokens)).unwrap_or(u32::MAX);
    if failures > 0 {
        found.insert(Drift::AddedError, failures);
    }
    found
}

fn added(facts: &Facts, tokens: &[Token]) -> Vec<String> {
    uses(tokens)
        .into_iter()
        .filter_map(|(kind, n)| {
            let allowed = facts.allowed.get(&kind).copied().unwrap_or(0);
            (n > allowed).then(|| {
                format!(
                    "the code {} {n} time(s) and the source does so {allowed} time(s): do only what \
                     the source does",
                    kind.said()
                )
            })
        })
        .collect()
}

const STATUSES: [(&str, u16); 12] = [
    ("OK", 200),
    ("CREATED", 201),
    ("ACCEPTED", 202),
    ("NO_CONTENT", 204),
    ("BAD_REQUEST", 400),
    ("UNAUTHORIZED", 401),
    ("FORBIDDEN", 403),
    ("NOT_FOUND", 404),
    ("CONFLICT", 409),
    ("GONE", 410),
    ("UNPROCESSABLE_ENTITY", 422),
    ("INTERNAL_SERVER_ERROR", 500),
];

fn status_name(status: u16) -> String {
    STATUSES.iter().find(|(_, n)| *n == status).map_or_else(
        || format!("StatusCode::from_u16({status})"),
        |(name, _)| format!("StatusCode::{name}"),
    )
}

/// 200 is what an answer has when nothing is said, and 500 what a failure has.
fn statuses(facts: &Facts, tokens: &[Token]) -> Vec<String> {
    let mut named = BTreeSet::new();
    for i in 0..tokens.len() {
        if word(tokens, i) == "StatusCode" && mark(tokens, i + 1, ':') {
            let name = word(tokens, i + 3);
            named.extend(STATUSES.iter().find(|(n, _)| *n == name).map(|(_, n)| *n));
        } else if word(tokens, i) == "from_u16" {
            named.extend(word(tokens, i + 2).parse::<u16>().ok());
        }
    }
    let mut found = Vec::new();
    for status in facts.statuses.difference(&named).filter(|&&s| s != 200) {
        found.push(format!(
            "the source answers {status} and the code never says so: answer with {}",
            status_name(*status)
        ));
    }
    if !facts.throws {
        for status in named.difference(&facts.statuses) {
            if !matches!(status, 200 | 500) {
                found.push(format!(
                    "the code answers {status} and the source states no such status"
                ));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests;
