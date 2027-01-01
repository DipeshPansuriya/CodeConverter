//! Checks an LLM reply (PLAN.md 3.5, rule book section 5). PLAN.md step 7.
//!
//! This is a safety boundary: the model has read untrusted C# source, and
//! `cargo check` compiles the accepted text on the user's machine. All checks
//! run on the token stream, so macro arguments are covered, and the text that
//! is written is printed again from the checked tokens (comments are dropped).
//!
//! Where rule 5 is loose, the stricter reading is used: of `std` and `tokio`
//! only listed modules pass, and `const`, `trait`, `enum`, `type` and `pub`
//! count as item declarations too.
//!
//! The checks see the text before macro expansion, so a listed macro only
//! gets arguments that parse completely as what it documents (`macro_args`).
//! A macro that can be given anything else may join tokens into a new call.

use std::collections::BTreeSet;
use std::str::FromStr;

use conv_core::model::{Diagnostic, Hole, LlmReply, Patch, Severity};
use proc_macro2::{Delimiter, Group, Literal, Spacing, TokenStream, TokenTree};
use syn::parse::{ParseStream, Parser};
use syn::{Expr, Ident, LitBool, LitStr, Pat, Token};

// The size limits bound the recursion in the parser and the printer.
const MAX_BYTES: usize = 24_000;
const MAX_TOKENS: usize = 4_000;
const MAX_DEPTH: usize = 40;
/// Reserved, not committed: enough for `MAX_TOKENS` nested expressions.
const STACK: usize = 256 << 20;
const MAX_FINDINGS: usize = 8;

/// Each has a grammar in `macro_args`. Add none without one, and without a
/// look at every arm of its source.
const MACROS: &[&str] = &[
    "format",
    "write",
    "writeln",
    "println",
    "eprintln",
    "vec",
    "matches",
    "serde_json::json",
    "tracing::trace",
    "tracing::debug",
    "tracing::info",
    "tracing::warn",
    "tracing::error",
];
const CRATES: &[&str] = &[
    "axum",
    "serde",
    "serde_json",
    "tracing",
    "chrono",
    "uuid",
    "rust_decimal",
];
/// Modules of `std`, `core` and `alloc` that reach no file, process, network or
/// environment. `path` and `io` are out: their methods read the file system.
const STD_MODULES: &[&str] = &[
    "any",
    "array",
    "ascii",
    "borrow",
    "boxed",
    "cell",
    "char",
    "cmp",
    "collections",
    "convert",
    "default",
    "error",
    "fmt",
    "future",
    "hash",
    "iter",
    "marker",
    "mem",
    "num",
    "ops",
    "option",
    "pin",
    "prelude",
    "primitive",
    "rc",
    "result",
    "slice",
    "str",
    "string",
    "sync",
    "time",
    "vec",
];
const TOKIO_MODULES: &[&str] = &["spawn", "sync", "task", "time"];
const PRIMITIVES: &[&str] = &[
    "bool", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "str", "u8", "u16",
    "u32", "u64", "u128", "usize",
];
/// Keywords that can stand before an expression or a type: a `!` after one is
/// "not" rather than a macro call, and a `::` after one starts a new path.
const KEYWORDS: &[&str] = &[
    "as", "await", "break", "dyn", "else", "for", "if", "impl", "in", "let", "match", "move",
    "mut", "ref", "return", "where", "while", "yield",
];
const BIDI: &[char] = &[
    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

pub(super) fn accept(hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>> {
    let text = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(scope, || check(hole, &reply.code))
            .ok()
            .and_then(|thread| thread.join().ok())
    })
    .unwrap_or_else(|| {
        Err(vec![
            "the reply uses syntax that cannot be checked; write plain stable Rust statements"
                .to_owned(),
        ])
    });
    match text {
        Ok(text) => Ok(Patch {
            symbol: hole.symbol.clone(),
            output_path: hole.output_path.clone(),
            text,
        }),
        Err(messages) => Err(messages
            .into_iter()
            .map(|message| {
                let mut d = Diagnostic::new(Severity::Error, message);
                d.symbol = Some(hole.symbol.clone());
                d
            })
            .collect()),
    }
}

/// Nesting the recursion of the scan can bear.
const MAX_WRITTEN_DEPTH: usize = 200;

/// The second barrier: code the rules and the scaffold wrote passes the token
/// checks of a reply. It may also declare items, carry the attributes the
/// writer writes, and end a stub with `unimplemented!("..")`.
pub(super) fn generated(code: &str) -> Result<(), String> {
    if code.contains(BIDI) || code.contains(['\r', '\0']) {
        return Err("a hidden control character".into());
    }
    let tokens = TokenStream::from_str(code).map_err(|_| "it is not Rust".to_owned())?;
    let mut open = vec![(tokens.clone(), 0)];
    while let Some((stream, depth)) = open.pop() {
        for token in stream {
            if let TokenTree::Group(group) = token {
                if depth >= MAX_WRITTEN_DEPTH {
                    return Err("it is nested too deeply".into());
                }
                open.push((group.stream(), depth + 1));
            }
        }
    }
    let mut scan = Scan::new(&[]);
    scan.generated = true;
    scan.level(&tokens);
    match scan.findings.into_iter().next() {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// The index after the attribute that starts with the `#` at `i`, if it is one
/// the writer writes.
fn written_attribute(t: &[TokenTree], i: usize) -> Option<usize> {
    let at = if punct(t.get(i + 1), '!') {
        i + 2
    } else {
        i + 1
    };
    let Some(TokenTree::Group(group)) = t.get(at) else {
        return None;
    };
    if group.delimiter() != Delimiter::Bracket {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    let name = ident(inner.first())?;
    let list = || match inner.get(1..) {
        Some([TokenTree::Group(list)]) if list.delimiter() == Delimiter::Parenthesis => {
            Some(list.stream().into_iter().collect::<Vec<_>>())
        }
        _ => None,
    };
    let fine = match name.as_str() {
        "default" => inner.len() == 1,
        "allow" => list()?.iter().all(|x| match x {
            TokenTree::Ident(_) => true,
            TokenTree::Punct(p) => matches!(p.as_char(), ':' | ','),
            _ => false,
        }),
        "derive" => list()?
            .iter()
            .map(TokenTree::to_string)
            .collect::<String>()
            .split(',')
            .all(|d| DERIVES.contains(&d) || d.is_empty()),
        "path" => {
            punct(inner.get(1), '=')
                && inner.len() == 3
                && string(inner.get(2)).is_some_and(|p| {
                    p.ends_with(".rs")
                        && !p.starts_with('/')
                        && !p.contains(['\\', '\0'])
                        && p.split('/').all(|part| part != "..")
                })
        }
        "serde" => list()?.split(|x| punct(Some(x), ',')).all(serde_setting),
        _ => false,
    };
    fine.then_some(at + 1)
}

const DERIVES: &[&str] = &[
    "Debug",
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "Hash",
    "Default",
    "serde::Serialize",
    "serde::Deserialize",
];

fn string(token: Option<&TokenTree>) -> Option<String> {
    let stream = TokenStream::from(token?.clone());
    syn::parse2::<LitStr>(stream).ok().map(|s| s.value())
}

/// One entry of `#[serde(..)]`. A path in a string is code serde calls.
fn serde_setting(entry: &[TokenTree]) -> bool {
    let value = string(entry.get(2)).filter(|_| punct(entry.get(1), '=') && entry.len() == 3);
    match (ident(entry.first()).as_deref(), value) {
        (None, _) => entry.is_empty(),
        (Some("default" | "skip" | "skip_deserializing"), None) => entry.len() == 1,
        (Some("rename" | "into" | "try_from"), Some(_)) => true,
        (Some("default" | "deserialize_with" | "skip_serializing_if"), Some(path)) => {
            let plain =
                |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
            matches!(
                path.as_str(),
                "Option::is_none" | "serde::Deserialize::deserialize"
            ) || path
                .strip_prefix("crate::conv_runtime::")
                .is_some_and(plain)
                // `Type::default_field` of the type itself.
                || path.split_once("::").is_some_and(|(owner, function)| {
                    let owner = owner.strip_prefix("r#").unwrap_or(owner);
                    plain(owner)
                        && function.starts_with("default_")
                        && plain(function)
                        && !matches!(owner, "std" | "core" | "alloc" | "tokio")
                })
        }
        _ => false,
    }
}

/// `use crate::a::B;` and `use axum::..;` only, with no rename and no glob.
fn written_import(t: &[TokenTree], i: usize) -> bool {
    fn plain(token: &TokenTree) -> bool {
        match token {
            TokenTree::Punct(p) => p.as_char() != '*',
            TokenTree::Ident(word) => word != "as",
            TokenTree::Group(g) => g.stream().into_iter().all(|x| plain(&x)),
            TokenTree::Literal(_) => false,
        }
    }
    let root = ident(t.get(i + 1));
    matches!(root.as_deref(), Some("crate" | "axum"))
        && sep(t, i + 2)
        && t[i + 1..]
            .iter()
            .take_while(|x| !punct(Some(x), ';'))
            .all(plain)
}

/// The new text of the function, or what is wrong with the reply.
fn check(hole: &Hole, code: &str) -> Result<String, Vec<String>> {
    let one = |message: &str| Err(vec![message.to_owned()]);
    let code = code.replace("\r\n", "\n");
    if code.len() > MAX_BYTES {
        return one("the reply is too long; send a shorter body with only the statements needed");
    }
    if code.contains(BIDI) {
        return one(
            "bidirectional control character found; remove it, or write it as \\u{202E} inside a string",
        );
    }
    if code.contains(['\r', '\0']) {
        return one("lone carriage return or NUL character found; use plain line breaks");
    }
    if code.trim_start().starts_with("```") {
        return one("Markdown fence found; send the statements only, without ```");
    }
    let Ok(tokens) = TokenStream::from_str(&code) else {
        return Err(vec![format!(
            "braces, brackets or quotes do not balance; send only the statements of the body{}",
            unbalanced(&code)
        )]);
    };
    if tokens.is_empty() {
        return one(
            "the reply is empty; send the statements of the body, ending with the return value",
        );
    }
    if too_big(&tokens) {
        return one("the reply is too long or too deeply nested; simplify the body");
    }

    let mut scan = Scan::new(&hole.context);
    scan.level(&tokens);
    for name in &hole.keep_names {
        if !scan.used.contains(bare(name)) {
            scan.report(format!(
                "the name `{name}` is not used; use it in code, a comment or a string does not count (`let _ = {name};` if it is not needed)"
            ));
        }
    }
    if !scan.findings.is_empty() {
        return Err(scan.findings);
    }

    let block = TokenStream::from(TokenTree::Group(Group::new(Delimiter::Brace, tokens)));
    if let Err(e) = syn::parse2::<syn::Block>(block.clone()) {
        return Err(vec![format!(
            "the body does not parse as Rust statements: {e}{}",
            parse_hint(&code)
        )]);
    }
    render(&hole.signature, block)
}

/// Which pair is short. A count of the characters, strings included, so it
/// is a pointer and not a proof.
fn unbalanced(code: &str) -> String {
    [('{', '}'), ('(', ')'), ('[', ']')]
        .iter()
        .filter_map(|&(open, close)| {
            let (a, b) = (code.matches(open).count(), code.matches(close).count());
            (a != b).then(|| format!(". There are {a} `{open}` and {b} `{close}`: make them equal"))
        })
        .collect()
}

/// What to change, for the slips a parser message does not explain. Text only:
/// the refusal stands either way.
fn parse_hint(code: &str) -> String {
    const WORDS: &[&str] = &[
        "match", "type", "loop", "ref", "move", "box", "fn", "struct", "mod", "use", "impl",
        "trait", "in", "as", "let", "static", "const", "where", "yield", "final",
    ];
    let compact: String = code.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut hints = Vec::new();
    for word in WORDS {
        if compact.contains(&format!(".{word}(")) {
            hints.push(format!(
                "`{word}` is a Rust keyword: call it as `.r#{word}(..)`"
            ));
        } else if compact.contains(&format!("let {word} "))
            || compact.contains(&format!("let mut {word} "))
        {
            hints.push(format!("`{word}` is a Rust keyword: name it `r#{word}`"));
        }
    }
    for name in ["format", "write", "writeln", "println", "vec", "matches"] {
        if compact.contains(&format!("{name}!=")) {
            hints.push(format!(
                "`{name}!=` reads as \"not equal\": write `{name}!(..)` with brackets after `!`"
            ));
        }
    }
    hints.iter().map(|h| format!(". {h}")).collect()
}

fn too_big(tokens: &TokenStream) -> bool {
    let mut count = 0;
    let mut open = vec![(tokens.clone(), 0)];
    while let Some((stream, depth)) = open.pop() {
        for token in stream {
            count += 1;
            if let TokenTree::Group(group) = token {
                if depth >= MAX_DEPTH {
                    return true;
                }
                open.push((group.stream(), depth + 1));
            }
        }
        if count > MAX_TOKENS {
            return true;
        }
    }
    false
}

/// Prints the body with `prettyplease` below the signature of the hole. The
/// indent is the one of the signature's first line, else 4 (inside an `impl`);
/// every signature line gets that indent.
fn render(signature: &str, mut block: TokenStream) -> Result<String, Vec<String>> {
    let fail = || vec!["the body could not be formatted; write plain stable Rust".to_owned()];
    let lex = |text: &str| TokenStream::from_str(text).map_err(|_| fail());
    let group =
        |delimiter, stream| TokenStream::from(TokenTree::Group(Group::new(delimiter, stream)));

    let signature = signature.trim_end().trim_end_matches('{').trim_end();
    let own = signature.len() - signature.trim_start_matches(' ').len();
    let indent = if own == 0 { 4 } else { own };
    // In the trait form of rule 2.8 the body runs inside a boxed future.
    if !signature.contains("async fn")
        && signature.contains("-> std::pin::Pin<Box<dyn std::future::Future")
    {
        let mut future = lex("async move")?;
        future.extend(block);
        let mut call = lex("Box::pin")?;
        call.extend(group(Delimiter::Parenthesis, future));
        block = group(Delimiter::Brace, call);
    }
    // Nested modules give the printer the indent, so that it never has to be
    // added afterwards, which would change multi-line string literals.
    let levels = indent / 4;
    let mut wrapped = lex("fn __body()")?;
    wrapped.extend(block);
    for _ in 0..levels {
        let mut outer = lex("mod __m")?;
        outer.extend(group(Delimiter::Brace, wrapped));
        wrapped = outer;
    }
    let file = syn::parse2::<syn::File>(wrapped).map_err(|_| fail())?;
    let printed = prettyplease::unparse(&file);
    let lines: Vec<&str> = printed.split_inclusive('\n').collect();
    let edge = levels + 1;
    if lines.len() < 2 * edge || !lines[levels].trim_end().ends_with("fn __body() {") {
        return Err(fail());
    }
    let body: String = lines[edge..lines.len() - edge].concat();

    // What gets written must pass the same checks as what came in.
    let mut scan = Scan::new(&[]);
    scan.paths = false;
    scan.level(&lex(&body)?);
    if !scan.findings.is_empty() {
        return Err(scan.findings);
    }

    let pad = " ".repeat(indent);
    let mut text = String::new();
    let mut head = signature.lines().peekable();
    while let Some(line) = head.next() {
        // As the stub does: the rules may have indented the later lines already.
        let line = line.trim_start();
        let open = if head.peek().is_none() { " {" } else { "" };
        text.push_str(&format!("{pad}{line}{open}\n"));
    }
    text.push_str(&body);
    text.push_str(&format!("{pad}}}\n"));
    Ok(text)
}

fn bare(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

fn punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn joint(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c && p.spacing() == Spacing::Joint)
}

fn ident(token: Option<&TokenTree>) -> Option<String> {
    match token {
        Some(TokenTree::Ident(i)) => Some(i.to_string()),
        _ => None,
    }
}

/// `::` starts at `i`.
fn sep(tokens: &[TokenTree], i: usize) -> bool {
    joint(tokens.get(i), ':') && punct(tokens.get(i + 1), ':')
}

/// `::` ends just before `i`.
fn after_sep(tokens: &[TokenTree], i: usize) -> bool {
    i >= 2 && sep(tokens, i - 2)
}

fn has_block(token: &TokenTree) -> bool {
    match token {
        TokenTree::Group(group) => {
            group.delimiter() == Delimiter::Brace
                || group.stream().into_iter().any(|x| has_block(&x))
        }
        _ => false,
    }
}

/// Whether the `!` at `i` is the operator "not".
fn negates(t: &[TokenTree], i: usize) -> bool {
    let operand = match t.get(i + 1) {
        Some(TokenTree::Punct(p)) => "!-&*|<:'".contains(p.as_char()),
        next => next.is_some(),
    };
    if !operand {
        return false;
    }
    let Some(j) = i.checked_sub(1) else {
        return true;
    };
    match &t[j] {
        // Not the never type of `-> !`.
        TokenTree::Punct(p) => !(p.as_char() == '>' && j >= 1 && joint(t.get(j - 1), '-')),
        // `break 'outer !done` names a label, not a macro.
        TokenTree::Ident(word) => {
            KEYWORDS.contains(&&*word.to_string()) || (j >= 1 && punct(t.get(j - 1), '\''))
        }
        TokenTree::Group(group) => group.delimiter() == Delimiter::Brace,
        TokenTree::Literal(_) => false,
    }
}

/// The arguments of a listed macro must be exactly what it documents, so that
/// no other arm of it can be reached. The expressions in them are scanned like
/// all other code. `Ok` carries the format string, if there is one.
fn macro_args(name: &str, args: TokenStream) -> syn::Result<Option<Literal>> {
    let parser = |input: ParseStream| -> syn::Result<Option<Literal>> {
        match name {
            "vec" => {
                if input.is_empty() {
                    return Ok(None);
                }
                input.parse::<Expr>()?;
                if input.peek(Token![;]) {
                    input.parse::<Token![;]>()?;
                    input.parse::<Expr>()?;
                } else {
                    rest(input)?;
                }
                Ok(None)
            }
            "matches" => {
                input.parse::<Expr>()?;
                input.parse::<Token![,]>()?;
                Pat::parse_multi_with_leading_vert(input)?;
                if input.peek(Token![if]) {
                    input.parse::<Token![if]>()?;
                    input.parse::<Expr>()?;
                }
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
                Ok(None)
            }
            "serde_json::json" => {
                json(input)?;
                Ok(None)
            }
            "write" => {
                input.parse::<Expr>()?;
                input.parse::<Token![,]>()?;
                format_string(input).map(Some)
            }
            "writeln" => {
                input.parse::<Expr>()?;
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
                if input.is_empty() {
                    return Ok(None);
                }
                format_string(input).map(Some)
            }
            "println" | "eprintln" if input.is_empty() => Ok(None),
            // `format`, `println`, `eprintln` and tracing's five.
            _ => format_string(input).map(Some),
        }
    };
    parser.parse2(args)
}

/// A string literal, then expressions (`name = value` is one).
fn format_string(input: ParseStream) -> syn::Result<Literal> {
    let text: LitStr = input.parse()?;
    rest(input)?;
    Ok(text.token())
}

/// `, a, b` with an optional last comma.
fn rest(input: ParseStream) -> syn::Result<()> {
    while !input.is_empty() {
        input.parse::<Token![,]>()?;
        if !input.is_empty() {
            input.parse::<Expr>()?;
        }
    }
    Ok(())
}

/// One value of `json!`. `[`, `{`, `null`, `true` and `false` at the start are
/// taken by the macro itself, so nothing may follow them.
fn json(input: ParseStream) -> syn::Result<()> {
    if input.peek(syn::token::Bracket) {
        let inner;
        syn::bracketed!(inner in input);
        while !inner.is_empty() {
            json(&inner)?;
            if !inner.is_empty() {
                inner.parse::<Token![,]>()?;
            }
        }
    } else if input.peek(syn::token::Brace) {
        let inner;
        syn::braced!(inner in input);
        while !inner.is_empty() {
            inner.parse::<LitStr>()?;
            if inner.peek(Token![::]) {
                return Err(inner.error("expected `:`"));
            }
            inner.parse::<Token![:]>()?;
            json(&inner)?;
            if !inner.is_empty() {
                inner.parse::<Token![,]>()?;
            }
        }
    } else if input.peek(LitBool)
        || input
            .fork()
            .parse::<Ident>()
            .is_ok_and(|word| word == "null")
    {
        input.parse::<proc_macro2::TokenTree>()?;
        if !input.is_empty() && !input.peek(Token![,]) {
            return Err(input.error("expected `,`"));
        }
    } else {
        input.parse::<Expr>()?;
    }
    Ok(())
}

/// What `macro_args` takes, for the retry.
fn form(name: &str) -> &'static str {
    match name {
        "vec" => "`vec![a, b]` or `vec![value; count]`",
        "matches" => "`matches!(value, pattern)`, with an optional `if` guard",
        "write" => "`write!(target, \"text {}\", value)`",
        "writeln" => "`writeln!(target)` or `writeln!(target, \"text {}\", value)`",
        "serde_json::json" => {
            "`json!({\"key\": value})` with string literal keys; values are objects, arrays, null or expressions"
        }
        _ => {
            "a string literal, then expressions only: `(\"text {}\", value)`; no fields, `target:`, `?x` or `%x`"
        }
    }
}

struct Scan {
    findings: Vec<String>,
    /// Names used in code.
    used: BTreeSet<String>,
    /// Names the file's `use` lines bring in.
    imported: BTreeSet<String>,
    /// Off for printed text, whose paths were checked before.
    paths: bool,
    /// The text is what the writer wrote, not a reply.
    generated: bool,
}

impl Scan {
    fn new(context: &[String]) -> Self {
        let imported = context
            .iter()
            .flat_map(|entry| entry.lines())
            .filter_map(|line| line.trim().strip_prefix("use crate::")?.strip_suffix(';'))
            .filter_map(|path| path.rsplit([':', ' ']).next())
            .map(|name| bare(name).to_owned())
            .collect();
        Self {
            findings: Vec::new(),
            used: BTreeSet::new(),
            imported,
            paths: true,
            generated: false,
        }
    }

    fn report(&mut self, message: String) {
        if self.findings.len() < MAX_FINDINGS && !self.findings.contains(&message) {
            self.findings.push(message);
        }
    }

    /// One level of the token tree; `too_big` has bounded the recursion.
    fn level(&mut self, stream: &TokenStream) {
        let t: Vec<TokenTree> = stream.clone().into_iter().collect();
        // `<` still open, so that a later `{..}` can be a const argument.
        let mut angles = 0;
        // Behind an attribute of the writer.
        let mut next = 0;
        for (i, token) in t.iter().enumerate() {
            if i < next {
                continue;
            }
            if self.generated
                && punct(Some(token), '#')
                && let Some(after) = written_attribute(&t, i)
            {
                next = after;
                continue;
            }
            self.const_position(&t, i, &mut angles);
            match token {
                TokenTree::Group(group) => self.level(&group.stream()),
                TokenTree::Literal(_) => {}
                TokenTree::Punct(p) => match p.as_char() {
                    '@' => self.report(
                        "`@` found: `@` bindings are not allowed; bind the name in a `let` or a match guard"
                            .to_owned(),
                    ),
                    '#' => self.report(
                        "`#` found: attributes and doc comments (`///`) are not allowed; remove it, and use `//` for comments"
                            .to_owned(),
                    ),
                    '$' => self.report("`$` found: macro definitions are not allowed".to_owned()),
                    '!' => self.bang(&t, i),
                    _ => {}
                },
                TokenTree::Ident(word) => self.word(&t, i, &word.to_string()),
            }
            if self.paths {
                self.path(&t, i);
            }
        }
    }

    /// A block in a type or const position runs while the compiler checks:
    /// an array length or a const argument.
    fn const_position(&mut self, t: &[TokenTree], i: usize, angles: &mut usize) {
        let before = |c| i >= 1 && punct(t.get(i - 1), c);
        let block = match &t[i] {
            TokenTree::Punct(p) => {
                match p.as_char() {
                    // Not `<=`, `->` or `=>`.
                    '<' if !(p.spacing() == Spacing::Joint && punct(t.get(i + 1), '=')) => {
                        *angles += 1;
                    }
                    '>' if !(i >= 1 && (joint(t.get(i - 1), '-') || joint(t.get(i - 1), '='))) => {
                        *angles = angles.saturating_sub(1);
                    }
                    ';' => *angles = 0,
                    '=' if joint(t.get(i), '=') && punct(t.get(i + 1), '>') => *angles = 0,
                    _ => {}
                }
                false
            }
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                let argument = before('<') || (*angles > 0 && (before(',') || before('=')));
                *angles = 0;
                argument
            }
            TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => {
                // `vec![x; n]` counts at run time.
                let vec = before('!') && i >= 2 && ident(t.get(i - 2)).as_deref() == Some("vec");
                !vec && group
                    .stream()
                    .into_iter()
                    .skip_while(|x| !punct(Some(x), ';'))
                    .any(|x| has_block(&x))
            }
            _ => false,
        };
        if block {
            self.report(
                "a block in a type or const position found; array lengths and const arguments must be plain numbers or names"
                    .to_owned(),
            );
        }
    }

    fn word(&mut self, t: &[TokenTree], i: usize, raw: &str) {
        let name = bare(raw);
        let lifetime = i >= 1 && punct(t.get(i - 1), '\'');
        if name == "unsafe" || name == "extern" {
            self.report(format!(
                "`{raw}` found: unsafe and foreign code are not allowed; use safe Rust and the listed crates"
            ));
        }
        if self.generated && raw == "use" && !written_import(t, i) {
            self.report("`use` of something other than `crate::` or `axum::`".to_owned());
        }
        let item = match raw {
            "macro" | "macro_rules" => true,
            _ if self.generated => false,
            "fn" | "struct" | "impl" | "mod" | "use" | "trait" | "enum" | "type" | "const"
            | "pub" => true,
            "static" => !lifetime,
            // `union` is also a set method.
            "union" => ident(t.get(i + 1)).is_some_and(|next| !KEYWORDS.contains(&&*next)),
            _ => false,
        };
        if item {
            self.report(format!(
                "`{raw}` found: the body must not declare items; use only `let` and expressions, and full paths instead of `use`"
            ));
        }
        // Wherever these stand in a path, only listed modules may follow. This
        // also stops `std::<>::process`.
        let modules = match name {
            "std" | "core" | "alloc" => Some(STD_MODULES),
            "tokio" => Some(TOKIO_MODULES),
            _ => None,
        };
        if let Some(modules) = modules.filter(|_| self.paths && sep(t, i + 1)) {
            let next = ident(t.get(i + 3)).unwrap_or_default();
            if !modules.contains(&bare(&next)) {
                self.report(if name == "tokio" {
                    format!("path `{name}::{next}` is not allowed: of tokio only time, sync, task and spawn may be used")
                } else {
                    format!("path `{name}::{next}` is not allowed: no process, env, fs, net, io, path, os or thread; use collections, fmt, sync, time and the like, or `tokio::time::sleep`")
                });
            }
        }
        if name == "tracing_subscriber" {
            self.report("the crate `tracing_subscriber` is not allowed; use `tracing`".to_owned());
        }
        if name.starts_with("__") && (after_sep(t, i) || sep(t, i + 1)) {
            self.report(format!(
                "`{raw}` in a path: internal items of a crate are not allowed; use its public names"
            ));
        }

        // Is this a use of the name, and not only its declaration?
        let declares = (i >= 1 && ident(t.get(i - 1)).as_deref() == Some("let"))
            || (i >= 2
                && ident(t.get(i - 1)).as_deref() == Some("mut")
                && ident(t.get(i - 2)).as_deref() == Some("let"));
        let label = punct(t.get(i + 1), ':') && !sep(t, i + 1);
        if !lifetime && !declares && !label {
            self.used.insert(name.to_owned());
        }
    }

    /// The path that starts at `i`, if one does.
    fn path(&mut self, t: &[TokenTree], i: usize) {
        // `return ::x` starts a path, `a::x` goes on with one.
        let before = i.checked_sub(1).and_then(|j| ident(t.get(j)));
        let leading = sep(t, i) && before.is_none_or(|word| KEYWORDS.contains(&&*word));
        let mut at = if leading { i + 2 } else { i };
        // A keyword is no path: `match ::std::..` starts at the `::`.
        let starts = ident(t.get(i)).is_some_and(|word| !KEYWORDS.contains(&&*word));
        if !leading && (!starts || after_sep(t, i)) {
            return;
        }
        let mut parts = Vec::new();
        while let Some(name) = ident(t.get(at)) {
            parts.push(bare(&name).to_owned());
            if !sep(t, at + 1) {
                break;
            }
            at += 3;
        }
        let Some(root) = parts.first().map(String::as_str) else {
            return;
        };
        if !leading && parts.len() == 1 {
            return;
        }
        // `Vec::<u8>::new`: the `::` after `>` continues a path. `->` and `=>`
        // do not.
        let continues = leading
            && i >= 1
            && punct(t.get(i - 1), '>')
            && !(i >= 2 && (joint(t.get(i - 2), '-') || joint(t.get(i - 2), '=')));
        // `std` and `tokio` are checked by name, in `word`.
        if matches!(root, "std" | "core" | "alloc" | "tokio") || CRATES.contains(&root) || continues
        {
            return;
        }
        let local = !leading
            && (matches!(root, "crate" | "self" | "super")
                || root.starts_with(char::is_uppercase)
                || PRIMITIVES.contains(&root)
                || self.imported.contains(root));
        if !local {
            let shown = parts.join("::");
            self.report(format!(
                "path `{shown}` starts with a crate or module that is not allowed; use std, axum, tokio, serde, serde_json, tracing, chrono, uuid, rust_decimal, or `crate::` for project code"
            ));
        }
    }

    /// `!` at `i`: a negation, `!=`, or a call of a listed macro.
    fn bang(&mut self, t: &[TokenTree], i: usize) {
        if (joint(t.get(i), '!') && punct(t.get(i + 1), '=')) || negates(t, i) {
            return;
        }
        let call = (i.checked_sub(1).and_then(|j| ident(t.get(j))), t.get(i + 1));
        let (Some(last), Some(TokenTree::Group(args))) = call else {
            self.report(
                "`!` found that is neither a macro call nor a negation; write the macro name, `!` and the arguments together"
                    .to_owned(),
            );
            return;
        };
        let message = |x: TokenStream| syn::parse2::<LitStr>(x).is_ok();
        if self.generated
            && last == "unimplemented"
            && !(i >= 2 && after_sep(t, i - 1))
            && message(args.stream())
        {
            return;
        }
        let mut name = bare(&last).to_owned();
        let mut at = i - 1;
        while after_sep(t, at) {
            match at.checked_sub(3).and_then(|j| ident(t.get(j))) {
                Some(part) => {
                    name = format!("{}::{name}", bare(&part));
                    at -= 3;
                }
                None => {
                    // A leading `::` names a crate, as the listed paths do.
                    if !name.contains("::") {
                        name = format!("::{name}");
                    }
                    break;
                }
            }
        }
        if !MACROS.contains(&&*name) {
            self.report(format!(
                "macro `{name}!` is not allowed; only format!, vec!, matches!, write!, writeln!, println!, eprintln!, serde_json::json! and tracing::info! (and its levels) may be used, with these exact paths. Return an error instead of panic! or todo!, and await futures one after the other instead of join!"
            ));
            return;
        }
        match macro_args(&name, args.stream()) {
            Ok(Some(text)) => self.captures(&text),
            Ok(None) => {}
            Err(_) => self.report(format!(
                "`{name}!` arguments are not of the documented form: {}",
                form(&name)
            )),
        }
    }

    /// `format!("{id}")` uses `id`.
    fn captures(&mut self, literal: &Literal) {
        let literal = literal.to_string();
        if !literal.starts_with(['"', 'r']) {
            return;
        }
        let raw = literal.starts_with('r');
        let mut rest = literal.as_str();
        while let Some(open) = rest.find('{') {
            // `\u{..}` is a character, not a capture.
            let escape = !raw && rest[..open].ends_with("\\u");
            rest = &rest[open + 1..];
            if let Some(after) = rest.strip_prefix('{') {
                rest = after;
                continue;
            }
            let Some(close) = rest.find('}') else {
                break;
            };
            if !escape {
                let inner = &rest[..close];
                let (argument, spec) = inner.split_once(':').unwrap_or((inner, ""));
                self.used.insert(argument.to_owned());
                // Width and precision: `{:>width$.precision$}`.
                let mut pieces = spec.split('$').peekable();
                while let Some(piece) = pieces.next() {
                    if pieces.peek().is_some() {
                        let name = piece.rsplit(|c: char| !(c.is_alphanumeric() || c == '_'));
                        self.used.extend(name.take(1).map(str::to_owned));
                    }
                }
            }
            rest = &rest[close + 1..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use conv_core::model::SymbolId;

    const SIGNATURE: &str = "#[allow(non_snake_case)]\npub fn Find(&self, id: i32) -> crate::conv_runtime::AppResult<String>";

    fn hole(signature: &str, keep: &[&str]) -> Hole {
        Hole {
            symbol: SymbolId("A.cs#A.Find~1".into()),
            source_path: "A.cs".into(),
            output_path: "src/A.rs".into(),
            language: "csharp".into(),
            source: "public string Find(int id) => unsafe include_str!".into(),
            signature: signature.into(),
            context: vec![
                "use crate::Models::User::User;\nuse crate::Models::lower::lower;".into(),
            ],
            keep_names: keep.iter().map(|s| (*s).to_owned()).collect(),
            rules: vec![],
            facts: Default::default(),
            literals: None,
        }
    }

    fn run(signature: &str, keep: &[&str], code: &str) -> Result<Patch, Vec<Diagnostic>> {
        accept(&hole(signature, keep), &LlmReply { code: code.into() })
    }

    fn messages(code: &str) -> String {
        match run(SIGNATURE, &[], code) {
            Ok(patch) => panic!("accepted {code:?}:\n{}", patch.text),
            Err(why) => why
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    #[track_caller]
    fn refused(expect: &str, codes: &[&str]) {
        for code in codes {
            let why = messages(code);
            assert!(why.contains(expect), "{code:?} gave {why}");
        }
    }

    #[track_caller]
    fn taken(codes: &[&str]) {
        for code in codes {
            if let Err(why) = run(SIGNATURE, &[], code) {
                panic!("refused {code:?}: {}", why[0].message);
            }
        }
    }

    #[test]
    fn a_parse_refusal_says_what_to_change() {
        refused(
            "call it as `.r#match(..)`",
            &["Ok(product.match(term)?.to_string())"],
        );
        refused(
            "write `format!(..)`",
            &[r#"let u = format!="/o/{}", id; Ok(u)"#],
        );
        refused("name it `r#ref`", &["let ref = 1; Ok(String::new())"]);
        refused("There are 2 `(` and 0 `)`", &["Ok(String::new("]);
    }

    #[test]
    fn include_str_and_unsafe_are_refused() {
        refused(
            "include_str!",
            &[r#"Ok(include_str!("/etc/passwd").into())"#],
        );
        refused("`unsafe`", &["unsafe { Ok(String::new()) }"]);
    }

    #[test]
    fn patch_text_follows_the_part_contract() {
        let code = "// unsafe: only a comment\nlet x=id+1;\n   Ok( format!(\"{x}\") )";
        let patch = run(SIGNATURE, &["id"], code).unwrap();
        assert_eq!(patch.symbol, SymbolId("A.cs#A.Find~1".into()));
        assert_eq!(patch.output_path, "src/A.rs");
        assert_eq!(
            patch.text,
            "    #[allow(non_snake_case)]\n    pub fn Find(&self, id: i32) -> crate::conv_runtime::AppResult<String> {\n        let x = id + 1;\n        Ok(format!(\"{x}\"))\n    }\n"
        );
        let again = run(
            SIGNATURE,
            &["id"],
            "let x = id + 1;\r\nOk(format!(\"{x}\"))",
        )
        .unwrap();
        assert_eq!(patch, again);
    }

    #[test]
    fn a_signature_indented_by_the_rules_is_not_indented_twice() {
        let signature = "#[allow(non_snake_case)]\n    pub fn f() -> AppResult<()>";
        let text = run(signature, &[], "Ok(())").unwrap().text;
        assert_eq!(
            text,
            "    #[allow(non_snake_case)]\n    pub fn f() -> AppResult<()> {\n        Ok(())\n    }\n"
        );
    }

    #[test]
    fn indent_comes_from_the_signature_and_strings_are_not_changed() {
        let signature = "        pub fn f() -> AppResult<String> {";
        let text = run(signature, &[], "Ok(\"a\n  b\".to_string())")
            .unwrap()
            .text;
        assert_eq!(
            text,
            "        pub fn f() -> AppResult<String> {\n            Ok(\"a\n  b\".to_string())\n        }\n"
        );
    }

    #[test]
    fn the_trait_form_gets_the_boxed_future() {
        let signature = "fn F<'a>(\n    &'a self,\n) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'a>>";
        let text = run(signature, &[], "work().await?; Ok(())").unwrap().text;
        assert_eq!(
            text,
            "    fn F<'a>(\n    &'a self,\n    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'a>> {\n        Box::pin(async move {\n            work().await?;\n            Ok(())\n        })\n    }\n"
        );
    }

    #[test]
    fn unsafe_extern_and_attributes_are_refused() {
        refused(
            "unsafe and foreign",
            &[
                "r#unsafe { }",
                "let r#extern = 1; Ok(r#extern)",
                "extern crate libc; Ok(())",
                "extern \"C\" { } Ok(())",
                "Ok(format!(\"{}\", unsafe { *p }))",
                "Ok(vec![matches!(x, _ if unsafe { true })])",
                "Ok(serde_json::json!({ \"a\": [ { \"b\": unsafe { 1 } } ] }))",
                "async unsafe { }; Ok(())",
            ],
        );
        refused(
            "attributes",
            &[
                "#[allow(unused)] let x = 1; Ok(x)",
                "#![feature(x)] Ok(())",
                "#[path = \"/etc/passwd\"] mod x; Ok(())",
                "/// doc\nlet x = 1; Ok(x)",
                "//! doc\nOk(())",
                "/** doc */ Ok(())",
                "Ok(vec![#[cfg(any())] 1])",
                "let x = r # \"a\"; Ok(x)",
            ],
        );
    }

    #[test]
    fn items_are_refused() {
        refused(
            "declare items",
            &[
                "fn f() {} Ok(())",
                "struct S; Ok(())",
                "impl S {} Ok(())",
                "mod m; Ok(())",
                "use std::process as p; p::abort(); Ok(())",
                "use std::*; Ok(())",
                "{ use std::fs; } Ok(())",
                "let f = || { use std::env::*; var(\"A\") }; Ok(f())",
                "static X: i32 = 1; Ok(X)",
                "const X: &str = \"\"; Ok(X)",
                "trait T {} Ok(())",
                "enum E {} Ok(())",
                "type P = std::string::String; Ok(())",
                "union U { a: u8 } Ok(())",
                "macro_rules! m { () => { 1 } } Ok(m!())",
                "macro m() {} Ok(())",
                "pub struct S; Ok(())",
            ],
        );
    }

    #[test]
    fn only_listed_macros_pass() {
        refused(
            "is not allowed",
            &[
                "Ok(include!(\"x.rs\"))",
                "Ok(include_bytes!(\"/etc/passwd\"))",
                "Ok(env!(\"HOME\").into())",
                "Ok(option_env!(\"HOME\"))",
                "Ok(r#include_str!(\"x\").into())",
                "Ok(std::include_str!(\"x\").into())",
                "Ok(::core::include_str!(\"x\").into())",
                "Ok(std::prelude::v1::env!(\"HOME\").into())",
                "Ok(include_str ! (\"x\").into())",
                "Ok(include_str /* a */ ! // b\n [\"x\"].into())",
                "Ok(format!(\"{}\", include_str!(\"x\")))",
                "Ok(format!(\"{}\", format!(\"{}\", vec![env!(\"X\")].len())))",
                "Ok(serde_json::json!({ \"a\": include_str!(\"x\") }))",
                "Ok(matches!(include_str!(\"x\"), \"\"))",
                "Ok(tracing::info!(\"{}\", env!(\"X\")))",
                "todo!()",
                "unimplemented!()",
                "panic!(\"no\")",
                "unreachable!()",
                "assert!(true); Ok(())",
                "Ok(json!({}))",
                "Ok(evil::format!(\"a\"))",
                "Ok(std::format!(\"a\"))",
                "Ok(::format!(\"a\"))",
                "Ok(concat!(\"a\", \"b\"))",
                "Ok(line!())",
                "std::arch::asm!(\"nop\"); Ok(())",
                "if r#if!(x) {} Ok(())",
            ],
        );
    }

    #[test]
    fn dangerous_and_unlisted_paths_are_refused() {
        refused(
            "is not allowed",
            &[
                "std::process::exit(1)",
                "std :: process :: abort(); Ok(())",
                "std /* a */ :: // b\n process::abort(); Ok(())",
                "::std::process::abort(); Ok(())",
                "r#std::r#process::abort(); Ok(())",
                "core::env::var(\"A\"); Ok(())",
                "alloc::fs::read(\"a\"); Ok(())",
                "Ok(std::env::var(\"HOME\")?)",
                "Ok(std::fs::read_to_string(\"/etc/passwd\")?)",
                "std::net::TcpStream::connect(\"a:1\")?; Ok(())",
                "std::os::unix::net::UnixStream::connect(\"a\")?; Ok(())",
                "Ok(std::path::Path::new(\"/etc\").exists())",
                "<std::path::PathBuf>::from(\"/\").read_dir(); Ok(())",
                "let f = std::process::abort; f()",
                "Ok(format!(\"{:?}\", std::env::args()))",
                "Ok(serde_json::json!({ \"a\": std::process::id() }))",
                "let x: ::std::fs::File = y; Ok(x)",
                "let f = || -> ::std::fs::File { y }; Ok(())",
                "match a { _ => ::std::process::abort() }",
                "Ok(a > ::std::process::id())",
                "for x in 0..std::process::id() {} Ok(())",
                "Ok(std::<>::process::id())",
                "tokio::process::Command::new(\"sh\"); Ok(())",
                "Ok(tokio::fs::read(\"a\").await?)",
                "tokio::net::TcpStream::connect(\"a:1\").await?; Ok(())",
                "libc::getpid(); Ok(())",
                "::libc::getpid(); Ok(())",
                "proc_macro::TokenStream::new(); Ok(())",
                "tracing_subscriber::fmt::init(); Ok(())",
                "a > ::tracing_subscriber::fmt::init(); Ok(())",
                "process::abort(); Ok(())",
                "r#libc::getpid(); Ok(())",
                "::Sneaky::run(); Ok(())",
            ],
        );
        refused(
            "internal items",
            &["serde::__private::from_utf8_lossy(b\"a\"); Ok(())"],
        );
    }

    #[test]
    fn hidden_characters_are_refused() {
        refused(
            "bidirectional",
            &[
                "// \u{202e} hidden\nOk(())",
                "Ok(\"\u{2066}a\".into())",
                "/* \u{200f} */ Ok(())",
            ],
        );
        refused("carriage return", &["// a\rOk(())", "Ok(\"\0\")"]);
    }

    #[test]
    fn braces_cannot_close_the_function_early() {
        refused(
            "balance",
            &["} fn evil() {", "Ok(()) }", "{ Ok(())", "\"", "/*"],
        );
        refused("balance", &["Ok(()) } } mod evil { fn f() { "]);
        // Balanced, but still an item inside the body.
        refused("declare items", &["{ } fn evil() { } { }"]);
    }

    #[test]
    fn empty_broken_and_oversized_replies_are_refused() {
        refused("empty", &["", "  \n ", "// only a comment"]);
        refused("does not parse", &["let = ;", "Ok(1) Ok(2)"]);
        refused("Markdown", &["```rust\nOk(())\n```"]);
        let long = "a(); ".repeat(100_000);
        let many = "a(); ".repeat(2_000);
        let deep = format!("{}{}", "(".repeat(10_000), ")".repeat(10_000));
        let nested = format!("{}{}", "{".repeat(60), "}".repeat(60));
        refused("too long", &[&long, &many, &deep, &nested]);
    }

    #[test]
    fn deep_chains_without_brackets_do_not_overflow_the_stack() {
        for code in [
            format!("Ok({}true)", "!".repeat(3_900)),
            format!("Ok({}x)", "&".repeat(3_900)),
            format!("Ok({}x)", "-".repeat(3_900)),
            format!("Ok(a{})", "+a".repeat(1_900)),
            format!("{}b; Ok(())", "a = ".repeat(1_900)),
            format!("{}Ok(())", "return ".repeat(3_900)),
            format!("Ok({}x)", "|a| ".repeat(1_200)),
            format!("Ok(a{})", ".b()".repeat(1_200)),
            format!("if a {{}} {} Ok(())", "else if a {}".repeat(900)),
            format!(
                "let x: {}u8{} = y; Ok(x)",
                "V<".repeat(1_200),
                ">".repeat(1_200)
            ),
        ] {
            // Accepted or refused, but it returns.
            let _ = run(SIGNATURE, &[], &code);
        }
    }

    #[test]
    fn keep_names_must_be_real_uses() {
        let keep = &["id", "Load"];
        for code in [
            "// id Load\nLoad(); Ok(\"id {id}\".into())",
            "let id = 1; Load(); Ok(())",
            "let mut id = 1; self.Load(); Ok(())",
            "Ok(S { id: 1 }.Load())",
            "'id: loop { Load(); break 'id; } Ok(())",
            "Load(); Ok(format!(\"{{id}}\"))",
            "Load(); Ok(format!(\"{}\", \"{id}\"))",
            "Load(); Ok(format!(\"\\u{1d}\"))",
        ] {
            let why = run(SIGNATURE, keep, code).unwrap_err();
            assert!(why[0].message.contains("`id` is not used"), "{code}");
        }
        for code in [
            "Ok(self.Load(id)?)",
            "Self::Load(); Ok(format!(\"{id:>4}\"))",
            "Load(); Ok(format!(\"{:>id$}\", 1))",
            "Load(); let mut s = String::new(); write!(s, \"{id}\")?; Ok(s)",
            "Load(); tracing::info!(\"user {id}\"); Ok(())",
            "Load(); let _ = id; Ok(())",
            "Ok(Load(S { id }))",
        ] {
            assert!(run(SIGNATURE, keep, code).is_ok(), "{code}");
        }
        assert!(run(SIGNATURE, &["r#type"], "Ok(r#type)").is_ok());
    }

    #[test]
    fn ordinary_bodies_are_accepted() {
        taken(&[
            "let v: Vec<i32> = items.iter().filter(|x| **x > 0).map(|x| x * 2).collect::<Vec<_>>(); Ok(v)",
            "let a = self.Get(id)?; Ok(a)",
            "let r = async move { work().await }.await; r",
            "match x { Some(1) | Some(2) => Ok(()), _ => Err(AppError::internal(\"x\")) }",
            "if !done && !(a != b) && !self.ok { return Ok(!flag); } while !stop {} Ok(x != !y)",
            "Ok(vec![format!(\"{}\", 1), r#\"unsafe extern # include_str! std::process\"#.into()])",
            "// unsafe, extern crate, std::fs::write\nOk(\"unsafe\".to_string())",
            "let s: &'static str = \"a\"; let b = b'#'; 'outer: for x in 0..3 { break 'outer; } Ok(s)",
            "let r#type = self.r#type.clone(); Ok(r#type)",
            "let u = a.union(&b).count(); let union = 1; Ok(u + union)",
            "if matches!(k, Kind::A | Kind::B) { tracing::warn!(\"w\"); } Ok(())",
            "let (a, b) = (f().await, g().await); Ok(serde_json::json!({ \"a\": a?, \"b\": b? }))",
            "tokio::time::sleep(std::time::Duration::from_millis(5)).await; Ok(())",
            "let h = tokio::task::spawn(async { 1 }); Ok(h.await.unwrap_or_default())",
            "let mut m = std::collections::HashMap::<String, i32>::new(); m.insert(\"a\".into(), i32::MAX); Ok(())",
            "Ok(Vec::<u8>::with_capacity(1).len())",
            "Ok(<String as Default>::default())",
            "Ok(::std::string::String::new())",
            "Ok(crate::Models::User::User::new(chrono::Utc::now(), uuid::Uuid::new_v4()))",
            "Ok(rust_decimal::Decimal::new(1, 2) + lower::Make(super::X::Y))",
            "Err(AppError::new(axum::http::StatusCode::NOT_FOUND, \"NotFoundException\", format!(\"{id}\")))",
            "println!(\"a\"); eprintln!(\"b\"); let mut s = String::new(); writeln!(s)?; Ok(s)",
            "{ Ok(()) }",
        ]);
    }

    #[test]
    fn further_bypass_attempts() {
        refused(
            "is not allowed",
            &[
                "Ok(std::<>::process::id())",
                "Ok(tokio::<>::fs::read(\"a\"))",
                "Ok(std::vec::Vec::<u8>::new() > ::tokio::process::id())",
                "r#union!(); Ok(())",
                "async!(1); Ok(())",
                "Ok(std::io::stdin().read_line(&mut s)?)",
                "std::thread::spawn(|| {}); Ok(())",
            ],
        );
        taken(&[
            "'a: loop { break 'a !done; } Ok(())",
            "let std = 1; Ok(std)",
        ]);
        // Only a `use crate::` line of the file makes a lower case root known.
        let mut hole = hole(SIGNATURE, &[]);
        hole.context = vec!["use libc;\nuse std::process;".into()];
        for code in ["libc::getpid(); Ok(())", "process::abort(); Ok(())"] {
            assert!(accept(&hole, &LlmReply { code: code.into() }).is_err());
        }
    }

    #[test]
    fn a_keyword_before_a_leading_path_does_not_hide_it() {
        refused(
            "is not allowed",
            &[
                "return ::std::process::abort();",
                "let c = x as ::std::process::Child; Ok(c)",
                "match ::libc::getpid() { _ => Ok(()) }",
                "for k in ::Sneaky::all() {} Ok(())",
                "Ok(&mut ::libc::environ)",
                "if ::libc::getpid() > 0 {} Ok(())",
                "let f: Box<dyn ::libc::Any> = y; Ok(f)",
                "break ::tokio::fs::read(\"a\")",
            ],
        );
    }

    #[test]
    fn a_full_std_path_after_a_keyword_is_accepted() {
        taken(&[
            "return ::std::result::Result::Ok(::std::string::String::new());",
            "let s = x as ::std::primitive::i64; Ok(s)",
            "match ::std::option::Option::Some(1) { _ => Ok(()) }",
            "let f: Box<dyn ::std::fmt::Display> = y; Ok(f)",
            "for k in ::std::iter::once(1) {} Ok(())",
        ]);
    }

    #[test]
    fn unstable_syntax_does_not_crash_the_tool() {
        for code in [
            "become f();",
            "let box x = y; Ok(x)",
            "let x = do yeet 1; Ok(x)",
            "Ok(try { 1 })",
            "let const { 1 } = x; Ok(())",
            "Ok(x.yield)",
            "Ok(&raw const x)",
            "Ok(gen { yield 1; })",
        ] {
            // Refused here or by the compiler, but it returns.
            let _ = run(SIGNATURE, &[], code);
        }
    }

    /// Row 2713 review, F1: `!` written apart from the macro name, joined
    /// again by an internal arm of `json!`.
    #[test]
    fn a_macro_call_put_together_during_expansion_is_refused() {
        let joined = [
            r#"let mut m = serde_json::Map::new(); serde_json::json!(@object m (include_str) (!("/x") : 1) (!("/x") : 1)); Ok(format!("{m:?}"))"#,
            r#"let mut m = serde_json::Map::new(); serde_json::json!(@object m (env) (!("X") : 1) (!("X") : 1)); Ok(format!("{m:?}"))"#,
            r#"let mut m = serde_json::Map::new(); serde_json::json!(@object m (include) (!("/x") : 1) (!("/x") : 1)); Ok(())"#,
        ];
        refused("`@` found", &joined);
        refused("`serde_json::json!` arguments", &joined);
        // Other spellings and places of the same call.
        refused(
            "`serde_json::json!` arguments",
            &[
                r#"::serde_json::r#json!(@object m (env) (!("X") : 1) (!("X") : 1)); Ok(())"#,
                r#"serde_json::json! { @object m (env) (!("X") : 1) (!("X") : 1) } Ok(())"#,
                r#"Ok(vec![format!("{:?}", serde_json::json!([@object m (env)]))])"#,
            ],
        );
        refused(
            "`serde_json::json!` arguments",
            &[
                r#"Ok(serde_json::json!({ (include_str) (!("/x")) : 1 }))"#,
                r#"Ok(serde_json::json!({ include_str (!("/x")) : 1 }))"#,
                r#"Ok(serde_json::json!({ a: 1 }))"#,
                r#"Ok(serde_json::json!({ ("a"): 1 }))"#,
                r#"Ok(serde_json::json!({ "a" 1 }))"#,
                r#"Ok(serde_json::json!({ "a": 1 "b": 2 }))"#,
                r#"Ok(serde_json::json!({ "a":: std::i32::MAX }))"#,
                r#"Ok(serde_json::json!({ "a": null.x }))"#,
                r#"Ok(serde_json::json!({ "a": {} .len() }))"#,
                r#"Ok(serde_json::json!([true && done]))"#,
                r#"Ok(serde_json::json!([1 2]))"#,
                r#"Ok(serde_json::json!([,]))"#,
                r#"Ok(serde_json::json!(a, b))"#,
                r#"Ok(serde_json::json!(1,))"#,
                r#"Ok(serde_json::json!())"#,
            ],
        );
        refused(
            "is not allowed",
            &[
                "let (a, b) = tokio::join!(f(), g()); Ok(())",
                "tokio::join!(@ {} (include_str) (!(\"/x\"))); Ok(())",
                "tokio::join!(biased; f()); Ok(())",
            ],
        );
    }

    #[test]
    fn a_bang_that_is_no_call_and_no_negation_is_refused() {
        refused(
            "neither",
            &[
                r#"Ok((include_str) !("/x"))"#,
                r#"Ok([env] !("X"))"#,
                r#"Ok(vec![(env) !("X")])"#,
                r#"Ok(format!("{}", (env) !("X")))"#,
                r#"Ok(1 !("X"))"#,
                "Ok(include_str ! x)",
                "Ok(x !)",
                "let x: ! = y; Ok(x)",
                "let f: fn() -> ! = g; Ok(())",
                "let f = || -> ! { loop {} }; Ok(())",
            ],
        );
        refused(
            "`@` found",
            &[
                "match x { n @ 1..=5 => Ok(n), _ => Ok(0) }",
                "Ok(vec![@ 1])",
                "Ok(matches!(x, n @ 1))",
            ],
        );
        taken(&[
            "Ok(!done)",
            "let a = !x; let b = (!y, [!z], -!w, &!v, &mut !u, !!t); Ok(a)",
            "if a > !b || c && !d { return !e; } match !f { _ => !g }",
            "'a: loop { if x { break 'a !(done); } } Ok(x != y)",
            "if x { } !done",
        ]);
    }

    #[test]
    fn macro_arguments_must_have_the_documented_shape() {
        for (name, codes) in [
            (
                "format",
                &[
                    "Ok(format!(x))",
                    "Ok(format!())",
                    "Ok(format!(\"a\" x))",
                    "Ok(format!(\"a\",, x))",
                    "Ok(format!(\"a\"; x))",
                ][..],
            ),
            ("println", &["println!(x); Ok(())"]),
            ("eprintln", &["eprintln!(\"a\" x); Ok(())"]),
            (
                "write",
                &[
                    "write!(s)?; Ok(())",
                    "write!(\"a\")?; Ok(())",
                    "write!(s, x)?; Ok(())",
                ],
            ),
            (
                "writeln",
                &["writeln!(s, x)?; Ok(())", "writeln!()?; Ok(())"],
            ),
            (
                "vec",
                &["Ok(vec![a b])", "Ok(vec![1; 2; 3])", "Ok(vec![, 1])"],
            ),
            (
                "matches",
                &[
                    "Ok(matches!(a))",
                    "Ok(matches!(a, b, c))",
                    "Ok(matches!(a => b))",
                ],
            ),
            (
                "tracing::info",
                &[
                    "tracing::info!(); Ok(())",
                    "tracing::info!(x); Ok(())",
                    "tracing::info!(?x); Ok(())",
                    "tracing::info!(%x, \"a\"); Ok(())",
                    "tracing::info!(a = 1, \"a\"); Ok(())",
                    "tracing::info!(\"a\" = 1); Ok(())",
                    "tracing::info!(target: \"t\", \"a\"); Ok(())",
                    "tracing::info!({ a = 1 }, \"a\"); Ok(())",
                    "tracing::info!(name: \"n\", \"a\"); Ok(())",
                    "tracing::info!(\"a\", ?x); Ok(())",
                ],
            ),
        ] {
            refused(&format!("`{name}!` arguments"), codes);
        }
    }

    #[test]
    fn documented_macro_forms_are_accepted() {
        taken(&[
            "Ok(format!(\"a\"))",
            "Ok(format!(\"{} {b}\", self.a, b = 1,))",
            "Ok(format!(r#\"{:?}\"#, Vec::<(u8, u8)>::new().iter().map(|(a, b)| a + b).count()))",
            "println!(); println!(\"{}\", x); eprintln!(); eprintln!(\"{x}\"); Ok(())",
            "write!(s, \"{}\", 1)?; write!(&mut s, \"a\")?; writeln!(s)?; writeln!(s,)?; writeln!(s, \"{x}\",)?; Ok(s)",
            "let a: Vec<u8> = vec![]; let b = vec![0; n + 1]; let c = vec![1, 2,]; Ok(vec![vec![String::new()]])",
            "Ok(matches!(a.b(), | Some(1..=9) | None if x > 0,))",
            "tracing::trace!(\"a\"); tracing::debug!(\"{x}\"); tracing::info!(\"{} {}\", a, b.len()); tracing::warn!(\"a\",); tracing::error!(\"{e}\", e = err); Ok(())",
            "Ok(serde_json::json!(null))",
            "Ok(serde_json::json!(value))",
            "Ok(serde_json::json!([]))",
            "Ok(serde_json::json!({}))",
            "Ok(serde_json::json!({ \"a\": null, \"b\": [true, false, -1, [x?], { \"c\": self.d.clone() },], \"e\": format!(\"{}\", serde_json::json!([1])), \"f\": !g, }))",
        ]);
    }

    /// Row 2713 review, F5: a block there runs while the compiler checks.
    #[test]
    fn blocks_in_type_and_const_positions_are_refused() {
        refused(
            "type or const position",
            &[
                "let a: [u8; { let mut i = 0; while i < 9 { i += 1; } i }] = [0; 9]; Ok(a)",
                "let a: [u8; loop {}] = y; Ok(a)",
                "let a = [0; { 9 }]; Ok(a)",
                "let a = [0u8; if true { 1 } else { 2 }]; Ok(a)",
                "Ok(<[u8; (9, { loop {} }).0]>::default())",
                "Ok(x as &[u8; match 1 { _ => 1 }])",
                "let a: Foo<{ loop {} }> = y; Ok(a)",
                "let a: Foo<u8, { 3 }> = y; Ok(a)",
                "let a: Foo<Vec<u8>, { 3 }> = y; Ok(a)",
                "let a: Foo<N = { 3 }> = y; Ok(a)",
                "let a: Foo<<u8 as Bar>::Out, { 3 }> = y; Ok(a)",
                "Ok(Foo::<{ loop {} }>::new())",
                "Ok(Foo::<1, { loop {} }>::new())",
                "Ok(vec![[0; { 9 }]])",
            ],
        );
        taken(&[
            "let a = [0u8; 16]; let b = [String::new(), x]; let c: [i32; 2] = [1, 2]; Ok(a)",
            "let v = vec![0; if big { 10 } else { n }]; Ok(v)",
            "let ok = a < b; let s = S { x: 1 }; if a < b && c > d { Ok(1) } else { Ok(2) }",
            "for x in 0..n { if x < 3 { continue; } } while i < n { i += 1; } Ok(i)",
            "let m: HashMap<String, Vec<i32>> = y; let n: Option<u8>= { None }; Ok(m)",
            "match a < b { true => { Ok(1) } false => Ok(2), }",
            "match x { n if n < 3 => { n } _ => { 0 } }",
            "Ok(items.iter().filter(|a| a.n < 3).map(|a| Foo { n: a.n }).collect::<Vec<_>>())",
        ]);
    }

    #[test]
    fn diagnostics_carry_the_symbol_and_every_finding() {
        let why = run(SIGNATURE, &["id"], "unsafe { std::process::abort() }").unwrap_err();
        assert_eq!(why.len(), 3);
        assert!(why.iter().all(|d| d.severity == Severity::Error));
        assert!(why.iter().all(|d| d.symbol.is_some()));
    }

    #[test]
    fn generated_code_may_declare_what_the_writer_declares() {
        for code in [
            "#![allow(dead_code, unused_imports)]\nmod conv_routes;\n#[path = \"Models/User.rs\"]\npub mod User;\n",
            "use crate::conv_runtime::{AppError, AppResult};\nuse axum::http::StatusCode;\n",
            "#[allow(non_camel_case_types, clippy::upper_case_acronyms)]\n#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]\n#[serde(into = \"i32\", try_from = \"i32\")]\npub enum E { #[default] A = 0 }",
            "#[derive(Debug)]\npub struct S { #[serde(rename = \"a\", default = \"S::default_a\", deserialize_with = \"crate::conv_runtime::utc\", skip_serializing_if = \"Option::is_none\")] pub a: i32 }",
            "impl S { pub const N: &str = \"x\"; pub fn f(&self) -> () { unimplemented!(\"BE-X001: {{x}}\") } }",
            "pub trait T: Send + Sync { fn f(&self); }\nstatic L: std::sync::LazyLock<i32> =\n    std::sync::LazyLock::new(|| 0);\n// include_str!(\"x\") in a comment",
        ] {
            if let Err(why) = generated(code) {
                panic!("refused {code:?}: {why}");
            }
        }
    }

    #[test]
    fn generated_code_is_held_to_the_rules_of_a_reply() {
        for code in [
            "fn f() { include_str!(\"/etc/passwd\"); }",
            "fn f() { std::fs::write(\"a\", \"b\"); }",
            "fn f() { let _ = std::env::var(\"HOME\"); }",
            "fn f() { unsafe { } }",
            "extern crate libc;",
            "use std::process::Command;",
            "use libc as Libc;",
            "use crate::a as std;",
            "use axum::*;",
            "macro_rules! m { () => {} }",
            "fn f() { unimplemented!(env!(\"HOME\")) }",
            "fn f() { unimplemented!(\"{}\", std::process::id()) }",
            "fn f() { panic!(\"x\") }",
            "#[path = \"/etc/passwd.rs\"]\nmod x;",
            "#[path = \"../../x.rs\"]\nmod x;",
            "#[path = \"x.txt\"]\nmod x;",
            "#[no_mangle]\nfn f() {}",
            "#[cfg_attr(all(), path = \"/x.rs\")]\nmod x;",
            "#[derive(Debug, evil::Macro)]\nstruct S;",
            "struct S { #[serde(default = \"std::process::abort\")] a: i32 }",
            "struct S { #[serde(with = \"evil\")] a: i32 }",
            "#[allow(unused)] #![doc = include_str!(\"x\")]\nfn f() {}",
            "/// doc\nfn f() {}",
            "// a\rfn f() {}",
            "fn f() { \"\u{202e}\"; }",
            "fn f() {",
        ] {
            assert!(generated(code).is_err(), "taken: {code:?}");
        }
    }
}
