//! Article edit (row 3014): the helpers that give lists of rows, `AddRange`
//! and `RemoveRange` of them.

use conv_core::model::SourceFile;

use super::loops_tests::{BEGINS, BEHAVIOUR, REGISTERED};
use super::sets::with_edit;
use super::tracker_tests::{PLAIN, PROGRAM};
use crate::csharp::rules::tests::{codes_of, convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" /><PackageReference Include=\"Mediator.Abstractions\" Version=\"3.0.0\" /></ItemGroup></Project>";

const MEMBERS: &str = r#"public DbSet<Person> Persons => Set<Person>();
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Tag> Tags => Set<Tag>();
    public DbSet<ArticleTag> ArticleTags => Set<ArticleTag>();
    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<Article>(b => { b.HasIndex(x => x.Slug).IsUnique(); });
        modelBuilder.Entity<ArticleTag>(b =>
        {
            b.HasKey(t => new { t.ArticleId, t.TagId });
            b.HasOne(pt => pt.Article).WithMany(p => p.ArticleTags).HasForeignKey(pt => pt.ArticleId);
            b.HasOne(pt => pt.Tag).WithMany(t => t.ArticleTags).HasForeignKey(pt => pt.TagId);
        });
    }
}"#;

const CREATE: &str = r#"private static List<ArticleTag> GetArticleTagsToCreate(
        Article article,
        IEnumerable<string> articleTagList
    )
    {
        var articleTagsToCreate = new List<ArticleTag>();
        foreach (var tag in articleTagList.Distinct())
        {
            var at = article.ArticleTags?.FirstOrDefault(t => t.TagId == tag);
            if (at == null)
            {
                at = new ArticleTag
                {
                    Article = article,
                    ArticleId = article.ArticleId,
                    TagId = tag,
                };
                articleTagsToCreate.Add(at);
            }
        }

        return articleTagsToCreate;
    }"#;

const DELETE: &str = r#"private static List<ArticleTag> GetArticleTagsToDelete(
        Article article,
        IEnumerable<string> articleTagList
    )
    {
        var articleTagsToDelete = new List<ArticleTag>();
        foreach (var tag in article.ArticleTags)
        {
            var at = articleTagList.FirstOrDefault(t => t == tag.TagId);
            if (at == null)
            {
                articleTagsToDelete.Add(tag);
            }
        }

        return articleTagsToDelete;
    }"#;

const READ: &str = r#"var article = await context.Articles.Include(x => x.ArticleTags).Include(x => x.Author).Where(x => x.Slug == message.Slug).FirstOrDefaultAsync(cancellationToken);
        if (article == null) { throw new InvalidOperationException(); }
        var articleTagList = (message.Names ?? []).Distinct(StringComparer.Ordinal).ToArray();"#;

const MADE: &str = r#"var articleTagsToCreate = GetArticleTagsToCreate(article, articleTagList);
        var articleTagsToDelete = GetArticleTagsToDelete(article, articleTagList);
        if (context.ChangeTracker.Entries().First(x => x.Entity == article).State == EntityState.Modified
            || articleTagsToCreate.Count != 0
            || articleTagsToDelete.Count != 0)
        {
            article.UpdatedAt = DateTime.UtcNow;
        }"#;

const TAGS: &str = r#"var tagIds = articleTagsToCreate.Select(x => x.TagId).OfType<string>().Distinct().ToArray();
        var existingTagIds = await context.Tags.Where(x => x.TagId != null && tagIds.Contains(x.TagId)).Select(x => x.TagId!).ToHashSetAsync(cancellationToken);
        await context.Tags.AddRangeAsync(tagIds.Where(x => !existingTagIds.Contains(x)).Select(x => new Tag { TagId = x }), cancellationToken);"#;

const SAVE: &str = r#"await context.ArticleTags.AddRangeAsync(articleTagsToCreate, cancellationToken);
        context.ArticleTags.RemoveRange(articleTagsToDelete);
        await context.SaveChangesAsync(cancellationToken);"#;

const END: &str = "return Unit.Value;";

fn body() -> String {
    [READ, MADE, TAGS, SAVE, END].join("\n        ")
}

fn written(body: &str, helpers: &str, on: bool) -> String {
    written_on(PROGRAM, MANIFEST, body, helpers, on)
}

fn written_on(program: &str, manifest: &str, body: &str, helpers: &str, on: bool) -> String {
    source_of("public class Handler", program, manifest, body, helpers, on)
}

fn written_as(class: &str, body: &str, helpers: &str) -> String {
    source_of(class, PROGRAM, MANIFEST, body, helpers, true)
}

fn source_of(
    class: &str,
    program: &str,
    manifest: &str,
    body: &str,
    helpers: &str,
    on: bool,
) -> String {
    let context = format!("{BEGINS}    {MEMBERS}");
    let source = format!(
        r#"
using System;
using System.Collections.Generic;
using System.Linq;
using Mediator;
using System.Text.Json.Serialization;
using Microsoft.EntityFrameworkCore;
public class Person {{ public int PersonId {{ get; init; }} public string? Username {{ get; set; }} }}
public class Article
{{
    public int ArticleId {{ get; init; }}
    public string? Slug {{ get; set; }}
    public DateTime UpdatedAt {{ get; set; }}
    public Person? Author {{ get; init; }}
    [JsonIgnore] public List<ArticleTag> ArticleTags {{ get; init; }} = new();
}}
public class Tag {{ public string? TagId {{ get; init; }} [JsonIgnore] public List<ArticleTag> ArticleTags {{ get; init; }} = new(); }}
public class ArticleTag
{{
    public int ArticleId {{ get; init; }}
    public Article? Article {{ get; init; }}
    public string? TagId {{ get; init; }}
    public Tag? Tag {{ get; init; }}
}}
{context}

public record Command(string Slug, string[]? Names) : IRequest;
{class}(Db context, ICurrent current) : IRequestHandler<Command>
{{
    public async ValueTask<Unit> Handle(Command message, CancellationToken cancellationToken)
    {{
        {body}
    }}

    {helpers}
}}
"#
    );
    let mut files = one(&source);
    files.push(SourceFile::new(
        "Program.cs",
        program.replace("var app", REGISTERED),
    ));
    files.push(SourceFile::new(
        "ICurrent.cs",
        "#nullable enable\npublic interface ICurrent { int? Id(); }\n",
    ));
    files.push(SourceFile::new(
        "Current.cs",
        format!("#nullable enable\nusing Microsoft.AspNetCore.Http;\n{BEHAVIOUR}\n{PLAIN}\n"),
    ));
    with_edit(on, || {
        let done = convert_project(&files, &[("App.csproj", manifest)]);
        let part = part_of(&done, "A.cs", "Handler.Handle");
        format!("{part}\n// codes: {:?}", codes_of(&done, "Handler.Handle"))
    })
}

fn helpers() -> String {
    format!("{CREATE}\n\n    {DELETE}")
}

#[test]
fn the_lists_of_an_edit_are_written_out_and_saved() {
    let text = written(&body(), &helpers(), true);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("let conv_rows_articleTagsToCreate"), "{text}");
    assert!(text.contains("conv_tracked.remove("), "{text}");
    assert!(text.contains(".save_ordinal().await"), "{text}");
    assert!(text.contains("BE-W023"), "{text}");
}

#[test]
fn nothing_opens_before_the_review_of_the_edit() {
    let text = written(&body(), &helpers(), false);
    assert!(text.contains("BE-X"), "{text}");
}

#[test]
fn a_sql_server_project_keeps_the_edit_closed() {
    let program = PROGRAM.replace("UseSqlite", "UseSqlServer");
    let manifest = MANIFEST.replace(
        "EntityFrameworkCore.Sqlite",
        "EntityFrameworkCore.SqlServer",
    );
    assert_ne!((program.as_str(), manifest.as_str()), (PROGRAM, MANIFEST));
    let text = written_on(&program, &manifest, &body(), &helpers(), true);
    assert!(text.contains("BE-X"), "{text}");
    assert!(!text.contains("conv_tracked"), "{text}");
}

#[test]
fn a_database_that_is_not_certain_keeps_the_edit_closed() {
    let one = "o.UseSqlite(builder.Configuration.GetConnectionString(\"Db\"))";
    let two = "{ if (args.Length > 0) o.UseSqlite(\"a\"); else o.UseNpgsql(\"b\"); }";
    let program = PROGRAM.replace(one, two);
    assert_ne!(program, PROGRAM);
    let text = written_on(&program, MANIFEST, &body(), &helpers(), true);
    assert!(text.contains("BE-X"), "{text}");
    assert!(!text.contains("conv_tracked"), "{text}");
}

#[test]
fn a_helper_of_any_other_shape_is_refused() {
    for (from, to, why) in [
        (
            "articleTagsToCreate.Add(at);",
            "articleTagsToCreate.Add(at); article.Slug = tag;",
            "changes something else",
        ),
        ("t.TagId == tag)", "t.TagId != tag)", "another test"),
        ("TagId = tag,", "TagId = \"one\",", "another value"),
        ("ArticleId = article.ArticleId,", "", "a member left out"),
        (
            "articleTagsToDelete.Add(tag);",
            "articleTagsToDelete.Add(tag); tag.Tag = null;",
            "a row changed",
        ),
        (
            "IEnumerable<string> articleTagList\n",
            "ref IEnumerable<string> articleTagList\n",
            "the list by reference",
        ),
    ] {
        let other = helpers().replacen(from, to, 1);
        assert_ne!(other, helpers(), "{why}");
        let text = written(&body(), &other, true);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

#[test]
fn a_helper_is_taken_only_for_the_tracked_row_with_its_rows_loaded() {
    for (from, to, why) in [
        (
            ".Include(x => x.ArticleTags)",
            "",
            "the rows are not loaded",
        ),
        (
            "var articleTagsToCreate = GetArticleTagsToCreate(article,",
            "var other = new Article();\n        var articleTagsToCreate = GetArticleTagsToCreate(other,",
            "an article that is not tracked",
        ),
        (
            "GetArticleTagsToCreate(article, articleTagList)",
            "GetArticleTagsToCreate(article, ref articleTagList)",
            "passed by reference",
        ),
    ] {
        let other = body().replacen(from, to, 1);
        assert_ne!(other, body(), "{why}");
        let text = written(&other, &helpers(), true);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

#[test]
fn the_two_kinds_of_list_do_not_mix_and_the_collection_is_not_read_after() {
    let save = "await context.SaveChangesAsync(cancellationToken);";
    for (from, to, why) in [
        (
            "RemoveRange(articleTagsToDelete)",
            "RemoveRange(articleTagsToCreate)",
            "new rows removed",
        ),
        (
            "AddRangeAsync(articleTagsToCreate,",
            "AddRangeAsync(articleTagsToDelete,",
            "tracked rows added",
        ),
        (
            save,
            "context.ArticleTags.RemoveRange(articleTagsToDelete);\n        await context.SaveChangesAsync(cancellationToken);",
            "removed twice",
        ),
        (
            save,
            "if (article.ArticleTags.Count != 0) { article.Slug = \"x\"; }\n        await context.SaveChangesAsync(cancellationToken);",
            "the collection EF has changed",
        ),
    ] {
        let other = body().replacen(from, to, 1);
        assert_ne!(other, body(), "{why}");
        let text = written(&other, &helpers(), true);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

/// The body with `asked` before the helpers are called.
fn with_statement(asked: &str) -> String {
    body().replacen(
        "var articleTagsToCreate",
        &format!("{asked}\n        var articleTagsToCreate"),
        1,
    )
}

fn asking(test: &str) -> String {
    with_statement(&format!(
        "if ({test}) {{ throw new InvalidOperationException(); }}"
    ))
}

/// F1 of the security review: a lambda's parameter is no parameter of the
/// function, so what it reads of the back reference is seen.
#[test]
fn a_back_reference_read_in_a_lambda_is_refused() {
    for test in [
        "article.ArticleTags.Any((t) => t.Article == null)",
        "article.ArticleTags.Any(t => t.Article == null)",
        "article.ArticleTags.Any((ArticleTag t) => t.Article == null)",
        "article.ArticleTags.Any((message) => message.Article == null)",
        "article.ArticleTags.Any((a) => article.ArticleTags.Any((t) => t.Article == null))",
    ] {
        let text = written(&asking(test), &helpers(), true);
        assert!(text.contains("BE-X"), "{test}: {text}");
    }
    let local = with_statement("bool Bad(ArticleTag t) => t.Article == null;");
    let text = written(&local, &helpers(), true);
    assert!(text.contains("BE-X"), "local function: {text}");
    // The same shape on a column converts, so the refusal is the reference.
    let text = written(
        &asking("article.ArticleTags.Any((t) => t.TagId == null)"),
        &helpers(),
        true,
    );
    assert!(!text.contains("BE-X"), "{text}");
}

#[test]
fn a_helper_of_a_class_in_parts_is_refused() {
    let text = written(&body(), &helpers(), true);
    assert!(!text.contains("BE-X"), "{text}");
    let text = written_as("public partial class Handler", &body(), &helpers());
    assert!(text.contains("BE-X"), "{text}");
}

#[test]
fn a_second_name_for_the_collection_is_refused() {
    for kept in ["var tags = article.ArticleTags;", "var same = article;"] {
        let text = written(&with_statement(kept), &helpers(), true);
        assert!(text.contains("BE-X"), "{kept}: {text}");
    }
}
