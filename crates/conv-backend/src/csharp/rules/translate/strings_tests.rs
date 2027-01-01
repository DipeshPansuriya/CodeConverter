//! `strings.rs`: the written code is compiled with `rustc` and asked for the
//! values .NET gave (`strings_values.txt`, made by .NET 10).

use std::process::Command;

use crate::csharp::rules::tests::{convert_project, one, part_of};

const SLUG: &str = r#"
public static partial class Slug
{
    public static string? GenerateSlug(this string? phrase)
    {
        if (phrase is null)
        {
            return null;
        }
        var str = phrase.ToLowerInvariant();
        str = InvalidCharsRegex().Replace(str, "");
        str = MultipleSpacesRegex().Replace(str, " ").Trim();
        str = str[..(str.Length <= 45 ? str.Length : 45)].Trim();
        str = TrimRegex().Replace(str, "-");
        return str;
    }

    [GeneratedRegex("[^a-z0-9\\s-]")]
    private static partial Regex InvalidCharsRegex();

    [GeneratedRegex("\\s+")]
    private static partial Regex MultipleSpacesRegex();

    [GeneratedRegex("\\s")]
    private static partial Regex TrimRegex();
}
"#;

fn written(source: &str) -> String {
    part_of(
        &convert_project(&one(source), &[]),
        "A.cs",
        "Slug.GenerateSlug",
    )
}

#[test]
fn a_pattern_without_an_exact_form_is_refused() {
    for pattern in [
        r"\\w+",
        r"\\d",
        ".",
        "a|b",
        "(a)",
        "a*",
        "[a-z]{2}",
        r"[\\p{L}]",
        "^a",
        "[a-[b]]",
        "ab",
    ] {
        let source = SLUG.replace(r#"("\\s")"#, &format!("(\"{pattern}\")"));
        let text = written(&source);
        assert!(text.contains("unimplemented!"), "{pattern} {text}");
    }
    let options = SLUG.replace(r#"("\\s")"#, r#"("\\s", RegexOptions.IgnoreCase)"#);
    assert!(written(&options).contains("unimplemented!"));
}

/// Code points in hex, `-` for none.
fn coded(field: &str) -> String {
    field
        .split('.')
        .filter(|c| *c != "-")
        .map(|c| format!("\\u{{{c}}}"))
        .collect()
}

#[test]
fn the_slug_is_the_one_dotnet_makes() {
    let part = written(SLUG);
    assert!(!part.contains("unimplemented!"), "{part}");
    let cases: Vec<String> = include_str!("strings_values.txt")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(input, out)| format!("(\"{}\", \"{}\")", coded(input), coded(out)))
        .collect();
    assert!(cases.len() > 20);
    let program = format!(
        "#[derive(Debug)] pub struct AppError; impl AppError {{ fn internal(_: &str) -> Self {{ AppError }} }}\npub type AppResult<T> = Result<T, AppError>;\npub struct Slug;\nimpl Slug {{\n{part}\n}}\nfn main() {{ for (input, out) in [{}] {{ assert_eq!(Slug::GenerateSlug(Some(input.to_string())).unwrap().as_deref(), Some(out), \"{{input:?}}\"); }} }}\n",
        cases.join(", ")
    );
    let folder = std::env::temp_dir().join(format!("conv-slug-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("slug.rs"), program).unwrap();
    let built = Command::new("rustc")
        .args(["--edition", "2024", "-o", "slug", "slug.rs"])
        .current_dir(&folder)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr).into_owned();
    let ran = built
        .status
        .success()
        .then(|| Command::new(folder.join("slug")).output().unwrap());
    std::fs::remove_dir_all(&folder).unwrap();
    let ran = ran.unwrap_or_else(|| panic!("{said}"));
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}
