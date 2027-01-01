//! What is true of the written app before it is shared: which secrets of the
//! source are in `src/`, and no such value in what the tool says about it.
//!
//! The values are the literals of the source, as the converter reads them. The
//! list names places, never a value.

use std::collections::BTreeSet;

use crate::llm::{hide_quoted, is_hidden, is_secret, names_secret, replace_word, strings, words};
use crate::model::{Literal, LiteralKind, WrittenSecret};

/// From this length a value is taken out wherever it stands; a shorter one
/// only as a whole word or a whole literal, or it would be found everywhere.
const ANYWHERE: usize = 8;
/// What stands in a message in place of a hidden value.
const HIDDEN: &str = "<hidden>";

struct Value {
    /// The value, and as it can be written inside a Rust literal; longest first.
    forms: Vec<String>,
    number: bool,
    secret: bool,
    /// Said in the list of secrets: narrower than `secret`, so that the list
    /// can be read.
    listed: bool,
    /// Listed, and reads as a secret itself.
    suspect: bool,
    /// The name in the source that says it is a secret.
    name: Option<String>,
}

/// A name that says the value by it is a secret; not one of a database key or
/// of a cancellation.
fn tells(name: &str) -> bool {
    let lower = name.to_ascii_lowercase().replace('_', "");
    let database = [
        "foreignkey",
        "primarykey",
        "alternatekey",
        "haskey",
        "cancel",
    ];
    !database.iter().any(|w| lower.contains(w))
        && names_secret(std::slice::from_ref(&name.to_owned()))
}

/// A secret by its shape alone: a random part with letters and digits, a
/// connection text, an address with a user, or a key block.
fn shaped(value: &str) -> bool {
    let random = value.split(['_', '.', '-', ' ']).any(|part| {
        part.len() >= 8
            && part.chars().any(|c| c.is_ascii_digit())
            && part.chars().any(|c| c.is_ascii_alphabetic())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
    });
    let lower = value.to_ascii_lowercase();
    let carries = [
        "password=",
        "pwd=",
        "accountkey=",
        "secret=",
        "sharedaccesskey=",
        "-----begin",
    ];
    value.len() >= 16 && random
        || carries.iter().any(|c| lower.contains(c))
        || lower.contains("://") && lower.contains('@')
}

/// The last word of a name that holds a secret itself.
const HOLDERS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "pass",
    "passcode",
    "pin",
    "otp",
    "cvv",
    "salt",
    "secret",
    "secrets",
    "token",
    "apikey",
    "credential",
    "credentials",
    "hash",
];
/// The word before `key` that makes it a key to keep.
const KEYS: &[&str] = &[
    "api",
    "signing",
    "sign",
    "private",
    "secret",
    "encryption",
    "crypto",
    "symmetric",
    "access",
    "auth",
    "jwt",
    "license",
    "master",
    "shared",
    "client",
];
/// A name that starts with one of these is of something done, not of a value.
const VERBS: &[&str] = &[
    "add", "build", "check", "create", "generate", "get", "has", "hash", "is", "load", "make",
    "read", "set", "use", "validate", "verify",
];

/// Whether the name is of the secret itself (`AdminPassword`, `apiKey`), and
/// not of something about one (`CreateToken`, `PASSWORD_TOO_SHORT`, `key`).
fn holds(name: &str) -> bool {
    let words: Vec<String> = words(name).into_iter().filter(|w| !w.is_empty()).collect();
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return false;
    };
    if words.len() > 1 && VERBS.contains(&first.as_str()) {
        return false;
    }
    let whole = words.concat();
    let ends = [
        "password",
        "passwd",
        "passphrase",
        "apikey",
        "secret",
        "signingkey",
        "privatekey",
    ];
    let keyed = last == "key" && words.len() > 1 && KEYS.contains(&words[words.len() - 2].as_str());
    HOLDERS.contains(&last.as_str()) || keyed || ends.iter().any(|e| whole.ends_with(e))
}

/// A connection text or an address that carries its password, or a key block.
fn carries(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let filled = [
        "password=",
        "pwd=",
        "accountkey=",
        "secret=",
        "sharedaccesskey=",
    ]
    .iter()
    .any(|part| {
        lower.match_indices(part).any(|(at, _)| {
            let after = lower[at + part.len()..].chars().next();
            after.is_some_and(|c| c != ';' && c != '{')
        })
    });
    let address = lower.split_once("://").is_some_and(|(_, rest)| {
        let host = rest.split('/').next().unwrap_or_default();
        host.split_once('@')
            .is_some_and(|(user, _)| user.contains(':'))
    });
    filled || address || lower.contains("-----begin")
}

/// Text that names something and is no secret of its own: a setting, a path, a
/// type, a claim, a parameter, a prefix or a sentence.
fn label(value: &str) -> bool {
    let digit = value.chars().any(|c| c.is_ascii_digit());
    let dotted = value.contains('.')
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphabetic()));
    let snake = value.contains(['_', '-'])
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '-');
    let camel = value.len() < 24
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value.chars().any(|c| c.is_ascii_uppercase())
        && value.chars().all(|c| c.is_ascii_alphabetic());
    value.chars().count() < 4
        || value.trim() != value
        || value.split_whitespace().count() >= 4
        || !digit && (value.starts_with('/') || value.contains(':'))
        || dotted
        || snake
        || camel
}

/// Whether what is written reads as a key, password, token or a connection text
/// with its password. The rest only handles a secret.
fn suspect(value: &str, number: bool, names: &[String]) -> bool {
    if carries(value) {
        return true;
    }
    // A connection text without a password holds none.
    if value.contains(';') && value.contains('=') {
        return false;
    }
    if shaped(value) {
        return true;
    }
    let held = names.iter().any(|n| holds(n));
    if number {
        return held;
    }
    // A bare `key` says little: only a long text under it is taken for one.
    let long = value.len() >= 16
        && !value.contains(char::is_whitespace)
        && names.iter().any(|n| n.eq_ignore_ascii_case("key"));
    (held || long) && !label(value)
}

/// The hidden values of one project.
#[derive(Default)]
pub struct Values(Vec<Value>);

impl Values {
    pub fn new(literals: impl IntoIterator<Item = Literal>) -> Self {
        let mut seen = BTreeSet::new();
        let mut values = Vec::new();
        for literal in literals {
            let secret = is_secret(&literal);
            if !secret && !is_hidden(&literal) {
                continue;
            }
            let Some(value) = literal.value.filter(|v| !v.is_empty()) else {
                continue;
            };
            let number = literal.kind == LiteralKind::Number;
            let lower = value.to_lowercase();
            let names: Vec<String> = literal
                .names
                .into_iter()
                .filter(|n| !literal.kinds.contains(n))
                .collect();
            let suspect = suspect(&value, number, &names);
            let name = names
                .into_iter()
                .find(|n| tells(n) && !n.to_lowercase().contains(&lower));
            let path = value.starts_with('/') && !value.contains(|c: char| c.is_ascii_digit());
            let listed = secret && (name.is_some() && !path || number || shaped(&value));
            if !seen.insert((value.clone(), name.clone(), suspect)) {
                continue;
            }
            let quoted = format!("{value:?}");
            let escaped = quoted[1..quoted.len() - 1].to_owned();
            let braced = escaped.replace('{', "{{").replace('}', "}}");
            let mut forms = vec![value, escaped, braced];
            forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
            forms.dedup();
            values.push(Value {
                forms,
                number,
                secret,
                listed,
                suspect,
                name,
            });
        }
        values.sort_by_key(|v| std::cmp::Reverse(v.forms[0].len()));
        Self(values)
    }

    /// Where a secret of the source stands in one written file: as a string,
    /// or a part of a format string; a number stands bare. Names of modules and
    /// comments are not looked at.
    pub fn written(&self, path: &str, text: &str) -> Vec<WrittenSecret> {
        let (mut all, handled) = self.written_apart(path, text);
        all.extend(handled);
        all.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
        all
    }

    /// [`Values::written`] in two lists: the secrets, and the places that only
    /// handle one (a setting's name, a claim, a message).
    pub fn written_apart(
        &self,
        path: &str,
        text: &str,
    ) -> (Vec<WrittenSecret>, Vec<WrittenSecret>) {
        let joined = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let (strings, bare) = strings(text);
        let mut found = BTreeSet::new();
        for value in self.0.iter().filter(|v| v.listed) {
            for form in &value.forms {
                if value.number {
                    // Too short a number stands in too many places to tell.
                    if form.len() < 4 {
                        continue;
                    }
                    for (at, _) in bare.match_indices(form.as_str()) {
                        if !joined(bare[..at].chars().next_back())
                            && !joined(bare[at + form.len()..].chars().next())
                        {
                            let line = bare[..at].matches('\n').count() + 1;
                            let line = u32::try_from(line).unwrap_or(u32::MAX);
                            found.insert((line, value.name.clone(), value.suspect));
                        }
                    }
                    continue;
                }
                let part = form.chars().count() >= ANYWHERE;
                for &(line, string) in &strings {
                    if string == form || part && string.contains('{') && string.contains(form) {
                        found.insert((line, value.name.clone(), value.suspect));
                    }
                }
            }
        }
        let secret: BTreeSet<u32> = found.iter().filter(|f| f.2).map(|f| f.0).collect();
        let (secrets, handled): (Vec<_>, Vec<_>) = found
            .into_iter()
            .filter(|(line, _, suspect)| *suspect || !secret.contains(line))
            .partition(|f| f.2);
        let placed = |found: Vec<(u32, Option<String>, bool)>| {
            let mut places: Vec<WrittenSecret> = found
                .into_iter()
                .map(|(line, name, _)| WrittenSecret {
                    file: path.to_owned(),
                    line,
                    name,
                })
                .collect();
            places.dedup();
            places
        };
        (placed(secrets), placed(handled))
    }

    fn replaced<'a>(text: &str, values: impl Iterator<Item = &'a Value>) -> String {
        let mut text = text.to_owned();
        for value in values {
            for form in &value.forms {
                let length = form.chars().count();
                if length >= ANYWHERE && !value.number {
                    text = text.replace(form.as_str(), HIDDEN);
                } else if length >= 3 || value.secret {
                    text = replace_word(&text, form, HIDDEN);
                }
            }
        }
        text
    }

    /// A message of the tool's own: the secrets are taken out.
    pub fn scrub_secrets(&self, message: &str) -> String {
        Self::replaced(message, self.0.iter().filter(|v| v.secret))
    }

    /// A message of a compiler, a check or a model: every hidden value and
    /// every quoted text is taken out. It errs on the side of hiding.
    pub fn scrub(&self, message: &str) -> String {
        // `error[E0308]: ` is the compiler's own.
        let own = message
            .split_once(": ")
            .filter(|(head, _)| {
                !head.contains([' ', '"'])
                    && (head.starts_with("error") || head.starts_with("warning"))
            })
            .map_or(0, |(head, _)| head.len() + 2);
        let (head, rest) = message.split_at(own);
        format!(
            "{head}{}",
            hide_quoted(&Self::replaced(rest, self.0.iter()))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str, names: &[&str]) -> Literal {
        Literal {
            start: 0,
            end: 0,
            kind: LiteralKind::Text,
            value: Some(value.into()),
            before: String::new(),
            after: String::new(),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            kinds: Vec::new(),
        }
    }

    #[test]
    fn a_written_secret_is_placed_by_file_line_and_name_and_other_texts_are_not() {
        let values = Values::new([
            text("made-up \"pass\" 1", &["Password"]),
            text("abc", &["apiKey"]),
            text("sk0made0up0000000000000000000001", &[]),
            text("Microsoft.AspNetCore.Authentication.Cookies", &[]),
            text("Hello there, you", &["greeting"]),
        ]);
        let written = "let a = \"made-up \\\"pass\\\" 1\";\nlet abc = \"abc\";\n\
                       f(\"sk0made0up0000000000000000000001\");\n\
                       g(\"Microsoft.AspNetCore.Authentication.Cookies\", \"Hello there, you\");\n";
        let found: Vec<_> = values
            .written("src/a.rs", written)
            .into_iter()
            .map(|w| (w.line, w.name))
            .collect();
        let named = |n: &str| Some(n.to_owned());
        assert_eq!(
            found,
            [(1, named("Password")), (2, named("apiKey")), (3, None)]
        );
    }

    #[test]
    fn names_of_a_database_and_of_code_are_not_listed() {
        let values = Values::new([
            text("BrandTable", &["HasForeignKey"]),
            text("/User/AntiforgeryToken", &["GetAntiforgeryTokenEndpoint"]),
            text("20201202111612_InitialIdentityModel", &[]),
            text("FK_AspNetRoleClaims_AspNetRoles_RoleId", &["HasKey"]),
        ]);
        let written = "\"BrandTable\" \"/User/AntiforgeryToken\" \
                       \"20201202111612_InitialIdentityModel\" \
                       \"FK_AspNetRoleClaims_AspNetRoles_RoleId\"";
        assert_eq!(values.written("src/a.rs", written), []);
    }

    /// Every value is made up. Each stands on its own line.
    fn apart(planted: &[(&str, &[&str])]) -> (Vec<u32>, Vec<u32>) {
        let values = Values::new(planted.iter().map(|(v, names)| text(v, names)));
        let written: String = planted
            .iter()
            .map(|(v, _)| format!("f({v:?});\n"))
            .collect();
        let (secrets, handled) = values.written_apart("src/a.rs", &written);
        let lines = |found: Vec<WrittenSecret>| found.into_iter().map(|w| w.line).collect();
        (lines(secrets), lines(handled))
    }

    #[test]
    fn a_planted_key_password_token_or_connection_password_is_a_secret() {
        let planted: &[(&str, &[&str])] = &[
            ("Made@up1", &["DEFAULT_PASSWORD"]),
            (
                "ThisIsAMadeUpSigningKeyOfDoom",
                &["DEVELOPMENT_SIGNING_KEY"],
            ),
            ("sk0made0up0000000000000000000001", &[]),
            ("Server=a;User=b;Password=made-up", &["GetConnectionString"]),
            ("letmeinplease", &["AdminPassword"]),
            ("made up pass", &["password"]),
            ("amqp://user:made-up@host/queue", &["GetConnectionString"]),
            ("MadeUpLetterOnlyKeyValue", &["key"]),
            ("madeuptokenvalue", &["ApiToken"]),
        ];
        let (secrets, handled) = apart(planted);
        assert_eq!(secrets, (1..=9).collect::<Vec<u32>>(), "{handled:?}");
        assert_eq!(handled, [0_u32; 0]);
    }

    #[test]
    fn a_name_of_a_setting_a_claim_a_header_or_a_message_is_not_a_secret() {
        let planted: &[(&str, &[&str])] = &[
            ("Jwt:SigningKey", &["key"]),
            ("made_up_user_claim", &["CreateToken"]),
            (
                "The password is too short for this app.",
                &["PASSWORD_TOO_SHORT"],
            ),
            ("Data Source=shop.db", &["GetConnectionString"]),
            ("unformattedKey", &["signingKey"]),
            (
                "RequestVerificationToken",
                &["HeaderName", "AntiforgeryTokenResponse"],
            ),
            ("HashingFailedInside", &["PasswordHasher"]),
            ("Token ", &["Token"]),
        ];
        let (secrets, handled) = apart(planted);
        assert_eq!(secrets, [0_u32; 0]);
        assert_eq!(handled, (1..=8).collect::<Vec<u32>>());
    }

    #[test]
    fn a_message_loses_hidden_values_quoted_or_bare() {
        let values = Values::new([
            text("made-up-pass-1", &["Password"]),
            text("Hello there, you", &[]),
        ]);
        let said = values
            .scrub("error[E0425]: no `made-up-pass-1` for Hello there, you in \"other text\"");
        assert_eq!(said, "error[E0425]: no `<hidden>` for <hidden> in \"...\"");
        assert_eq!(
            values.scrub_secrets("Hello there, you: made-up-pass-1"),
            "Hello there, you: <hidden>"
        );
    }
}
