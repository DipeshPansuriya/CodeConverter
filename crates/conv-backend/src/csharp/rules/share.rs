//! The C# facts behind "Before you share this app" (`conv_core::share`): every
//! literal of a file, and the functions that decide who gets in.
//!
//! A decision is told by the words a function uses, so a function that is
//! listed needs reading and one that is not may still decide something.

use std::collections::BTreeSet;

use conv_core::llm::names_secret;
use conv_core::model::{FileIndex, Literal, OutputFile, Setting, SourceFile, SymbolId, SymbolKind};
use tree_sitter::Node;

use super::super::syntax;
use super::{literals, token};

const REFUSES: &str = "answers 401 or 403";
const WHO: &str = "reads the current user, token or role";
const COMPARES: &str = "compares a request value with a fixed value or a secret";
const HASHES: &str = "uses a hash or checks a password";

const STATUS: &[&str] = &[
    "Unauthorized",
    "Forbid",
    "Forbidden",
    "Challenge",
    "UnauthorizedResult",
    "UnauthorizedObjectResult",
    "UnauthorizedHttpResult",
    "ForbidResult",
    "ForbidHttpResult",
    "UnauthorizedAccessException",
    "Status401Unauthorized",
    "Status403Forbidden",
];
const USER: &[&str] = &[
    "Authorization",
    "AuthorizeAsync",
    "ClaimsPrincipal",
    "ClaimTypes",
    "FindFirst",
    "FindFirstValue",
    "HasClaim",
    "Identity",
    "IsAuthenticated",
    "SignInAsync",
    "SignOutAsync",
];
const HASH: &[&str] = &[
    "BCrypt",
    "CheckPasswordAsync",
    "CheckPasswordSignInAsync",
    "ComputeHash",
    "ComputeHashAsync",
    "FixedTimeEquals",
    "HashData",
    "HashPassword",
    "PasswordSignInAsync",
    "Rfc2898DeriveBytes",
    "VerifyHashedPassword",
];
const EQUALS: &[&str] = &["Compare", "CompareOrdinal", "Equals", "SequenceEqual"];

/// More branches than this are not all read.
const BRANCHES: usize = 64;

/// The text between the quotes of each `before"..` of `text`.
fn quoted<'a>(text: &'a str, before: &str) -> Vec<&'a str> {
    text.match_indices(before)
        .filter_map(|(at, _)| text[at + before.len()..].strip_prefix('"'))
        .filter_map(|t| t.split_once('"'))
        .map(|t| t.0)
        .collect()
}

/// The items of each list of texts written after `before`, as they are written
/// between their quotes.
fn listed<'a>(text: &'a str, before: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices(before) {
        let mut rest = &text[at + before.len()..];
        while let Some(item) = rest.strip_prefix('"') {
            let mut escaped = false;
            let end = item.find(|c| {
                let end = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                end
            });
            let Some(end) = end else { break };
            found.push(&item[..end]);
            rest = item[end + 1..].trim_start_matches([',', ' ']);
        }
    }
    found
}

/// A name that can be printed. Anything else may hold a value of the source.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// The settings the written login reads, told from the calls the rules write.
/// None where no login is converted: no signing key is read.
pub(in crate::csharp) fn login_settings(files: &[OutputFile]) -> Vec<Setting> {
    let parts = files.iter().flat_map(|f| &f.parts);
    let text: String = parts.map(|p| p.text.as_str()).collect();
    let keys = quoted(&text, "Key::from_setting(");
    if keys.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<Setting> = Vec::new();
    let mut add = |name: &str, what: &str, missing: &str| {
        let name = match name {
            n if plain_name(n) => n,
            n if n.starts_with("ConnectionStrings:") => "a connection string",
            _ => "a setting",
        };
        if found.iter().all(|s| s.name != name) {
            found.push(Setting {
                name: name.to_owned(),
                what: what.to_owned(),
                missing: missing.to_owned(),
            });
        }
    };
    const STOPS: &str = "the program stops at start and names the setting";
    let form = if text.contains("Encoding::Base64") {
        "the key that signs tokens, written in base64: the same one as the old app, 32 bytes or \
         more and random"
    } else {
        "the key that signs tokens: the same one as the old app, 32 bytes or more and random"
    };
    for name in keys {
        add(name, form, STOPS);
    }
    const OLD: &str = "the key of old password rows, as the C# source writes it (the function list \
                       below names the line)";
    if text.contains("conv_login_setting(\"PasswordHasher:LegacyKey\")") {
        add("PasswordHasher:LegacyKey", OLD, STOPS);
    }
    for name in quoted(&text, "conv_login_setting(") {
        add(name, "a value the token check compares with", STOPS);
    }
    for name in quoted(&text, "crate::conv_auth::setting(") {
        add(
            name,
            OLD,
            "an old password is not judged: that request answers 501 and the log names the setting",
        );
    }
    // Only the lists the rules write to open the database: a text elsewhere is
    // the source's own, or the template of the database module.
    let opened = listed(&text, "conv_db::address(&[");
    let opened = opened.into_iter().chain(listed(&text, ">::new(&["));
    for name in opened.filter(|n| n.starts_with("ConnectionStrings:")) {
        add(
            name,
            "the database",
            "the database the source names as its fallback is used, from the folder you start \
             the program in; where it has no such tables, a request with a token answers 500",
        );
    }
    found
}

/// Every literal of the file; `false` if the parser did not understand all of
/// it. The parser reads only one branch of `#if`, so each branch is read once
/// more on its own, with the others blanked: a value in `#elif` or `#else` is a
/// value of the file.
pub(in crate::csharp) fn source_literals(file: &SourceFile) -> (Vec<Literal>, bool) {
    let Some((mut found, clean)) = read_literals(&file.text) else {
        return (Vec::new(), false);
    };
    let Some(groups) = conditions(&file.text) else {
        return (found, false);
    };
    if groups.is_empty() {
        return (found, clean);
    }
    let total: usize = groups.iter().map(|g| g.branches.len()).sum();
    let mut whole = total <= BRANCHES;
    let branches = groups
        .iter()
        .enumerate()
        .flat_map(|(group, g)| (0..g.branches.len()).map(move |branch| (group, branch)));
    for (group, branch) in branches.take(BRANCHES) {
        let Some((more, clean)) = read_literals(&only(&file.text, &groups, group, branch)) else {
            whole = false;
            continue;
        };
        whole &= clean;
        found.extend(more);
    }
    found.sort_by_key(|l| (l.start, l.end));
    found.dedup_by_key(|l| (l.start, l.end));
    (found, whole)
}

/// The literals of one text, and whether it parsed without an error.
fn read_literals(text: &str) -> Option<(Vec<Literal>, bool)> {
    let tree = syntax::parse(text)?;
    let root = tree.root_node();
    Some((literals::all(text, root)?, !root.has_error()))
}

/// One `#if` to its `#endif`.
struct Condition {
    /// The bytes of each branch, without the directive lines.
    branches: Vec<std::ops::Range<usize>>,
    /// The group and branch this one stands in.
    inside: Option<(usize, usize)>,
    /// The bytes of the directive lines.
    lines: Vec<std::ops::Range<usize>>,
}

/// The conditional groups of the file; `None` if they do not pair up.
fn conditions(text: &str) -> Option<Vec<Condition>> {
    let mut groups: Vec<Condition> = Vec::new();
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        let word = line
            .trim_start_matches('\u{feff}')
            .trim_start()
            .strip_prefix('#')
            .map(|rest| {
                let rest = rest.trim_start();
                let end = rest.find(|c: char| !c.is_ascii_alphabetic());
                &rest[..end.unwrap_or(rest.len())]
            });
        match word {
            Some("if") => {
                open.push((groups.len(), next));
                groups.push(Condition {
                    branches: Vec::new(),
                    inside: None,
                    lines: std::iter::once(at..next).collect(),
                });
                let outer = open.len().checked_sub(2).map(|i| open[i].0);
                if let Some(outer) = outer {
                    let branch = groups[outer].branches.len();
                    groups.last_mut()?.inside = Some((outer, branch));
                }
            }
            Some(word @ ("elif" | "else" | "endif")) => {
                let (group, from) = open.pop()?;
                groups[group].branches.push(from..at);
                groups[group].lines.push(at..next);
                if word != "endif" {
                    open.push((group, next));
                }
            }
            _ => {}
        }
        at = next;
    }
    open.is_empty().then_some(groups)
}

/// The text with one branch chosen, with every branch around it, and the first
/// branch of every other group. What is not chosen is spaces, so every byte
/// keeps its place.
fn only(text: &str, groups: &[Condition], group: usize, branch: usize) -> String {
    let mut chosen = vec![0; groups.len()];
    let mut at = Some((group, branch));
    while let Some((group, branch)) = at {
        chosen[group] = branch;
        at = groups[group].inside;
    }
    let mut bytes = text.as_bytes().to_vec();
    for (group, condition) in groups.iter().enumerate() {
        let others = condition
            .branches
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != chosen[group])
            .map(|(_, range)| range);
        for range in others.chain(&condition.lines) {
            for byte in &mut bytes[range.clone()] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b' ';
                }
            }
        }
    }
    // Only whole lines are blanked, so the text stays UTF-8.
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The functions of the file that decide access, with what each does.
pub(in crate::csharp) fn access_decisions(
    file: &SourceFile,
    index: &FileIndex,
) -> Vec<(SymbolId, String)> {
    let Some(tree) = syntax::parse(&file.text) else {
        return Vec::new();
    };
    let root = tree.root_node();
    let text = file.text.as_str();
    let constants = constants(text, root);
    let function = |kind| {
        matches!(
            kind,
            SymbolKind::Constructor
                | SymbolKind::Method
                | SymbolKind::Function
                | SymbolKind::Accessor
                | SymbolKind::Endpoint
        )
    };
    index
        .symbols
        .iter()
        .filter(|s| function(s.kind))
        .filter_map(|s| {
            let node = root.descendant_for_byte_range(s.span.start_byte, s.span.end_byte)?;
            let found = decides(text, node, &constants);
            (!found.is_empty()).then(|| {
                let why: Vec<&str> = found.into_iter().collect();
                let note = key_not_copied(text, node).unwrap_or_default();
                (s.id.clone(), why.join("; ") + &note)
            })
        })
        .collect()
}

/// For the check of a known hasher: the new code does not hold the key the
/// source writes, and the user must give it.
fn key_not_copied(text: &str, method: Node<'_>) -> Option<String> {
    let mut class = method;
    while class.kind() != "class_declaration" {
        class = class.parent()?;
    }
    let (check, line) = token::old_key(text, class)?;
    let name = method.child_by_field_name("name")?;
    (of(text, name) == check).then(|| {
        format!(
            "; a key is written at line {line} of this file and is not copied: old passwords \
             are refused until `PasswordHasher:LegacyKey` holds it"
        )
    })
}

/// `node` and all below it, in the order of the source.
fn below(node: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut work = vec![node];
    while let Some(node) = work.pop() {
        found.push(node);
        let children: Vec<Node<'_>> = node.children(&mut node.walk()).collect();
        work.extend(children.into_iter().rev());
    }
    found
}

fn of<'a>(text: &'a str, node: Node<'_>) -> &'a str {
    text.get(node.byte_range()).unwrap_or("")
}

/// The names of the file that stand for a value fixed in the code.
fn constants<'a>(text: &'a str, root: Node<'_>) -> BTreeSet<&'a str> {
    below(root)
        .into_iter()
        .filter(|n| n.kind() == "variable_declarator")
        .filter(|n| {
            let declaration = n.parent().and_then(|p| p.parent());
            declaration.is_some_and(|d| {
                let head = of(text, d).split('=').next().unwrap_or("");
                head.split_whitespace()
                    .any(|w| matches!(w, "const" | "readonly"))
            })
        })
        .filter_map(|n| n.child_by_field_name("name"))
        .map(|n| of(text, n))
        .collect()
}

/// A token or a role, by the name: `refreshToken`, `UserRoles`.
fn about_who(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let cancel = lower.contains("cancel");
    !cancel
        && ["token", "role", "claim", "currentuser"]
            .iter()
            .any(|w| lower.contains(w))
}

/// Text with a letter or a digit, or a number of at least four digits.
fn fixed_literal(text: &str, node: Node<'_>) -> bool {
    let written = of(text, node);
    match node.kind() {
        "string_literal" | "verbatim_string_literal" | "raw_string_literal" => {
            written.chars().any(char::is_alphanumeric)
        }
        "integer_literal" => written.len() >= 4,
        _ => false,
    }
}

/// What one side of a comparison is.
#[derive(Default)]
struct Side {
    request: bool,
    fixed: bool,
    secret: bool,
    empty: bool,
}

fn side(text: &str, node: Node<'_>, request: &BTreeSet<&str>, constants: &BTreeSet<&str>) -> Side {
    let mut side = Side {
        empty: matches!(of(text, node), "null" | "\"\"" | "default" | "string.Empty"),
        ..Side::default()
    };
    for node in below(node) {
        side.fixed |= fixed_literal(text, node);
        if node.kind() == "identifier" {
            let name = of(text, node);
            side.request |= request.contains(name);
            side.fixed |= constants.contains(name);
            side.secret |= names_secret(&[name.to_owned()]);
        }
    }
    side
}

fn decides(text: &str, function: Node<'_>, constants: &BTreeSet<&str>) -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    let nodes = below(function);
    // The parameters, `Request`, and the locals made from them.
    let mut request: BTreeSet<&str> = BTreeSet::from(["Request"]);
    for node in &nodes {
        match node.kind() {
            "parameter" => {
                if let Some(name) = node.child_by_field_name("name") {
                    request.insert(of(text, name));
                }
            }
            "variable_declarator" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let made = below(*node).into_iter().any(|n| {
                        n.id() != name.id()
                            && n.kind() == "identifier"
                            && request.contains(of(text, n))
                    });
                    if made {
                        request.insert(of(text, name));
                    }
                }
            }
            _ => {}
        }
    }
    let side = |node| side(text, node, &request, constants);
    let compared = |a: &Side, b: &Side| {
        !a.empty
            && !b.empty
            && (a.secret && (b.fixed || b.request)
                || b.secret && (a.fixed || a.request)
                || a.fixed && b.request
                || b.fixed && a.request)
    };
    for &node in &nodes {
        let written = of(text, node);
        match node.kind() {
            "identifier" => {
                if STATUS.contains(&written) {
                    found.insert(REFUSES);
                }
                if USER.contains(&written) || about_who(written) {
                    found.insert(WHO);
                }
                if HASH.contains(&written) {
                    found.insert(HASHES);
                }
            }
            "integer_literal" if matches!(written, "401" | "403") => {
                found.insert(REFUSES);
            }
            "member_access_expression" => {
                if written == "HttpContext.User" || written.starts_with("User.") {
                    found.insert(WHO);
                }
            }
            "binary_expression" => {
                let equality = node
                    .child_by_field_name("operator")
                    .is_some_and(|o| matches!(of(text, o), "==" | "!="));
                if let (true, Some(left), Some(right)) = (
                    equality,
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) && compared(&side(left), &side(right))
                {
                    found.insert(COMPARES);
                }
            }
            "invocation_expression" => {
                let called = node.child_by_field_name("function");
                let name = called.and_then(|f| f.child_by_field_name("name"));
                if name.is_some_and(|n| EQUALS.contains(&of(text, n))) {
                    // The receiver and the arguments, each a side.
                    let receiver = called.and_then(|f| f.child_by_field_name("expression"));
                    let arguments = node.child_by_field_name("arguments");
                    let sides: Vec<Side> = receiver
                        .into_iter()
                        .chain(
                            arguments
                                .iter()
                                .flat_map(|a| a.named_children(&mut a.walk()).collect::<Vec<_>>()),
                        )
                        .map(side)
                        .collect();
                    let any = sides
                        .iter()
                        .enumerate()
                        .any(|(i, a)| sides.iter().skip(i + 1).any(|b| compared(a, b)));
                    if any {
                        found.insert(COMPARES);
                    }
                }
            }
            // `code is "x"`, `switch (code) { case "x":`.
            "is_pattern_expression" | "switch_statement" | "switch_expression" => {
                let of_request = node
                    .named_child(0)
                    .is_some_and(|n| side(n).request || side(n).secret);
                if of_request
                    && below(node)
                        .into_iter()
                        .skip(1)
                        .any(|n| fixed_literal(text, n))
                {
                    found.insert(COMPARES);
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use conv_core::convert::Converter;

    use super::*;
    use crate::csharp::CSharp;

    fn listed(body: &str) -> Vec<(String, String)> {
        let source = format!(
            "namespace S;\npublic class C\n{{\n    private const string Code = \"made-up-1\";\n{body}\n}}\n"
        );
        let file = SourceFile::new("C.cs", source);
        let index = CSharp.index(&file).value;
        access_decisions(&file, &index)
            .into_iter()
            .map(|(id, why)| {
                let name = id.0.rsplit_once('#').unwrap().1;
                (name.rsplit_once('~').unwrap().0.to_owned(), why)
            })
            .collect()
    }

    #[test]
    fn functions_that_decide_access_are_found_and_others_are_not() {
        for (body, why) in [
            ("object M() { return Unauthorized(); }", REFUSES),
            ("object M() { return StatusCode(403); }", REFUSES),
            ("string M() { return User.Identity.Name; }", WHO),
            ("bool M(string role) { return role.Length > 0; }", WHO),
            (
                "bool M(string key) { return key == \"made-up-2\"; }",
                COMPARES,
            ),
            ("bool M(string given) { return given != Code; }", COMPARES),
            (
                "bool M(string given) { return string.Equals(given, \"x1\"); }",
                COMPARES,
            ),
            (
                "bool M() { var h = Request.Headers[\"X\"]; return h == \"made-up\"; }",
                COMPARES,
            ),
            (
                "int M(string a) { switch (a) { case \"root\": return 1; } return 0; }",
                COMPARES,
            ),
            ("byte[] M(byte[] a) { return SHA256.HashData(a); }", HASHES),
        ] {
            let found = listed(body);
            assert!(
                found.iter().any(|(n, w)| n == "C.M" && w.contains(why)),
                "{body}: {found:?}"
            );
        }
        for body in [
            "int M(int a) { return a + 1; }",
            "bool M(string name) { return name == null || name == \"\"; }",
            "bool M(int id) { return id == 0; }",
            "int M(CancellationToken cancellationToken) { return 1; }",
        ] {
            assert_eq!(listed(body), [], "{body}");
        }
    }

    #[test]
    fn every_branch_of_a_condition_is_read() {
        let read = |text: &str| {
            let (found, whole) = source_literals(&SourceFile::new("B.cs", text));
            let values: Vec<String> = found.into_iter().filter_map(|l| l.value).collect();
            (values, whole)
        };
        let member = "class C {\n#if A\n  string a = \"Q1\";\n#elif B\n  string b = \"Q2\";\n#else\n  string c = \"Q3\";\n#endif\n}\n";
        let nested = "class C { void M() {\n#if A\n#else\n#if B\n#else\n  var apiKey = \"Q3\";\n#endif\n#endif\n} }\n";
        let top = "#if DEBUG\nvar a = \"Q1\";\n#else\nvar b = \"Q3\";\n#endif\n";
        let split = "class C { void M() {\n  var k =\n#if A\n    \"Q1\";\n#else\n    \"Q3\";\n#endif\n} }\n";
        for text in [member, nested, top, split] {
            let (values, whole) = read(text);
            assert!(
                values.iter().any(|v| v.contains("Q3")),
                "{text}: {values:?}"
            );
            assert!(whole, "{text}");
        }
        // Text that is not C# cannot be read, and is said to be so.
        for text in [
            "class C {\n#if A\n#else\n the password is hunter2 ((\n#endif\n}\n",
            "class C {\n#if A\n}\n",
            "class C {\n#else\n}\n",
        ] {
            assert!(!read(text).1, "{text}");
        }
    }

    #[test]
    fn literals_are_read_with_the_names_around_them() {
        let file = SourceFile::new(
            "C.cs",
            "var password = \"made-up\"; var t = $\"Bearer made-up {1}\";",
        );
        let (found, whole) = source_literals(&file);
        assert!(whole);
        assert!(
            found.iter().any(|l| l.value.as_deref() == Some("made-up")
                && l.names.iter().any(|n| n == "password"))
        );
        assert!(
            found
                .iter()
                .any(|l| l.value.as_deref() == Some("Bearer made-up "))
        );
        assert!(!source_literals(&SourceFile::new("B.cs", "class {{{")).1);
    }

    /// The names listed for the texts of `body` that stand in `written`.
    fn listed_as(body: &str, written: &str) -> Vec<Option<String>> {
        let source = format!("class C {{ void M() {{ {body} }} }}");
        let (literals, whole) = source_literals(&SourceFile::new("C.cs", source));
        assert!(whole);
        conv_core::share::Values::new(literals)
            .written("src/a.rs", written)
            .into_iter()
            .map(|w| w.name)
            .collect()
    }

    #[test]
    fn a_kind_given_to_a_setting_does_not_name_the_texts_beside_it() {
        // `Type` says what kind of scheme it is, not that "Bearer" is a key.
        let scheme = "x.Add(\"Bearer\", new Scheme { Name = \"Authorization\", \
                      Type = SecuritySchemeType.ApiKey });";
        let written = "let a = \"Bearer\"; let b = \"Authorization\";";
        assert_eq!(listed_as(scheme, written), []);
        // The model still gets none of them: nothing is shown that was hidden.
        let source = format!("class C {{ void M() {{ {scheme} }} }}");
        let (literals, _) = source_literals(&SourceFile::new("C.cs", source));
        assert!(
            literals.iter().all(conv_core::llm::is_hidden),
            "{literals:?}"
        );
        // A name that does name the text is listed as before.
        let named = |n: &str| vec![Some(n.to_owned())];
        for (body, name) in [
            ("var apiKey = \"made-up-text\";", "apiKey"),
            ("x.Set(SecretType.ApiKey, \"made-up-text\");", "ApiKey"),
            ("x.ApiKey = \"made-up-text\";", "ApiKey"),
            (
                "var o = new O { Mode = AuthType.Password, Password = \"made-up-text\" };",
                "Password",
            ),
        ] {
            assert_eq!(
                listed_as(body, "f(\"made-up-text\")"),
                named(name),
                "{body}"
            );
        }
    }
}

#[cfg(test)]
mod setting_tests {
    use conv_core::model::OutputFile;

    fn written(text: &str) -> Vec<OutputFile> {
        let file = serde_json::json!({"path": "src/conv_routes.rs", "parts": [{"text": text}]});
        vec![serde_json::from_value(file).unwrap()]
    }

    /// Row 2914: each setting the written login reads, by name.
    #[test]
    fn the_settings_of_the_written_login_are_named() {
        let text = r#"
fn conv_login_setting(name: &str) -> String {
let value = conv_login_setting("Jwt:SigningKey");
let key = crate::conv_auth::Key::from_setting("Jwt:SigningKey", Some(&value), e);
options.issuer = Some(conv_login_setting("Jwt:Issuer"));
options.audience = Some("fixed".to_owned());
let context = crate::conv_db::Context::<()>::new(&["ConnectionStrings:Shop", "Shop_X"], Some("Data Source=a.db"));
let conv_key = crate::conv_auth::setting("PasswordHasher:LegacyKey").ok();
"#;
        let found = super::login_settings(&written(text));
        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Jwt:SigningKey",
                "Jwt:Issuer",
                "PasswordHasher:LegacyKey",
                "ConnectionStrings:Shop"
            ]
        );
        assert!(found[0].missing.contains("stops at start"), "{found:?}");
        assert!(found[2].missing.contains("501"), "{found:?}");
        // No value of a setting is taken over.
        assert!(!format!("{found:?}").contains("a.db"), "{found:?}");
        // A project without converted login needs none.
        let plain = r#"new(&["ConnectionStrings:Shop"], None)"#;
        assert!(super::login_settings(&written(plain)).is_empty());
    }

    /// Row 2914, P1: the database module of the written app builds a name from
    /// a template. That is not a setting.
    #[test]
    fn a_template_of_the_database_module_is_no_setting() {
        let text = r#"
let key = crate::conv_auth::Key::from_setting("Jwt:SigningKey", None, e);
address(&[&format!("ConnectionStrings:{name}")], fallback)
let context = crate::conv_db::Context::<()>::new(&["Old_Shop", "ConnectionStrings:Shop"], None);
match crate::conv_db::address(&["ConnectionStrings:Kind"], None) {
"#;
        let names = names(text);
        assert_eq!(
            names,
            [
                "Jwt:SigningKey",
                "ConnectionStrings:Kind",
                "ConnectionStrings:Shop"
            ]
        );
    }

    /// Row 2914, P2: a text of the source is not a setting name, and a name
    /// that is not a plain one is not printed, in whole or in part.
    #[test]
    fn a_text_of_the_source_is_not_printed_as_a_setting() {
        let text = r#"
let key = crate::conv_auth::Key::from_setting("Jwt:SigningKey", None, e);
let a = "ConnectionStrings:Server=x;Password=made-up-1".to_owned();
let b = conv_login_setting("Jwt:Issuer;Password=made-up-2");
let c = crate::conv_db::Context::<()>::new(&["ConnectionStrings:Shop;Password=made-up-3"], None);
let d = crate::conv_db::Context::<()>::new(&["ConnectionStrings:a\";Password=made-up-4"], None);
"#;
        let found = super::login_settings(&written(text));
        assert!(!format!("{found:?}").contains("made-up"), "{found:?}");
        assert_eq!(
            names(text),
            ["Jwt:SigningKey", "a setting", "a connection string"]
        );
    }

    fn names(text: &str) -> Vec<String> {
        let found = super::login_settings(&written(text));
        found.into_iter().map(|s| s.name).collect()
    }
}
