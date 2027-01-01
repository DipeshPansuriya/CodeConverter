//! Base classes of the project (rule 2.7).

use super::tests::{Converted, codes_of, convert, one, part_of};

fn all_text(converted: &Converted) -> String {
    converted
        .files
        .values()
        .flat_map(|f| &f.parts)
        .map(|p| p.text.as_str())
        .collect()
}

const MESSAGES: &str = r#"
public abstract class BaseMessage
{
    protected Guid _correlationId = Guid.NewGuid();
    public Guid CorrelationId() => _correlationId;
}
public abstract class BaseResponse : BaseMessage
{
    protected BaseResponse(Guid correlationId) { _correlationId = correlationId; }
    protected BaseResponse() { }
    public virtual int Kind { get; set; }
    public string Source { get; set; } = "api";
}
public class Answer : BaseResponse
{
    public Answer(Guid correlationId) : base(correlationId) { }
    public Answer() { Count = 2; }
    public int Count { get; set; }
    public string Text() => Source;
}
"#;

#[test]
fn an_abstract_base_only_shares_code() {
    let converted = convert(&one(MESSAGES));
    for name in ["BaseMessage.CorrelationId", "Answer.Answer", "Answer.Text"] {
        let codes = codes_of(&converted, name);
        assert!(
            !codes
                .iter()
                .any(|c| c == "BE-X006" || c == "STUB" || c == "HOLE"),
            "{name} {codes:?}"
        );
    }
    let text = all_text(&converted);
    // The struct has its own fields first, then those of its bases, nearest first.
    let at = |what: &str| {
        text.split("pub struct Answer {")
            .nth(1)
            .and_then(|t| t.split('}').next())
            .and_then(|t| t.find(what))
            .unwrap_or_else(|| panic!("{what}: {text}"))
    };
    assert!(
        at("Count:") < at("Source:") && at("Source:") < at("_correlationId:"),
        "{text}"
    );
    // The method of the base is there on the derived struct.
    let after = text
        .split("impl crate::A::Answer {")
        .nth(1)
        .unwrap_or_default();
    assert!(after.contains("pub fn CorrelationId(&self)"), "{text}");
}

#[test]
fn a_base_constructor_gives_its_values() {
    let converted = convert(&one(MESSAGES));
    let text = part_of(&converted, "A.cs", "Answer.Answer");
    assert!(text.contains("BaseResponse::new(correlationId"), "{text}");
    assert!(
        text.contains("_correlationId: conv_base._correlationId"),
        "{text}"
    );
    assert!(text.contains("Source: conv_base.Source"), "{text}");
}

#[test]
fn initialisers_of_a_base_without_a_constructor_are_kept() {
    let converted = convert(&one(r#"
public abstract class Named { public string Name { get; set; } = "none"; public int Size = 7; }
public class Box : Named { public Box() { } }
"#));
    let text = part_of(&converted, "A.cs", "Box.Box");
    assert!(
        text.contains("Name: \"none\".to_string()") && text.contains("Size: 7"),
        "{text}"
    );
}

#[test]
fn a_virtual_nothing_overrides_is_a_method() {
    let converted = convert(&one(r#"
public class Price { public virtual int Twice(int a) => a * 2; }
"#));
    let codes = codes_of(&converted, "Price.Twice");
    assert!(
        !codes.iter().any(|c| c == "BE-X006" || c == "STUB"),
        "{codes:?}"
    );
}

#[test]
fn an_override_hides_the_member_of_the_base() {
    let converted = convert(&one(r#"
public abstract class Shape { public virtual int Sides() => 0; }
public class Square : Shape { public override int Sides() => 4; }
public class Note { public override string ToString() => "note"; }
"#));
    for name in ["Square.Sides", "Note.ToString"] {
        let codes = codes_of(&converted, name);
        assert!(
            !codes.iter().any(|c| c == "BE-X006" || c == "STUB"),
            "{name} {codes:?}"
        );
    }
    let text = all_text(&converted);
    assert_eq!(text.matches("fn Sides(").count(), 2, "{text}");
}

/// What cannot be proven stays `BE-X006`, with the reason in the notes.
#[test]
fn what_is_not_proven_is_refused() {
    for (source, reason) in [
        // A value of the base could be any derived class.
        (
            "public abstract class B { public int N; public int M() => N; }\npublic class D : B { public int F() => 1; }\npublic class H { public B Held { get; set; } }",
            "used as a type",
        ),
        (
            "public class B { public int N; }\npublic class D : B { public new int N; public int F() => 1; }",
            "hides",
        ),
        (
            "public abstract class B { public abstract int F(); }\npublic class D : B { public override int F() => 1; }",
            "abstract",
        ),
        (
            "public class B { public override bool Equals(object o) => true; public override int GetHashCode() => 1; }\npublic class D : B { public int F() => 1; }",
            "equality",
        ),
        (
            "public class B<T> { public T V; }\npublic class D : B<int> { public int F() => 1; }",
            "generic",
        ),
        // `Shout` would call the override; a copy of it on the base cannot.
        (
            "public class B { public virtual int A() => 1; public int Twice() => A() * 2; }\npublic class D : B { public override int A() => 2; public int F() => 1; }",
            "overridden",
        ),
        (
            "public partial class B { public int N; }\npublic class D : B { public int F() => 1; }",
            "partial",
        ),
        (
            "[Marked]\npublic class B { public int N; }\npublic class D : B { public int F() => 1; }",
            "attribute",
        ),
    ] {
        let converted = convert(&one(source));
        let notes: Vec<&str> = converted
            .diagnostics
            .iter()
            .filter(|d| d.code.as_ref().is_some_and(|c| c.0 == "BE-X006"))
            .map(|d| d.message.as_str())
            .collect();
        assert!(
            notes.iter().any(|n| n.contains(reason)),
            "{reason}: {notes:?}"
        );
    }
}
