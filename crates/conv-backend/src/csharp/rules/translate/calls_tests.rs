//! A call of a static or extension method that another file declares (row
//! 2920): found as C# finds it, or the body is refused.

use conv_core::model::SourceFile;

use super::loops_tests::{AUTHOR, CONTEXT, END, FOUND, MANIFEST, MODEL, PROGRAM};
use crate::csharp::rules::tests::{convert_project, one, part_of};

const SLUG: &str = r#"
namespace Shop.Text;

public static class Slug
{
    public static string? GenerateSlug(this string? phrase)
    {
        if (phrase is null)
        {
            return null;
        }
        return phrase.ToLowerInvariant();
    }
}
"#;

/// The handler of a project that also has `files`.
fn written(using: &str, files: &[&str], call: &str) -> String {
    let source = format!(
        r#"{using}
{MODEL}
{CONTEXT}
public class Handler(Db context) : IRequestHandler<Command, Envelope>
{{
    public async ValueTask<Envelope> Handle(Command message, CancellationToken cancellationToken)
    {{
{AUTHOR}{FOUND}        var slug = {call};
        var post = new Post {{ Author = author, Title = message.Title, Slug = slug }};
        await context.Posts.AddAsync(post, cancellationToken);
{END}
    }}
}}
"#
    );
    let mut all = one(&source);
    all.push(SourceFile::new("Program.cs", PROGRAM));
    for (at, text) in files.iter().enumerate() {
        all.push(SourceFile::new(format!("Text{at}.cs"), *text));
    }
    let done = convert_project(&all, &[("App.csproj", MANIFEST)]);
    part_of(&done, "A.cs", "Handler.Handle")
}

const USING: &str = "using Shop.Text;";

#[test]
fn a_method_of_another_file_is_called_in_both_spellings() {
    for call in [
        "message.Title.GenerateSlug()",
        "Slug.GenerateSlug(message.Title)",
    ] {
        let text = written(USING, &[SLUG], call);
        assert!(!text.contains("BE-X"), "{call}: {text}");
        assert!(text.contains("Slug::GenerateSlug("), "{call}: {text}");
    }
}

#[test]
fn a_call_that_c_sharp_may_bind_elsewhere_is_refused() {
    let refused = |why: &str, using: &str, files: &[&str], call: &str| {
        let text = written(using, files, call);
        assert!(text.contains("BE-X"), "{why}: {text}");
    };
    let call = "message.Title.GenerateSlug()";
    refused("not imported", "", &[SLUG], call);
    let second = SLUG.replace("class Slug", "class Other");
    refused("two of the name", USING, &[SLUG, &second], call);
    let normalize = SLUG.replace("GenerateSlug", "Normalize");
    refused(
        "string has the name",
        USING,
        &[&normalize],
        "message.Title.Normalize()",
    );
    // `string`'s own `Trim` is bound, not the project's.
    let trim = SLUG.replace("GenerateSlug", "Trim");
    let text = written(USING, &[&trim], "message.Title.Trim()");
    assert!(!text.contains("Slug::"), "{text}");
    let other = SLUG.replace("this string? phrase", "this object? phrase");
    refused("another receiver", USING, &[&other], call);
    let plain = SLUG.replace("this string? phrase", "string? phrase");
    refused("no extension", USING, &[&plain], call);
    let strict = SLUG.replace("this string? phrase", "this string phrase");
    refused(
        "null for a plain string",
        USING,
        &[&strict],
        "((string?)null).GenerateSlug()",
    );
}
