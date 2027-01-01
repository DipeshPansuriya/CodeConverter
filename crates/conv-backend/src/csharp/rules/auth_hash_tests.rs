//! The password hasher by shape. The key and the passwords are made up.

use super::{Hasher, hasher};

const WITH_OLD: &str = r#"
public sealed class Secrets : ISecrets
{
    private readonly PasswordHasher<object> core = new(
        Options.Create(new PasswordHasherOptions { IterationCount = 150_000 })
    );

    public Task<byte[]> Make(string word, byte[] spice)
    {
        return Task.FromResult(Convert.FromBase64String(core.HashPassword(this, word)));
    }

    public PasswordVerificationResult Check(string word, byte[] kept, byte[] spice)
    {
        // old rows
        if (kept.Length == 64 && spice.Length == 16)
        {
            var first = Encoding.UTF8.GetBytes(word);
            var all = new byte[first.Length + spice.Length];
            first.CopyTo(all, 0);
            spice.CopyTo(all, first.Length);
            var wanted = HMACSHA512.HashData(Encoding.UTF8.GetBytes("made-up-pepper"), all);
            return CryptographicOperations.FixedTimeEquals(kept, wanted)
                ? PasswordVerificationResult.SuccessRehashNeeded
                : PasswordVerificationResult.Failed;
        }

        return kept.Length == 0
            ? PasswordVerificationResult.Failed
            : core.VerifyHashedPassword(this, Convert.ToBase64String(kept), word);
    }

    public void Dispose() { }
}
"#;

fn read(code: &str) -> Option<Hasher> {
    hasher(code, &[code])
}

#[test]
fn rounds_names_and_the_place_of_the_key_are_read() {
    let found = read(WITH_OLD).expect("read");
    assert_eq!(found.rounds, 150_000);
    assert_eq!(
        (found.make.as_str(), found.check.as_str()),
        ("Make", "Check")
    );
    assert_eq!(found.old_key_line, Some(22));
    assert!(!format!("{found:?}").contains("pepper"));
}

#[test]
fn without_old_rows_and_without_dispose() {
    let start = WITH_OLD.find("        // old rows").expect("start");
    let end = WITH_OLD.find("        return kept.Length").expect("end");
    let code = format!("{}{}", &WITH_OLD[..start], &WITH_OLD[end..]);
    let code = code.replace("    public void Dispose() { }\n", "");
    assert_eq!(read(&code).expect("read").old_key_line, None);
}

#[test]
fn a_hasher_that_differs_in_one_point_closes() {
    for (from, to) in [
        ("kept.Length == 64", "kept.Length == 32"),
        ("spice.Length == 16", "spice.Length >= 16"),
        (" && spice", " || spice"),
        (
            "FixedTimeEquals(kept, wanted)",
            "FixedTimeEquals(wanted, wanted)",
        ),
        (
            "? PasswordVerificationResult.SuccessRehashNeeded",
            "? PasswordVerificationResult.Success",
        ),
        (
            ": PasswordVerificationResult.Failed;\n        }",
            ": PasswordVerificationResult.Success;\n        }",
        ),
        ("kept.Length == 0", "kept.Length == 1"),
        ("HMACSHA512", "HMACSHA256"),
        ("spice.CopyTo(all, first.Length);", "spice.CopyTo(all, 0);"),
        (
            "IterationCount = 150_000",
            "IterationCount = 150_000, CompatibilityMode = M.V2",
        ),
        ("IterationCount = 150_000", "IterationCount = Rounds"),
        ("\"made-up-pepper\"", "Pepper"),
        (
            "var first",
            "if (word == \"x\") { return PasswordVerificationResult.Success; } var first",
        ),
        (
            "public void Dispose() { }",
            "public void Dispose() { Log(); }",
        ),
    ] {
        assert!(WITH_OLD.contains(from), "{from}");
        assert!(read(&WITH_OLD.replacen(from, to, 1)).is_none(), "{to}");
    }
}

#[test]
fn a_hasher_of_the_project_in_place_of_identity_closes() {
    let own = "class PasswordHasher<T> { }";
    assert!(hasher(WITH_OLD, &[WITH_OLD, own]).is_none());
}

/// Security review H2: the class is the project's however its name is written.
#[test]
fn a_hasher_of_the_project_closes_however_it_is_declared() {
    for own in [
        "class PasswordHasher<T> { }",
        "class /* x */ PasswordHasher<T> { }",
        "class PasswordHasher<T /* x */> { }",
        "class PasswordHasher<[Own] in T> { }",
        "class\n/// <summary>own</summary>\nPasswordHasher<T> { }",
        "class @PasswordHasher<T> { }",
        "public partial class PasswordHasher<TUser> where TUser : class { }",
        "namespace A { public static class B { public sealed class PasswordHasher<T> { } } }",
        "public record PasswordHasher<T>(int Rounds);",
        "public record struct PasswordHasher<T>(int Rounds);",
        "public struct PasswordHasher<T> { }",
        "public interface PasswordHasher<T> { }",
        "public delegate void PasswordHasher<T>(T x);",
        "class PasswordHasher<T> { ",
    ] {
        assert!(hasher(WITH_OLD, &[WITH_OLD, own]).is_none(), "{own}");
    }
    // Another arity is another type: the library's stays.
    for other in [
        "class PasswordHasher { }",
        "class PasswordHasher<T, U> { }",
        "// class PasswordHasher<T> is not here\nclass A { }",
        "class A { string B = \"class PasswordHasher<T>\"; }",
    ] {
        assert!(hasher(WITH_OLD, &[WITH_OLD, other]).is_some(), "{other}");
    }
}
