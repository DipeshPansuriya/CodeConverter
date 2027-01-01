//! A password hasher of the app by exact shape (rule book 2.17): the Identity
//! value of `PasswordHasher<T>` and, where the source has it, its check of old
//! rows (64-byte value, 16-byte salt, HMAC-SHA512 with a key of the code).
//! Names are free; every other token must be the one of the shape.
//!
//! Nothing calls this yet to write a route.

use super::super::behaviours::{named_children, walk};
use crate::csharp::syntax;

#[cfg(test)]
#[path = "auth_hash_tests.rs"]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hasher {
    pub(super) rounds: u32,
    /// The method that makes a value, and the one that checks it.
    pub(super) make: String,
    pub(super) check: String,
    /// Where the key of the old rows stands. The key itself is not kept.
    pub(super) old_key_line: Option<usize>,
}

/// `__NAME` stands for one token, the same everywhere in the shape.
const HEAD: &str = "class __Class : __Trait {
    private readonly PasswordHasher<object> __inner = new(
        Options.Create(new PasswordHasherOptions { IterationCount = __rounds }));
    public Task<byte[]> __make(string __word, byte[] __salt)
    { return Task.FromResult(Convert.FromBase64String(__inner.HashPassword(this, __word))); }
    public PasswordVerificationResult __check(string __word, byte[] __kept, byte[] __salt) {";

const OLD: &str = "if (__kept.Length == 64 && __salt.Length == 16) {
    var __bytes = Encoding.UTF8.GetBytes(__word);
    var __all = new byte[__bytes.Length + __salt.Length];
    __bytes.CopyTo(__all, 0);
    __salt.CopyTo(__all, __bytes.Length);
    var __wanted = HMACSHA512.HashData(Encoding.UTF8.GetBytes(\"__key\"), __all);
    return CryptographicOperations.FixedTimeEquals(__kept, __wanted)
        ? PasswordVerificationResult.SuccessRehashNeeded
        : PasswordVerificationResult.Failed;
}";

const TAIL: &str = "return __kept.Length == 0
    ? PasswordVerificationResult.Failed
    : __inner.VerifyHashedPassword(this, Convert.ToBase64String(__kept), __word); }";

const DISPOSE: &str = "public void Dispose() { }";

/// Whether the file declares a `PasswordHasher` of one type argument, which
/// would stand where Identity's is meant. A file that names it and does not
/// read counts as one that does.
fn declares_hasher(text: &str) -> bool {
    if !text.contains("PasswordHasher") {
        return false;
    }
    let Some(tree) = syntax::parse(text).filter(|t| !t.root_node().has_error()) else {
        return true;
    };
    walk(tree.root_node()).into_iter().any(|node| {
        let mut at = node.walk();
        node.kind().ends_with("_declaration")
            && node
                .child_by_field_name("name")
                .map(|n| syntax::source(n, text).trim_start_matches('@'))
                == Some("PasswordHasher")
            && node
                .children(&mut at)
                .any(|c| c.kind() == "type_parameter_list" && named_children(c).len() == 1)
    })
}

/// `class` is the whole declaration, `project` every source file.
pub(super) fn hasher(class: &str, project: &[&str]) -> Option<Hasher> {
    if project.iter().any(|text| declares_hasher(text)) {
        return None;
    }
    let mut code = syntax::code(class)?;
    let start = code.iter().position(|t| t.0 == "class")?;
    if !code[..start]
        .iter()
        .all(|t| matches!(t.0.as_str(), "public" | "internal" | "sealed"))
    {
        return None;
    }
    code.drain(..start);
    for old in [OLD, ""] {
        for dispose in [DISPOSE, ""] {
            let shape = format!("{HEAD} {old} {TAIL} {dispose} }}");
            let Some(names) = syntax::shaped(&code, &shape) else {
                continue;
            };
            let written = names.get("__rounds")?.0.replace('_', "");
            let rounds = written.parse().ok().filter(|r| *r > 0)?;
            return Some(Hasher {
                rounds,
                make: names.get("__make")?.0.clone(),
                check: names.get("__check")?.0.clone(),
                old_key_line: names.get("__key").map(|k| k.1),
            });
        }
    }
    None
}
