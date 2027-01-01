//! A parameter a call leaves out takes the value its declaration writes.

use crate::csharp::rules::tests::{convert_project, one, part_of};

/// The written text of `Maker.Go`, `method` being its source.
fn made(method: &str) -> String {
    let source = format!(
        r#"
public record Query(string? Tag, int? Limit, bool IsFeed = false);
public record Marks(string Name = "all", int Size = 20, long Big = -1, int? Page = default, string? Note = null, string Word = Names.Word);
public record Odd(string Name, double Rate = 1.5, int Size = Names.Start + 1, string Path = @"a", int Wrong = default(long));
public static class Names {{ public const string Word = "w"; public const int Start = 1; }}
public class Maker
{{
    {method}
}}
"#
    );
    part_of(&convert_project(&one(&source), &[]), "A.cs", "Maker.Go")
}

#[test]
fn a_left_out_parameter_takes_its_default() {
    let text = made("public Query Go(string tag) => new Query(tag, 1);");
    assert!(text.contains("IsFeed: false"), "{text}");
    let text = made("public Marks Go() => new Marks();");
    for value in [
        "Name: \"all\".to_string()",
        "Size: 20",
        "Big: -1",
        "Page: None",
        "Note: None",
        "Names::Word.to_owned()",
    ] {
        assert!(text.contains(value), "{value} {text}");
    }
}

#[test]
fn an_argument_may_be_named_in_its_order() {
    let text = made("public Query Go(string tag) => new Query(tag, Limit: 2, IsFeed: true);");
    assert!(text.contains("Limit: Some(2), IsFeed: true"), "{text}");
    let text = made("public Marks Go() => new Marks(Size: 5);");
    assert!(text.contains("Size: 5"), "{text}");
    assert!(text.contains("Name: \"all\".to_string()"), "{text}");
}

#[test]
fn an_initializer_may_set_a_left_out_parameter() {
    let text = made("public Query Go(string tag) => new Query(tag, 1) { IsFeed = true };");
    assert!(text.contains("Limit: Some(1), IsFeed: true"), "{text}");
    assert!(!text.contains("BE-X"), "{text}");
}

#[test]
fn what_is_not_read_exactly_is_refused() {
    for method in [
        // Defaults that are no literal, constant or `default` of the type.
        "public Odd Go() => new Odd(\"a\");",
        // A required parameter left out.
        "public Query Go() => new Query(\"a\");",
        // Names out of order would be evaluated in another order.
        "public Query Go() => new Query(Limit: 1, Tag: \"a\");",
        "public Query Go() => new Query(\"a\", Other: 1);",
        "public Query Go() => new Query(\"a\", 1, false, true);",
        // The initializer drops an argument, which C# has evaluated.
        "public Query Go() => new Query(\"a\", 1) { Tag = \"b\" };",
    ] {
        let text = made(method);
        assert!(text.contains("BE-X"), "{method} {text}");
    }
}

#[test]
fn a_constructor_of_an_exception_takes_its_defaults() {
    let source = one(r#"
public class Bad : Exception { public Bad(string field, string why = "taken") : base(why) { } }
public class Maker
{
    public void Go() { throw new Bad("a"); }
}
"#);
    let text = part_of(&convert_project(&source, &[]), "A.cs", "Maker.Go");
    assert!(
        text.contains("\"a\".to_string(), \"taken\".to_string()"),
        "{text}"
    );
}
