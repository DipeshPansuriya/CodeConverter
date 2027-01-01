//! `Contains` in a query, `ToHashSetAsync` and `!set.Contains` (row 3014).

use super::sets::with_edit;
use conv_core::model::SourceFile;

use crate::csharp::rules::tests::{convert, convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup></Project>";

fn written(body: &str, on: bool) -> String {
    let source = format!(
        r#"
using System;
using System.Collections.Generic;
using System.Linq;
public static class Names
{{
    public static string[] Of(string[] given, HashSet<string> from)
    {{
        {body}
    }}
}}
"#
    );
    with_edit(on, || {
        let done = convert_project(&one(&source), &[("App.csproj", MANIFEST)]);
        part_of(&done, "A.cs", "Names.Of")
    })
}

const ABSENT: &str =
    "var seen = new HashSet<string>(); return given.Where(x => !seen.Contains(x)).ToArray();";

#[test]
fn the_rows_a_set_of_the_body_does_not_hold_are_kept() {
    let text = written(ABSENT, true);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("if !seen.contains(&x)"), "{text}");
}

#[test]
fn nothing_opens_before_the_review() {
    let text = written(ABSENT, false);
    assert!(text.contains("BE-X"), "{text}");
}

#[test]
fn a_set_that_may_compare_in_another_way_is_refused() {
    for (body, why) in [
        (
            "return given.Where(x => !from.Contains(x)).ToArray();",
            "a set of the caller",
        ),
        (
            "var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase); return given.Where(x => !seen.Contains(x)).ToArray();",
            "another comparer",
        ),
        (
            "var seen = new HashSet<string>(); seen = from; return given.Where(x => !seen.Contains(x)).ToArray();",
            "given another set later",
        ),
        (
            "var seen = from; return given.Where(x => !seen.Contains(x)).ToArray();",
            "a copy of the caller's set",
        ),
    ] {
        let text = written(body, true);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

/// A controller action of a project with one table of text keys.
fn action(body: &str, on: bool) -> String {
    action_on("UseSqlite", body, on)
}

fn action_on(provider: &str, body: &str, on: bool) -> String {
    let model = r#"#nullable enable
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class Label { public string LabelId { get; set; } = ""; }
public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Label> Labels => Set<Label>();
}
"#;
    let program = r#"using Microsoft.EntityFrameworkCore;
using Shop;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDbContext<ShopContext>(o => o.PROVIDER("Data Source=shop.db"));
var app = builder.Build();
app.MapControllers();
app.Run();
"#;
    let app = format!(
        r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;
namespace Shop;
[Route("labels")]
public class LabelsController(ShopContext context) : ControllerBase
{{
    [HttpGet]
    public async Task<string[]> Get(string[] ids)
    {{
        {body}
    }}
}}
"#
    );
    let program = program.replace("PROVIDER", provider);
    with_edit(on, || {
        convert(&[
            SourceFile::new("Program.cs", program.as_str()),
            SourceFile::new("Model.cs", model),
            SourceFile::new("Labels.cs", app.as_str()),
        ])
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("Labels.rs"))
        .map(|(_, f)| f.render().text)
        .collect()
    })
}

const HELD: &str = "var held = await context.Labels.Select(x => x.LabelId).ToHashSetAsync(); return ids.Where(x => !held.Contains(x)).ToArray();";

#[test]
fn a_query_of_one_column_is_read_into_a_set() {
    let text = action(HELD, true);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(
        text.contains("collect::<std::collections::HashSet<_>>()"),
        "{text}"
    );
    assert!(text.contains("if !held.contains(&x)"), "{text}");
    assert!(action(HELD, false).contains("BE-X"));
}

#[test]
fn a_set_of_rows_or_with_a_comparer_is_refused() {
    for body in [
        "var held = await context.Labels.ToHashSetAsync(); return ids;",
        "var held = await context.Labels.Select(x => x.LabelId).ToHashSetAsync(StringComparer.OrdinalIgnoreCase); return ids.Where(x => !held.Contains(x)).ToArray();",
    ] {
        let text = action(body, true);
        assert!(text.contains("BE-X"), "{body}: {text}");
    }
}

#[test]
fn a_list_of_the_body_is_asked_of_the_column_as_one_value() {
    let body = "var held = await context.Labels.Where(x => x.LabelId != null && ids.Contains(x.LabelId!)).Select(x => x.LabelId).ToListAsync(); return ids;";
    // A read: open with the switch off.
    let text = action(body, false);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("IN (SELECT"), "{text}");
    assert!(text.contains("json_each("), "{text}");
    assert!(text.contains("serde_json::json!(&(ids))"), "{text}");
}

#[test]
fn a_contains_with_no_exact_query_is_refused() {
    for (body, why) in [
        (
            "var held = await context.Labels.Where(x => !ids.Contains(x.LabelId)).ToListAsync(); return ids;",
            "negated",
        ),
        (
            "var held = await context.Labels.Where(x => x.LabelId.Contains(\"a\")).ToListAsync(); return ids;",
            "text within the column",
        ),
        (
            "var held = await context.Labels.Where(x => x.LabelId.Contains(x.LabelId)).ToListAsync(); return ids;",
            "a value of the row",
        ),
        (
            "var held = await context.Labels.Where(x => ids.Contains(x.LabelId, StringComparer.OrdinalIgnoreCase)).ToListAsync(); return ids;",
            "a comparer",
        ),
        (
            "var some = new List<int>(); var held = await context.Labels.Where(x => some.Contains(x.LabelId)).ToListAsync(); return ids;",
            "another type",
        ),
    ] {
        let text = action(body, true);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

#[test]
fn a_contains_waits_for_the_review_where_the_body_saves_and_asks_sql_server_by_openjson() {
    let asked =
        "var held = await context.Labels.Where(x => ids.Contains(x.LabelId)).ToListAsync();";
    let saving = format!("{asked} await context.SaveChangesAsync(); return ids;");
    assert!(action(&saving, false).contains("BE-X"));
    let read = format!("{asked} return ids;");
    let text = action_on("UseSqlServer", &read, false);
    assert!(!text.contains("BE-X"), "{text}");
    // The statement is written in pieces around the parameter.
    for piece in [
        "IN (SELECT [value] FROM OPENJSON(",
        ") WITH ([value] nvarchar(max) '$'))",
    ] {
        assert!(text.contains(piece), "{text}");
    }
    // An edit is not reviewed there: its query in a body that saves, and its set, stay.
    for body in [saving.as_str(), HELD] {
        let text = action_on("UseSqlServer", body, true);
        assert!(text.contains("BE-X"), "{body}: {text}");
    }
}
