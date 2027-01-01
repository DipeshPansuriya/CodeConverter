//! The only way C# text reaches the output: a parsed node, its decoded value,
//! and that value written again as Rust. Nothing here copies source text into
//! code.

use tree_sitter::{Node, Parser, Tree};

/// Whether the parameter extends its type: `this` read from the tree, however
/// it is written. Every check of a name a project may take asks this.
pub(super) fn takes_this(parameter: Node<'_>, source: &str) -> bool {
    let mut cursor = parameter.walk();
    parameter
        .children(&mut cursor)
        .any(|c| c.kind() == "modifier" && source.get(c.byte_range()) == Some("this"))
}

/// Text rustc refuses, or shows in another order than it reads.
fn hidden(c: char) -> bool {
    matches!(
        c,
        '\r' | '\n' | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// The inside of a `"..."`, with only the escapes C# and Rust share. A bare
/// quote means it is not the inside of one literal.
pub(super) fn decoded(inner: &str) -> Option<String> {
    let mut chars = inner.chars();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        value.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                same @ ('\\' | '"') => same,
                _ => return None,
            },
            '"' => return None,
            c if hidden(c) => return None,
            c => c,
        });
    }
    Some(value)
}

pub(super) fn source<'a>(node: Node<'_>, text: &'a str) -> &'a str {
    text.get(node.byte_range()).unwrap_or("")
}

/// The value of a plain `"..."` node; `None` for every other node.
pub(super) fn string_value(node: Node<'_>, text: &str) -> Option<String> {
    if node.kind() != "string_literal" || node.has_error() {
        return None;
    }
    decoded(source(node, text).strip_prefix('"')?.strip_suffix('"')?)
}

/// A Rust string literal of the value.
pub(super) fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

/// A literal is one token with its exact text: what is inside it is never
/// split, trimmed or joined.
const LITERALS: &[&str] = &[
    "string_literal",
    "verbatim_string_literal",
    "raw_string_literal",
    "interpolated_string_expression",
    "character_literal",
];

/// A character C# drops from a name, so that two texts are one name.
fn dropped(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{180e}'
            | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}'
    )
}

/// A name or a type as C# reads it: no `@` and none of the characters it drops.
pub(super) fn bare(name: &str) -> String {
    name.chars().filter(|c| *c != '@' && !dropped(*c)).collect()
}

/// The ranges of the comments and literals of a text: what is in them is not
/// code.
pub(super) fn not_code(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let Some(tree) = parse(text) else {
        return out;
    };
    let mut work = vec![tree.root_node()];
    while let Some(node) = work.pop() {
        if node.kind().ends_with("comment") || LITERALS.contains(&node.kind()) {
            out.push(node.byte_range());
            continue;
        }
        let mut at = node.walk();
        work.extend(node.children(&mut at));
    }
    out
}

/// Whether the file may write a name with a unicode escape or with such a
/// character, outside its literals and comments. Names are compared as they
/// are written, so a project that does this is not judged.
pub(super) fn disguised(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}');
    if !(text.contains("\\u") || text.contains("\\U") || text.contains(dropped)) {
        return false;
    }
    let Some(tree) = parse(text) else {
        return true;
    };
    let mut bytes = text.as_bytes().to_vec();
    let mut work = vec![tree.root_node()];
    while let Some(node) = work.pop() {
        let kind = node.kind();
        let quoted = kind.ends_with("comment")
            || kind.ends_with("_content")
            || matches!(
                kind,
                "string_literal"
                    | "verbatim_string_literal"
                    | "raw_string_literal"
                    | "character_literal"
                    | "escape_sequence"
                    | "preproc_arg"
                    | "preproc_region"
                    | "preproc_endregion"
            );
        if quoted {
            bytes[node.byte_range()].fill(b' ');
            continue;
        }
        let mut at = node.walk();
        work.extend(node.children(&mut at));
    }
    let code = String::from_utf8_lossy(&bytes);
    code.contains("\\u") || code.contains("\\U") || code.contains(dropped)
}

/// The tokens under a node, each with its line. Comments and white space are
/// not tokens.
pub(super) fn tokens<'a>(node: Node<'_>, text: &'a str) -> Vec<(&'a str, usize)> {
    let mut out = Vec::new();
    let mut work = vec![node];
    while let Some(node) = work.pop() {
        if node.kind().ends_with("comment") {
            continue;
        }
        if node.child_count() == 0 || LITERALS.contains(&node.kind()) {
            let token = source(node, text);
            if !token.is_empty() {
                out.push((token, node.start_position().row + 1));
            }
            continue;
        }
        let mut at = node.walk();
        let mut below: Vec<_> = node.children(&mut at).collect();
        below.reverse();
        work.extend(below);
    }
    out
}

/// The tokens under a node written one way: two of them are one space apart
/// only where writing them together would read as something else. Two nodes
/// with the same text here are the same program.
pub(super) fn canonical(node: Node<'_>, text: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '@';
    let mut out = String::new();
    for (token, _) in tokens(node, text) {
        if let (Some(last), Some(first)) = (out.chars().next_back(), token.chars().next())
            && (word(last) && word(first) || last == first && "+-&|=?:".contains(first))
        {
            out.push(' ');
        }
        out.push_str(token);
    }
    out
}

/// [`canonical`] for an attribute list the index holds as text.
pub(super) fn canonical_attributes(list: &str) -> Option<String> {
    let text = format!("{list}\nclass C {{}}\n");
    let tree = parse(&text)?;
    (!tree.root_node().has_error()).then_some(())?;
    let class = tree.root_node().named_child(0)?;
    Some(canonical(class.named_child(0)?, &text))
}

/// The tokens of a whole text that parses, each with its line.
pub(super) fn code(text: &str) -> Option<Vec<(String, usize)>> {
    let tree = parse(text)?;
    (!tree.root_node().has_error()).then_some(())?;
    let found = tokens(tree.root_node(), text);
    Some(
        found
            .into_iter()
            .map(|(t, at)| (t.to_owned(), at))
            .collect(),
    )
}

/// What the `__` names of `shape` stand for in `code`, if `code` is that shape.
/// `"__name"` stands for a plain string literal without escapes, and gives what
/// is inside it.
pub(super) fn shaped(
    code: &[(String, usize)],
    shape: &str,
) -> Option<std::collections::BTreeMap<String, (String, usize)>> {
    let shape = self::code(shape)?;
    (shape.len() == code.len()).then_some(())?;
    let mut names = std::collections::BTreeMap::<String, (String, usize)>::new();
    for ((wanted, _), (found, line)) in shape.into_iter().zip(code) {
        let inside = |t: &str| {
            t.strip_prefix('"')
                .and_then(|t| t.strip_suffix('"'))
                .map(str::to_owned)
        };
        let (name, found) = match inside(&wanted).filter(|n| n.starts_with("__")) {
            Some(name) => (name, inside(found).filter(|t| !t.contains(['\\', '"']))?),
            None if wanted.starts_with("__") => (wanted, found.clone()),
            None if wanted == *found => continue,
            None => return None,
        };
        if names.entry(name).or_insert((found.clone(), *line)).0 != found {
            return None;
        }
    }
    Some(names)
}

/// The operator of a prefix or postfix expression: its token, not its text.
pub(super) fn operator_token<'t>(node: Node<'t>) -> &'t str {
    (0..node.child_count())
        .filter_map(|i| node.child(i))
        .find(|c| !c.is_named())
        .map_or("", |c| c.kind())
}

pub(super) fn parse(text: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .ok()?;
    parser.parse(text, None)
}

/// `read` on the node of an expression the index holds as text, such as a
/// default value. `None` unless the whole text is that one expression.
pub(super) fn with_expression<T>(
    written: &str,
    read: impl FnOnce(Node<'_>, &str) -> Option<T>,
) -> Option<T> {
    let written = written.trim();
    let before = "class C { object x =\n";
    let text = format!("{before}{written}\n; }}\n");
    let tree = parse(&text)?;
    if tree.root_node().has_error() {
        return None;
    }
    let (start, end) = (before.len(), before.len() + written.len());
    let mut node = tree.root_node().descendant_for_byte_range(start, end)?;
    if node.start_byte() != start || node.end_byte() != end {
        return None;
    }
    // The outermost node of exactly this text.
    while let Some(above) = node
        .parent()
        .filter(|p| p.start_byte() == start && p.end_byte() == end)
    {
        node = above;
    }
    read(node, &text)
}

/// The last part of a name such as `global::A.B<C>`, without `@`.
fn last_name<'a>(mut node: Node<'_>, text: &'a str) -> &'a str {
    while matches!(
        node.kind(),
        "qualified_name" | "alias_qualified_name" | "generic_name"
    ) {
        let next = match node.kind() {
            "generic_name" => node.named_child(0),
            _ => node.child_by_field_name("name"),
        };
        let Some(next) = next else { break };
        node = next;
    }
    let name = source(node, text);
    name.strip_prefix('@').unwrap_or(name)
}

/// The name of an `attribute` node, without namespace and `Attribute`.
pub(super) fn attribute_name<'a>(node: Node<'_>, text: &'a str) -> &'a str {
    let name = node
        .child_by_field_name("name")
        .map_or("", |n| last_name(n, text));
    name.strip_suffix("Attribute").unwrap_or(name)
}

/// One argument of an attribute.
pub(super) struct Argument {
    /// `X` of `X = value` or `X: value`.
    pub(super) name: Option<String>,
    /// The value, if it is a plain string literal.
    pub(super) value: Option<String>,
    /// The value as written, to compare with known words only.
    pub(super) written: String,
}

/// Every attribute of a `[..]` list the index holds as text, with its
/// arguments. A list the parser does not understand is one attribute `?`, which
/// no list of harmless names holds.
pub(super) fn attributes(list: &str) -> Vec<(String, Vec<Argument>)> {
    let unknown = || vec![("?".to_owned(), Vec::new())];
    let text = format!("{list}\nclass C {{ }}\n");
    let Some(tree) = parse(&text).filter(|t| !t.root_node().has_error()) else {
        return unknown();
    };
    let mut found = Vec::new();
    let mut work = vec![tree.root_node()];
    while let Some(node) = work.pop() {
        if node.kind() == "attribute" {
            let mut arguments = Vec::new();
            let mut cursor = node.walk();
            let list = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "attribute_argument_list");
            if let Some(list) = list {
                let mut cursor = list.walk();
                for one in list
                    .named_children(&mut cursor)
                    .filter(|c| c.kind() == "attribute_argument")
                {
                    arguments.push(argument(one, &text));
                }
            }
            found.push((
                node.start_byte(),
                attribute_name(node, &text).to_owned(),
                arguments,
            ));
        } else {
            let mut cursor = node.walk();
            work.extend(node.named_children(&mut cursor));
        }
    }
    if found.is_empty() {
        return unknown();
    }
    found.sort_by_key(|(at, ..)| *at);
    found
        .into_iter()
        .map(|(_, name, arguments)| (name, arguments))
        .collect()
}

fn argument(node: Node<'_>, text: &str) -> Argument {
    let mut cursor = node.walk();
    let parts: Vec<Node<'_>> = node
        .named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect();
    let (mut name, mut value) = match parts.as_slice() {
        [value] => (None, Some(*value)),
        [name, value] => (Some(*name), Some(*value)),
        _ => (None, None),
    };
    if let Some(assignment) = value.filter(|v| v.kind() == "assignment_expression") {
        name = assignment.child_by_field_name("left");
        value = assignment.child_by_field_name("right");
    }
    Argument {
        name: name.map(|n| {
            let written = source(n, text).trim_end_matches([':', '=']);
            written.trim().trim_start_matches('@').to_owned()
        }),
        value: value.and_then(|v| string_value(v, text)),
        written: value.map_or("", |v| source(v, text)).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{canonical, parse};

    fn one(code: &str) -> String {
        let text = format!("class C {{ void M() {{ {code} }} }}");
        let tree = parse(&text).expect("tree");
        canonical(tree.root_node(), &text)
    }

    #[test]
    fn code_is_compared_by_its_tokens() {
        assert_eq!(one("x = new A ( );"), one("x=/* c */new\nA();"));
        assert_ne!(one("x = new A();"), one("x = newA();"));
        assert_ne!(one("x = + +y;"), one("x = ++y;"));
        for (a, b) in [
            (r#""a b""#, r#""ab""#),
            (r#"@"a b""#, r#"@"ab""#),
            (r#"$"a {y} b""#, r#"$"a {y}b""#),
            (r#"""" a b """"#, r#"""" ab """"#),
            (r#""a\tb""#, r#""a\nb""#),
            ("' '", "'x'"),
        ] {
            assert_ne!(one(&format!("x = {a};")), one(&format!("x = {b};")), "{a}");
        }
        assert!(one(r#"x = "// no comment";"#).contains(r#""// no comment""#));
    }
}
