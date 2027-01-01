//! LINQ over a list the body holds, written out as a list.

use crate::csharp::rules::tests::{convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup></Project>";

fn written(body: &str) -> String {
    let source = format!(
        r#"
using System;
using System.Collections.Generic;
using System.Linq;
public class Tag {{ public string? Name {{ get; set; }} public int Id {{ get; set; }} }}
public class Post {{ public List<Tag> Tags {{ get; set; }} = new(); }}
public static class Names
{{
    public static string[] Of(Post post, string[]? given, bool set)
    {{
        {body}
    }}
}}
"#
    );
    let done = convert_project(&one(&source), &[("App.csproj", MANIFEST)]);
    part_of(&done, "A.cs", "Names.Of")
}

const CHOSEN: &str = r#"var names = (
            set
                ? (given ?? [])
                : post.Tags.Where(x => x.Name is not null).Select(x => x.Name!)
        )
            .Distinct(StringComparer.Ordinal)
            .ToArray();
        return names;"#;

#[test]
fn a_chosen_list_is_filtered_mapped_and_taken_once_each() {
    let text = written(CHOSEN);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("unwrap_or_default()"), "{text}");
    assert!(text.contains("if let Some(conv_value)"), "{text}");
    assert!(text.contains("conv_seen.insert("), "{text}");
}

#[test]
fn the_text_values_of_a_list_are_those_that_are_there() {
    let text =
        written("return post.Tags.Select(x => x.Name).OfType<string>().Distinct().ToArray();");
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains(".flatten()"), "{text}");
}

#[test]
fn a_list_that_could_differ_from_the_one_of_net_is_refused() {
    for (body, why) in [
        (
            "return post.Tags.Select(x => x.Name!).ToArray();",
            "a null that stays in the array",
        ),
        (
            "return post.Tags.Where(x => x.Id > 0).Select(x => x.Name!).ToArray();",
            "another property was asked",
        ),
        (
            "return (given ?? []).Distinct(StringComparer.OrdinalIgnoreCase).ToArray();",
            "another comparer",
        ),
        (
            "var lazy = (given ?? []).Distinct(); return lazy.ToArray();",
            "a query that is not run yet",
        ),
        (
            "return post.Tags.Where(x => Keep(x.Name)).Select(x => x.Id.ToString()).ToArray();",
            "a lambda that calls",
        ),
        (
            "return post.Tags.Where(x => x.Id > 0).ToArray();",
            "the same objects, which a copy is not",
        ),
    ] {
        let text = written(body);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}
