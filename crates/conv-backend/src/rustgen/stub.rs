//! The stub of a function that is not converted (rule book section 4).

use conv_core::model::{SourceFile, Span, Symbol};

/// Bidirectional controls and lone CR make rustc refuse a file.
pub(super) fn clean(line: &str) -> String {
    line.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => c.escape_unicode().to_string(),
            _ => c.to_string(),
        })
        .collect()
}

/// Where a symbol comes from: the first line of a stub made without the source.
pub(super) fn origin(code: &str, path: &str, symbol: &Symbol) -> String {
    format!(
        "// {code}: not converted. source: {}:{}-{}\n",
        clean(path).replace('\n', " "),
        symbol.span.start_line,
        symbol.span.end_line
    )
}

/// Source lines without the indentation they all share after the first one.
fn dedented(source: &str) -> Vec<&str> {
    let lines: Vec<&str> = source
        .split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    let mut common: Option<&str> = None;
    for line in lines.iter().skip(1).filter(|l| !l.trim().is_empty()) {
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        let shared = common.map_or(indent.len(), |c| {
            c.bytes()
                .zip(indent.bytes())
                .take_while(|(a, b)| a == b)
                .count()
        });
        common = Some(&indent[..shared]);
    }
    let common = common.unwrap_or("");
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| match i {
            0 => *l,
            _ => l.strip_prefix(common).unwrap_or(l.trim_start()),
        })
        .collect()
}

/// A compiling stub: `signature` (with its attribute lines, without `{`),
/// `body` as comments and `unimplemented!`. `body` is the source of the function
/// as the converter lets the output hold it: without its string literals. `code` is the cause (`BE-X001`
/// to `BE-X012`), `what` the source name such as `UserService.Report`, `span`
/// the symbol in `file`, `indent` the spaces before the signature. The result
/// ends with a newline and fits `Part::stub`.
pub fn stub(
    code: &str,
    signature: &str,
    what: &str,
    file: &SourceFile,
    span: &Span,
    body: &str,
    indent: usize,
) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    let mut lines = signature.trim_end().lines().peekable();
    while let Some(line) = lines.next() {
        let open = if lines.peek().is_none() { " {" } else { "" };
        out.push_str(&format!("{pad}{line}{open}\n"));
    }
    out.push_str(&format!(
        "{pad}    // {code}: not converted. source: {}:{}-{}\n",
        clean(&file.path).replace('\n', " "),
        span.start_line,
        span.end_line
    ));
    for line in dedented(body) {
        let line = format!("{pad}    // | {}", clean(line));
        out.push_str(line.trim_end());
        out.push('\n');
    }
    let message = format!("{code}: {} not converted", clean(what));
    let message = format!("{message:?}").replace('{', "{{").replace('}', "}}");
    out.push_str(&format!("{pad}    unimplemented!({message})\n{pad}}}\n"));
    out
}
