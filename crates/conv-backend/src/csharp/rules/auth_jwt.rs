//! `AddAuthentication(..).AddJwtBearer(..)` by exact shape (rule book 2.17).
//! Every member and event is one `conv_auth::Options` knows; anything else,
//! a second scheme or a check of the app around the key is an error, and the
//! routes stay closed. No message holds a value of the source.
//!
//! Nothing calls this yet to write a route.

use std::cell::RefCell;
use std::collections::BTreeMap;

use tree_sitter::Node;

use super::super::behaviours::{named_children, walk};
use crate::csharp::syntax;

#[path = "auth_event.rs"]
pub(super) mod event;

#[cfg(test)]
#[path = "auth_jwt_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Encoding {
    Base64,
    Utf8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Key {
    Setting(String),
    Written { line: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SigningKey {
    pub(super) encoding: Encoding,
    pub(super) from: Key,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Text {
    Fixed(String),
    Setting(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Challenge {
    Bearer {
        details: bool,
    },
    Fixed {
        status: u16,
        content_type: String,
        body: String,
    },
}

/// The app's own start check of the key bytes: it does not start when one holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Weak {
    pub(super) shortest: u32,
    pub(super) distinct: u32,
    pub(super) placeholder: String,
    pub(super) repeated: bool,
}

/// `byte[] KEY; try { KEY = Convert.FromBase64String(..) } catch ..` and the
/// check after it.
struct Decoded<'a> {
    name: &'a str,
    setting: String,
    weak: Option<Weak>,
}

/// `if` of the check, compared name for name.
const WEAK: &str = "if (KEY.Length < SHORTEST || KEY.Distinct().Count() < DISTINCT \
    || Encoding.UTF8.GetString(KEY).Contains(TEXT, StringComparison.Ordinal) || HELPER(KEY)) { }";

/// The repeated-pattern helper; its own names may differ.
const REPEATED: &str = "{ for (var period = 1; period <= key.Length / 2; period++) { \
    var isRepeated = true; for (var index = period; index < key.Length; index++) { \
    if (key[index] == key[index % period]) { continue; } isRepeated = false; break; } \
    if (isRepeated) { return true; } } return false; }";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Jwt {
    pub(super) weak: Option<Weak>,
    pub(super) key: SigningKey,
    pub(super) algorithms: Option<Vec<&'static str>>,
    pub(super) issuer: Option<Text>,
    pub(super) audience: Option<Text>,
    pub(super) require_expiry: bool,
    pub(super) validate_lifetime: bool,
    pub(super) skew_seconds: i64,
    pub(super) map_inbound: bool,
    pub(super) name_claim: Option<String>,
    pub(super) role_claim: Option<String>,
    pub(super) prefix: Option<String>,
    pub(super) challenge: Challenge,
    /// `OnTokenValidated`, where the source has one.
    pub(super) validated: Option<event::Validated>,
}

const UNKNOWN: &str = "the login configuration is not understood";

/// Words that give a second scheme, or change what a token or a rule means.
const ELSEWHERE: &[&str] = &[
    "AddScheme",
    "AddCookie",
    "AddPolicyScheme",
    "JwtBearerOptions",
    "IPostConfigureOptions",
    "IClaimsTransformation",
    "IAuthorizationHandler",
    "IAuthorizationPolicyProvider",
    "IAuthorizationMiddlewareResultHandler",
    "IAuthenticationSchemeProvider",
    "DefaultInboundClaimTypeMap",
    "DefaultMapInboundClaims",
    "CryptoProviderFactory",
];

const RECEIVED: &str = "{ var TOKEN = CTX.HttpContext.Request.Headers.Authorization.ToString(); \
    if (TOKEN.StartsWith(WORD, StringComparison.OrdinalIgnoreCase)) \
    { CTX.Token = TOKEN[WORD.Length..].Trim(); } return Task.CompletedTask; }";

const CHALLENGE: &str = "{ CTX.HandleResponse(); CTX.Response.StatusCode = STATUS; \
    CTX.Response.ContentType = TYPE; return CTX.Response.WriteAsync(BODY); }";

/// `block` is the block that registers the login (`{ .. }`), `project` every
/// source file of the project.
pub(super) fn bearer(block: &str, project: &[&str]) -> Result<Jwt, String> {
    let count = |word: &str| {
        project
            .iter()
            .map(|t| t.matches(word).count())
            .sum::<usize>()
    };
    if count("AddAuthentication") != 1 || count("AddJwtBearer") != 1 {
        return Err("authentication is not registered exactly once, for one scheme".into());
    }
    if let Some(word) = ELSEWHERE.iter().find(|w| count(w) > 0) {
        return Err(format!("the project also uses `{word}`"));
    }
    read(block, project).ok_or_else(|| UNKNOWN.to_owned())
}

/// The leaves of a node: the code without layout and comments.
fn leaves<'a>(node: Node<'_>, code: &'a str) -> Vec<&'a str> {
    syntax::tokens(node, code)
        .into_iter()
        .map(|t| t.0)
        .collect()
}

/// Whether `node` is exactly `template` with these names put in.
fn is_shape(node: Node<'_>, code: &str, template: &str, names: &[(&str, &str)]) -> bool {
    let mut expected = template.to_owned();
    for (name, value) in names {
        expected = expected.replace(name, value);
    }
    let Some(tree) = syntax::parse(&expected) else {
        return false;
    };
    let top = tree.root_node();
    !top.has_error() && leaves(node, code) == leaves(top, &expected)
}

struct Block<'t, 'a> {
    code: &'a str,
    /// Declared once at the top of the block, never assigned again.
    locals: BTreeMap<&'a str, Node<'t>>,
    /// Locals read so far that are not plain text, with how often.
    used: RefCell<BTreeMap<&'a str, usize>>,
    decoded: Option<Decoded<'a>>,
}

impl<'t, 'a> Block<'t, 'a> {
    fn text(&self, node: Node<'_>) -> &'a str {
        self.code.get(node.byte_range()).unwrap_or_default()
    }

    fn canonical(&self, node: Node<'_>) -> String {
        syntax::canonical(node, self.code)
    }

    fn field(&self, node: Node<'_>, name: &str) -> &'a str {
        node.child_by_field_name(name).map_or("", |n| self.text(n))
    }

    /// The expression behind the locals, and whether one was read.
    fn value(&self, node: Node<'t>) -> (Node<'t>, Option<&'a str>) {
        let (mut at, mut name) = (node, None);
        for _ in 0..4 {
            let Some((local, value)) = (at.kind() == "identifier")
                .then(|| self.locals.get_key_value(self.text(at)))
                .flatten()
            else {
                break;
            };
            (at, name) = (*value, Some(*local));
        }
        (at, name)
    }

    /// As `value`, for something a later statement could change.
    fn object(&self, node: Node<'t>) -> Node<'t> {
        let (value, name) = self.value(node);
        if let Some(name) = name {
            *self.used.borrow_mut().entry(name).or_default() += 1;
        }
        value
    }

    /// `receiver.name(arguments)`.
    fn call(&self, node: Node<'t>) -> Option<(Node<'t>, &'a str, Vec<Node<'t>>)> {
        if node.kind() != "invocation_expression" {
            return None;
        }
        let function = node.child_by_field_name("function")?;
        if function.kind() != "member_access_expression" {
            return None;
        }
        let arguments = named_children(node.child_by_field_name("arguments")?)
            .into_iter()
            .map(|a| named_children(a).first().copied())
            .collect::<Option<Vec<_>>>()?;
        Some((
            function.child_by_field_name("expression")?,
            self.field(function, "name"),
            arguments,
        ))
    }

    fn literal(&self, node: Node<'_>) -> Option<String> {
        if node.kind() != "raw_string_literal" {
            return syntax::string_value(node, self.code);
        }
        // Three quotes on one line: every character stands for itself.
        let inner = self.text(node).strip_prefix("\"\"\"")?;
        let inner = inner.strip_suffix("\"\"\"")?;
        (!inner.starts_with('"') && !inner.ends_with('"') && !inner.contains(['\r', '\n']))
            .then(|| inner.to_owned())
    }

    /// A string in code, or one setting.
    fn string(&self, node: Node<'t>) -> Option<(Text, Node<'t>)> {
        let (mut node, _) = self.value(node);
        if node.kind() == "binary_expression"
            && self.field(node, "operator") == "??"
            && node.child_by_field_name("right")?.kind() == "throw_expression"
        {
            node = node.child_by_field_name("left")?;
        }
        if let Some(value) = self.literal(node) {
            return Some((Text::Fixed(value), node));
        }
        if node.kind() == "postfix_unary_expression" && self.text(node).ends_with('!') {
            node = node.named_child(0)?;
        }
        if node.kind() != "element_access_expression" {
            return None;
        }
        let on = self.field(node, "expression");
        if !matches!(
            on,
            "configuration" | "Configuration" | "builder.Configuration"
        ) {
            return None;
        }
        let list = named_children(node.child_by_field_name("subscript")?);
        let [only] = list[..] else { return None };
        let key = self.literal(*named_children(only).first()?)?;
        Some((Text::Setting(key), node))
    }

    /// `new SymmetricSecurityKey(bytes of a string)`.
    fn key(&self, node: Node<'t>) -> Option<SigningKey> {
        let mut node = self.object(node);
        // `credentials.Key`: the key the credentials of a local were made from.
        if node.kind() == "member_access_expression" && self.field(node, "name") == "Key" {
            let on = node.child_by_field_name("expression")?;
            node = self.object(self.credentials(on)?);
        }
        if node.kind() != "object_creation_expression"
            || self.field(node, "type") != "SymmetricSecurityKey"
            || node.child_by_field_name("initializer").is_some()
        {
            return None;
        }
        let list = named_children(node.child_by_field_name("arguments")?);
        let [only] = list[..] else { return None };
        let bytes = self.object(*named_children(only).first()?);
        if let Some(decoded) = self.decoded.as_ref().filter(|d| d.name == self.text(bytes)) {
            return Some(SigningKey {
                encoding: Encoding::Base64,
                from: Key::Setting(decoded.setting.clone()),
            });
        }
        let (on, name, arguments) = self.call(bytes)?;
        let [from] = arguments[..] else { return None };
        let encoding = match (self.text(on), name) {
            ("Encoding.UTF8" | "System.Text.Encoding.UTF8", "GetBytes") => Encoding::Utf8,
            ("Convert", "FromBase64String") => Encoding::Base64,
            _ => return None,
        };
        let from = match self.string(from)? {
            (Text::Setting(key), _) => Key::Setting(key),
            (Text::Fixed(_), at) => Key::Written {
                line: at.start_position().row + 1,
            },
        };
        Some(SigningKey { encoding, from })
    }

    /// The key of `new SigningCredentials(key, an HMAC algorithm)`.
    fn credentials(&self, on: Node<'t>) -> Option<Node<'t>> {
        (on.kind() == "identifier").then_some(())?;
        let node = self.object(on);
        if node.kind() != "object_creation_expression"
            || self.field(node, "type") != "SigningCredentials"
            || node.child_by_field_name("initializer").is_some()
        {
            return None;
        }
        let list = named_children(node.child_by_field_name("arguments")?);
        let [key, algorithm] = list[..] else {
            return None;
        };
        matches!(
            self.text(algorithm),
            "SecurityAlgorithms.HmacSha256"
                | "SecurityAlgorithms.HmacSha384"
                | "SecurityAlgorithms.HmacSha512"
        )
        .then(|| key.named_child(0))
        .flatten()
    }

    fn boolean(&self, node: Node<'t>) -> Option<bool> {
        match self.text(self.value(node).0) {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    fn seconds(&self, node: Node<'t>) -> Option<i64> {
        let node = self.value(node).0;
        if self.text(node) == "TimeSpan.Zero" {
            return Some(0);
        }
        let (on, name, arguments) = self.call(node)?;
        let [amount] = arguments[..] else { return None };
        let amount: u32 = self.text(amount).parse().ok()?;
        let unit = match name {
            "FromSeconds" => 1,
            "FromMinutes" => 60,
            _ => return None,
        };
        (self.text(on) == "TimeSpan").then(|| i64::from(amount) * unit)
    }

    fn claim(&self, node: Node<'t>) -> Option<String> {
        let node = self.value(node).0;
        let soap = "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/";
        match self.text(node) {
            "ClaimTypes.Name" => Some(format!("{soap}name")),
            "ClaimTypes.NameIdentifier" => Some(format!("{soap}nameidentifier")),
            "ClaimTypes.Role" => {
                Some("http://schemas.microsoft.com/ws/2008/06/identity/claims/role".into())
            }
            _ => self.literal(node).filter(|v| !v.is_empty()),
        }
    }

    fn algorithms(&self, node: Node<'t>) -> Option<Vec<&'static str>> {
        let node = self.object(node);
        let list = match node.kind() {
            "collection_expression" => node,
            "implicit_array_creation_expression" | "array_creation_expression" => {
                named_children(node)
                    .into_iter()
                    .find(|n| n.kind() == "initializer_expression")?
            }
            _ => return None,
        };
        let found = named_children(list)
            .into_iter()
            .map(|element| {
                // A spread has no `expression_element`, and closes.
                let mut element = element;
                for kind in ["collection_element", "expression_element"] {
                    if element.kind() == kind {
                        element = element.named_child(0)?;
                    }
                }
                let written = self.literal(element);
                Some(match (self.text(element), written.as_deref()) {
                    ("SecurityAlgorithms.HmacSha256", _) | (_, Some("HS256")) => "Hs256",
                    ("SecurityAlgorithms.HmacSha384", _) | (_, Some("HS384")) => "Hs384",
                    ("SecurityAlgorithms.HmacSha512", _) | (_, Some("HS512")) => "Hs512",
                    _ => return None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        (!found.is_empty()).then_some(found)
    }

    /// The `Name = value` of `new Type { .. }`, each name once.
    fn members(&self, node: Node<'t>, kind: &str) -> Option<BTreeMap<&'a str, Node<'t>>> {
        let typed = match node.kind() {
            "object_creation_expression" => self.field(node, "type") == kind,
            "implicit_object_creation_expression" => true,
            _ => false,
        };
        let empty = node
            .child_by_field_name("arguments")
            .is_none_or(|a| named_children(a).is_empty());
        if !typed || !empty {
            return None;
        }
        let list = named_children(node)
            .into_iter()
            .find(|n| n.kind() == "initializer_expression")?;
        let mut found = BTreeMap::new();
        for member in named_children(list) {
            if member.kind() != "assignment_expression" || self.field(member, "operator") != "=" {
                return None;
            }
            let name = self.field(member, "left");
            let value = member.child_by_field_name("right")?;
            if found.insert(name, value).is_some() {
                return None;
            }
        }
        Some(found)
    }

    /// The one parameter and the block of a lambda without `async`.
    fn lambda(&self, node: Node<'t>) -> Option<(&'a str, Node<'t>)> {
        if node.kind() != "lambda_expression" {
            return None;
        }
        let written = self.text(node).split("=>").next()?.trim();
        let name = written.trim_matches(['(', ')']).trim();
        let simple = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        let body = node.child_by_field_name("body")?;
        (simple && !written.starts_with("async") && body.kind() == "block").then_some((name, body))
    }

    /// An `OnMessageReceived` that takes the token after one word.
    fn prefix(&self, node: Node<'t>) -> Option<String> {
        let (context, body) = self.lambda(node)?;
        let first = *named_children(body).first()?;
        let token = walk(first)
            .into_iter()
            .find(|n| n.kind() == "variable_declarator")?;
        let token = self.field(token, "name");
        let word = walk(body)
            .into_iter()
            .find(|n| n.kind() == "string_literal")?;
        let value = self.literal(word)?;
        let plain = value.is_ascii() && !value.is_empty() && !self.text(word).contains('\\');
        (plain
            && token != context
            && is_shape(
                body,
                self.code,
                RECEIVED,
                &[
                    ("TOKEN", token),
                    ("CTX", context),
                    ("WORD", self.text(word)),
                ],
            ))
        .then_some(value)
    }

    /// An `OnChallenge` that writes a fixed answer with status 401.
    fn challenge(&self, node: Node<'t>) -> Option<Challenge> {
        let (context, body) = self.lambda(node)?;
        let statements = named_children(body);
        let [_, status, kind, answer] = statements[..] else {
            return None;
        };
        let right = |statement: Node<'t>| {
            statement
                .named_child(0)
                .and_then(|a| a.child_by_field_name("right"))
        };
        let (status, kind) = (right(status)?, right(kind)?);
        let (_, _, arguments) = self.call(answer.named_child(0)?)?;
        let [text] = arguments[..] else { return None };
        let code = self.text(status);
        if !matches!(code, "StatusCodes.Status401Unauthorized" | "401") {
            return None;
        }
        let names = [
            ("CTX", context),
            ("STATUS", code),
            ("TYPE", self.text(kind)),
            ("BODY", self.text(text)),
        ];
        is_shape(body, self.code, CHALLENGE, &names).then_some(Challenge::Fixed {
            status: 401,
            content_type: self.literal(kind)?,
            body: self.literal(text)?,
        })
    }

    /// The lambda of `AddJwtBearer`.
    fn options(&self, node: Node<'t>, project: &[&str]) -> Option<Jwt> {
        let (options, body) = self.lambda(node)?;
        let mut set = BTreeMap::new();
        for statement in named_children(body) {
            let expression = statement.named_child(0)?;
            if statement.kind() != "expression_statement"
                || expression.kind() != "assignment_expression"
                || self.field(expression, "operator") != "="
            {
                return None;
            }
            let left = self.field(expression, "left");
            let name = left.strip_prefix(options)?.strip_prefix('.')?;
            let value = expression.child_by_field_name("right")?;
            if set.insert(name, value).is_some() {
                return None;
            }
        }
        let parameters = self.object(set.remove("TokenValidationParameters")?);
        let mut details = true;
        let mut map_inbound = true;
        let (mut prefix, mut challenge, mut validated) = (None, None, None);
        for (name, value) in set {
            match name {
                "MapInboundClaims" => map_inbound = self.boolean(value)?,
                "IncludeErrorDetails" => details = self.boolean(value)?,
                // Neither changes who is let in.
                "RequireHttpsMetadata" | "SaveToken" => {
                    self.boolean(value)?;
                }
                "Events" => {
                    for (event, handler) in self.members(self.object(value), "JwtBearerEvents")? {
                        match event {
                            "OnMessageReceived" => prefix = Some(self.prefix(handler)?),
                            "OnChallenge" => challenge = Some(self.challenge(handler)?),
                            "OnTokenValidated" => {
                                validated = Some(event::read(self, handler, project)?);
                            }
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        let mut members = self.members(parameters, "TokenValidationParameters")?;
        let mut flag = |name: &str, default: bool| match members.remove(name) {
            Some(value) => self.boolean(value),
            None => Some(default),
        };
        let validate_issuer = flag("ValidateIssuer", true)?;
        let validate_audience = flag("ValidateAudience", true)?;
        let validate_lifetime = flag("ValidateLifetime", true)?;
        let require_expiry = flag("RequireExpirationTime", true)?;
        // The key is symmetric: the signature is checked either way.
        flag("ValidateIssuerSigningKey", false)?;
        if !flag("RequireSignedTokens", true)? {
            return None;
        }
        let key = self.key(members.remove("IssuerSigningKey")?)?;
        let mut expected = |name: &str, checked: bool| {
            let value = match members.remove(name) {
                Some(value) => Some(self.string(value)?.0),
                None => None,
            };
            match (checked, value) {
                (true, Some(value)) => Some(Some(value)),
                (false, _) => Some(None),
                (true, None) => None,
            }
        };
        let issuer = expected("ValidIssuer", validate_issuer)?;
        let audience = expected("ValidAudience", validate_audience)?;
        let mut found = Jwt {
            weak: self.decoded.as_ref().and_then(|d| d.weak.clone()),
            key,
            algorithms: None,
            issuer,
            audience,
            require_expiry,
            validate_lifetime,
            skew_seconds: 300,
            map_inbound,
            name_claim: None,
            role_claim: None,
            prefix,
            challenge: challenge.unwrap_or(Challenge::Bearer { details }),
            validated,
        };
        for (name, value) in members {
            match name {
                "ValidAlgorithms" => found.algorithms = Some(self.algorithms(value)?),
                "ClockSkew" => found.skew_seconds = self.seconds(value)?,
                "NameClaimType" => found.name_claim = Some(self.claim(value)?),
                "RoleClaimType" => found.role_claim = Some(self.claim(value)?),
                _ => return None,
            }
        }
        Some(found)
    }

    /// `..Services.AddAuthentication(..).AddJwtBearer(options => ..)`.
    fn registration(&self, node: Node<'t>, project: &[&str]) -> Option<Jwt> {
        let (first, add, arguments) = self.call(node)?;
        let [lambda] = arguments[..] else { return None };
        let (services, authentication, scheme) = self.call(first)?;
        let scheme = match scheme[..] {
            [] => true,
            [name] => {
                self.text(name) == "JwtBearerDefaults.AuthenticationScheme"
                    || self.literal(name).as_deref() == Some("Bearer")
            }
            _ => false,
        };
        let services = matches!(self.text(services), "services" | "builder.Services");
        if add != "AddJwtBearer" || authentication != "AddAuthentication" || !scheme || !services {
            return None;
        }
        self.options(lambda, project)
    }
}

/// One `throw` and nothing else.
fn only_throws(block: Node<'_>) -> bool {
    let lines = named_children(block);
    block.kind() == "block" && lines.len() == 1 && lines[0].kind() == "throw_statement"
}

/// Whether `node` is `template` with other local names: framework members and
/// literals must be the same.
fn renamed(node: Node<'_>, code: &str, template: Node<'_>, expected: &str) -> bool {
    const FIXED: &[&str] = &["Length", "var"];
    let (left, right) = (leaves(node, code), leaves(template, expected));
    let name = |w: &str| w.starts_with(|c: char| c.is_alphabetic() || c == '_');
    let mut pairs: BTreeMap<&str, &str> = BTreeMap::new();
    left.len() == right.len()
        && left.iter().zip(&right).all(|(a, b)| {
            if !name(b) || FIXED.contains(b) {
                return a == b;
            }
            name(a) && !FIXED.contains(a) && *pairs.entry(b).or_insert(a) == *a
        })
        && pairs
            .values()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == pairs.len()
}

/// Whether the one method `name` of the project is the repeated-pattern helper.
fn repeats(name: &str, project: &[&str]) -> bool {
    let mut found = 0;
    let mut same = false;
    for text in project.iter().filter(|t| t.contains(name)) {
        let (Some(tree), Some(expected)) = (syntax::parse(text), syntax::parse(REPEATED)) else {
            return false;
        };
        for method in walk(tree.root_node()) {
            let called = method.child_by_field_name("name");
            if method.kind() != "method_declaration"
                || called.and_then(|n| text.get(n.byte_range())) != Some(name)
            {
                continue;
            }
            found += 1;
            let body = method.child_by_field_name("body");
            let template = walk(expected.root_node())
                .into_iter()
                .find(|n| n.kind() == "block");
            same = body
                .zip(template)
                .is_some_and(|(b, t)| renamed(b, text, t, REPEATED));
        }
    }
    found == 1 && same
}

impl<'t, 'a> Block<'t, 'a> {
    /// The decoding of the key and its check, with the statements they are.
    fn decode(
        &self,
        statements: &[Node<'t>],
        project: &[&str],
    ) -> Option<(Decoded<'a>, Vec<usize>)> {
        let (at, tried) = statements
            .iter()
            .enumerate()
            .find(|(_, s)| s.kind() == "try_statement")?;
        let body = named_children(tried.child_by_field_name("body")?);
        let [line] = body[..] else { return None };
        let assigned = line.named_child(0)?;
        let name = self.field(assigned, "left");
        let right = assigned.child_by_field_name("right")?;
        let (on, method, arguments) = self.call(right)?;
        let [given] = arguments[..] else { return None };
        let written = self.canonical(given);
        let setting = ["configuration", "Configuration", "builder.Configuration"]
            .iter()
            .find_map(|c| written.strip_prefix(c))?
            .strip_prefix("[\"")?
            .strip_suffix("\"]??\"\"")?;
        let catches: Vec<Node<'t>> = named_children(*tried)
            .into_iter()
            .filter(|n| n.kind() == "catch_clause")
            .collect();
        let [catch] = catches[..] else { return None };
        let whole = self.canonical(catch);
        let caught = whole.split('{').next()?;
        let known = self.text(on) == "Convert"
            && method == "FromBase64String"
            && !setting.contains(['"', '\\'])
            && caught == "catch(FormatException)"
            && only_throws(catch.child_by_field_name("body")?)
            && named_children(*tried).len() == 2;
        let declared = statements[..at]
            .iter()
            .position(|s| self.canonical(*s) == format!("byte[]{name};"))?;
        known.then_some(())?;
        let mut taken = vec![declared, at];
        let mut weak = None;
        if let Some(next) = statements
            .get(at + 1)
            .filter(|s| s.kind() == "if_statement")
        {
            weak = Some(self.weak(*next, name, project)?);
            taken.push(at + 1);
        }
        // Elsewhere the bytes are only handed to the key.
        let plain = format!("new SymmetricSecurityKey({name})");
        for (i, statement) in statements.iter().enumerate() {
            let mentions = walk(*statement)
                .into_iter()
                .filter(|n| n.kind() == "identifier" && self.text(*n) == name)
                .count();
            let keys = || {
                walk(*statement)
                    .into_iter()
                    .any(|n| n.kind() == "object_creation_expression" && self.canonical(n) == plain)
            };
            if !taken.contains(&i) && mentions > 0 && !(mentions == 1 && keys()) {
                return None;
            }
        }
        let decoded = Decoded {
            name,
            setting: setting.to_owned(),
            weak,
        };
        Some((decoded, taken))
    }

    fn weak(&self, node: Node<'t>, key: &str, project: &[&str]) -> Option<Weak> {
        if node.child_by_field_name("alternative").is_some()
            || !only_throws(node.child_by_field_name("consequence")?)
        {
            return None;
        }
        let condition = node.child_by_field_name("condition")?;
        let of = |kind: &str| -> Vec<Node<'t>> {
            walk(condition)
                .into_iter()
                .filter(|n| n.kind() == kind)
                .collect()
        };
        let numbers = of("integer_literal");
        let [shortest, distinct] = numbers[..] else {
            return None;
        };
        let texts = of("string_literal");
        let [text] = texts[..] else { return None };
        let helper = walk(condition)
            .into_iter()
            .filter(|n| n.kind() == "invocation_expression")
            .filter_map(|n| n.child_by_field_name("function"))
            .find(|f| f.kind() == "identifier")?;
        let helper = self.text(helper);
        let names = [
            ("SHORTEST", self.text(shortest)),
            ("DISTINCT", self.text(distinct)),
            ("TEXT", self.text(text)),
            ("HELPER", helper),
            ("KEY", key),
        ];
        let mut expected = WEAK.to_owned();
        for (name, value) in names {
            expected = expected.replace(name, value);
        }
        let tree = syntax::parse(&expected)?;
        let template = walk(tree.root_node())
            .into_iter()
            .find(|n| n.kind() == "if_statement")?
            .child_by_field_name("condition")?;
        let placeholder = self.literal(text)?;
        (leaves(condition, self.code) == leaves(template, &expected)
            && placeholder.is_ascii()
            && !placeholder.is_empty()
            && repeats(helper, project))
        .then_some(())?;
        Some(Weak {
            shortest: self.text(shortest).parse().ok()?,
            distinct: self.text(distinct).parse().ok()?,
            placeholder,
            repeated: true,
        })
    }
}

fn read(code: &str, project: &[&str]) -> Option<Jwt> {
    let tree = syntax::parse(code)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let body = walk(root).into_iter().find(|n| n.kind() == "block")?;
    let statements = named_children(body)
        .into_iter()
        .map(|s| match s.kind() {
            "global_statement" => s.named_child(0),
            _ => Some(s),
        })
        .collect::<Option<Vec<_>>>()?;
    let mut block = Block {
        code,
        locals: BTreeMap::new(),
        used: RefCell::default(),
        decoded: None,
    };
    for statement in &statements {
        if statement.kind() != "local_declaration_statement" {
            continue;
        }
        for node in walk(*statement) {
            if node.kind() != "variable_declarator" {
                continue;
            }
            let name = block.field(node, "name");
            let parts = named_children(node);
            if parts.len() == 2 && block.locals.insert(name, parts[1]).is_some() {
                return None;
            }
        }
    }
    let mut taken = Vec::new();
    if let Some((decoded, at)) = block.decode(&statements, project) {
        block.decoded = Some(decoded);
        taken = at;
    }
    let mut found = None;
    for (at, statement) in statements.iter().enumerate() {
        if taken.contains(&at) {
            continue;
        }
        let text = block.text(*statement);
        if text.contains("AddAuthentication") {
            if statement.kind() != "expression_statement" || found.is_some() {
                return None;
            }
            found = Some(block.registration(statement.named_child(0)?, project)?);
        } else if !matches!(
            statement.kind(),
            "expression_statement" | "local_declaration_statement"
        ) && walk(*statement)
            .iter()
            .any(|n| matches!(n.kind(), "throw_statement" | "throw_expression"))
        {
            // A check of the app that keeps it from starting.
            return None;
        }
    }
    for node in walk(body) {
        if node.kind() != "assignment_expression" {
            continue;
        }
        let left = block.field(node, "left");
        let head = left.split(['.', '[']).next().unwrap_or(left).trim();
        if block.locals.contains_key(head) || left.contains("Configuration[") {
            return None;
        }
    }
    // An object that was read is named where it is declared and read, only,
    // and where the options of the token writer keep the credentials.
    let kept: Vec<&str> = statements
        .iter()
        .flat_map(|s| event::keeps(&block, *s, project))
        .collect();
    for (name, reads) in block.used.borrow().iter() {
        let kept = kept.iter().filter(|k| *k == name).count();
        let named = walk(body)
            .into_iter()
            .filter(|n| n.kind() == "identifier" && block.text(*n) == *name)
            .filter(|n| {
                // `{ Name = value }` names a member, not the local.
                n.parent().is_none_or(|p| {
                    p.kind() != "assignment_expression" || p.child_by_field_name("left") != Some(*n)
                })
            })
            .count();
        if named != reads + 1 + kept {
            return None;
        }
    }
    found
}
