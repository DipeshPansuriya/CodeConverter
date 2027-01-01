//! Columns of a row read with `Include`, assigned before the save.

use super::loops_tests::{BEGINS, BEHAVIOUR, REGISTERED};
use super::tracker_tests::{CONTEXT, PLAIN, PROGRAM, written_with};

const EDIT: &str = r#"var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken) ?? throw new InvalidOperationException();
        article.Title = article.Slug ?? article.Title;
        article.Slug = message.Slug;
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

fn written(body: &str) -> String {
    let unique = CONTEXT.replace(
        "    public DbSet<Person>",
        "    protected override void OnModelCreating(ModelBuilder b) { b.Entity<Article>().HasIndex(x => x.Slug).IsUnique(); }\n    public DbSet<Person>",
    );
    written_with(&unique, PLAIN, PROGRAM, body)
}

#[test]
fn a_column_of_a_unique_index_is_set_as_one_and_no_other_is() {
    let text = written(EDIT);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("conv_tracked.keep("), "{text}");
    let calls: Vec<&str> = text
        .split("conv_tracked.set")
        .skip(1)
        .map(|call| {
            if call.starts_with("_unique(") && call.contains("\"\\\"Slug\\\"\"") {
                "unique"
            } else if call.starts_with('(') && call.contains("\"\\\"Title\\\"\"") {
                "plain"
            } else {
                "wrong"
            }
        })
        .collect();
    assert_eq!(calls, ["plain", "unique"], "{text}");
}

#[test]
fn an_assignment_the_save_would_not_write_as_an_update_is_refused() {
    let edit = |from: &str, to: &str| written(&EDIT.replace(from, to));
    let slug = "article.Slug = message.Slug;";
    for (to, why) in [
        ("article.ArticleId = message.Id;", "the key"),
        ("article.Author = null;", "a navigation"),
        ("article.Slug += message.Slug;", "compound"),
        (
            "article.Slug = message.Slug; context.Articles.Remove(article);",
            "removed too",
        ),
    ] {
        let text = edit(slug, to);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
    let save = "await context.SaveChangesAsync(cancellationToken);";
    let late = edit(save, &format!("{save} article.Title = \"late\";"));
    assert!(late.contains("BE-X"), "after the save: {late}");
}

const STATE: &str = "if (context.ChangeTracker.Entries().First(x => x.Entity == article).State == EntityState.Modified) { article.Title = \"changed\"; }";

#[test]
fn whether_the_row_changed_is_asked_of_the_tracker() {
    let save = "await context.SaveChangesAsync(cancellationToken);";
    let asked = written(&EDIT.replace(save, &format!("{STATE}\n        {save}")));
    assert!(!asked.contains("BE-X"), "{asked}");
    assert!(asked.contains(".tracker().modified("), "{asked}");
    for (from, to) in [
        ("x.Entity == article", "x.Entity != article"),
        ("EntityState.Modified", "EntityState.Added"),
        ("x.Entity == article", "x.Entity == message"),
    ] {
        let other = STATE.replace(from, to);
        let text = written(&EDIT.replace(save, &format!("{other}\n        {save}")));
        assert!(text.contains("BE-X"), "{to}: {text}");
    }
}

const RENAME: &str = r#"var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken) ?? throw new InvalidOperationException();
        if (article.Title != message.Slug)
        {
            var slug = message.Slug;
            var uniqueSlug = slug;
            for (var i = 1; await context.Articles.AnyAsync(x => x.Slug == uniqueSlug && x.ArticleId != article.ArticleId, cancellationToken); i++)
            {
                uniqueSlug = $"{slug}-{i}";
            }
            article.Slug = uniqueSlug;
        }
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

#[test]
fn a_loop_that_asks_until_the_name_is_free_runs_beside_the_tracked_row() {
    let text = written(RENAME);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("while "), "{text}");
    assert!(text.contains("conv_tracked.set_unique("), "{text}");
    assert!(text.contains(".save().await"), "{text}");
}

#[test]
fn any_other_loop_beside_the_tracked_row_is_refused() {
    let rename = |from: &str, to: &str| written(&RENAME.replace(from, to));
    let step = "uniqueSlug = $\"{slug}-{i}\";";
    for (from, to, why) in [
        (step, "article.Slug = slug;", "a row changed inside"),
        (step, "context.Articles.Remove(article);", "a write inside"),
        ("i++)", "i += 2)", "another step"),
        (
            "await context.SaveChangesAsync(cancellationToken);",
            "await context.SaveChangesAsync(cancellationToken); for (var j = 1; await context.Articles.AnyAsync(x => x.Slug == message.Slug, cancellationToken); j++) { }",
            "a loop after the save",
        ),
    ] {
        let text = rename(from, to);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

const TOUCH: &str = r#"var article = await context.Articles.Include(x => x.Drafts).Include(x => x.Author).Where(x => x.Slug == message.Slug).FirstOrDefaultAsync(cancellationToken) ?? throw new InvalidOperationException();
        article.Title = article.Slug ?? article.Title;
        if (context.ChangeTracker.Entries().First(x => x.Entity == article).State == EntityState.Modified)
        {
            article.UpdatedAt = DateTime.UtcNow;
        }
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

#[test]
fn a_row_read_with_its_list_gets_the_date_of_its_change() {
    let text = written(TOUCH);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("\\\"UpdatedAt\\\""), "{text}");
    assert_eq!(text.matches("conv_tracked.set(").count(), 2, "{text}");
}

const TAGGED: &str = r#"var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken) ?? throw new InvalidOperationException();
        article.Title = message.Slug;
        var names = (message.Names ?? []).Distinct().ToArray();
        await context.Tags.AddRangeAsync(names.Where(x => x != message.Slug).Select(x => new Tag { TagId = x }), cancellationToken);
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

fn tagged(tag: &str, body: &str) -> String {
    let context = CONTEXT.replace(
        "    public DbSet<Person>",
        "    public DbSet<Tag> Tags => Set<Tag>();\n    public DbSet<Person>",
    );
    let context = context.replace("public class Db : DbContext\n{\n", BEGINS);
    let program = PROGRAM.replace("var app", REGISTERED);
    let all = format!("{tag}\n{context}\n{BEHAVIOUR}");
    written_with(&all, PLAIN, &program, body)
}

#[test]
fn rows_are_not_added_in_ordinal_order_without_a_proven_transaction() {
    let context = CONTEXT.replace(
        "    public DbSet<Person>",
        "    public DbSet<Tag> Tags => Set<Tag>();\n    public DbSet<Person>",
    );
    let text = written_with(&format!("{TAG}\n{context}"), PLAIN, PROGRAM, TAGGED);
    assert!(text.contains("BE-X"), "{text}");
}

const TAG: &str = "public class Tag { public string? TagId { get; set; } }";

#[test]
fn new_rows_of_a_list_are_added_beside_the_tracked_row() {
    let text = tagged(TAG, TAGGED);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("conv_tracked.add("), "{text}");
    assert!(text.contains("InvalidOperationException"), "{text}");
    assert!(text.contains(".save_ordinal().await"), "{text}");
    assert!(text.contains("BE-W023"), "{text}");
}

#[test]
fn an_added_row_that_is_more_than_its_key_is_refused() {
    let more =
        "public class Tag { public string? TagId { get; set; } public string? Note { get; set; } }";
    let numbered = "public class Tag { public int TagId { get; set; } }";
    for (tag, from, to, why) in [
        (more, "", "", "another column"),
        (numbered, "", "", "a numbered key"),
        (TAG, "TagId = x", "TagId = message.Names", "not a string"),
        (TAG, "new Tag { TagId = x }", "new Tag()", "no key"),
        (
            TAG,
            "new Tag { TagId = x }",
            "new Tag { TagId = message.Slug }",
            "not the item",
        ),
    ] {
        let body = if from.is_empty() {
            TAGGED.to_owned()
        } else {
            TAGGED.replace(from, to)
        };
        let text = tagged(tag, &body);
        assert!(text.contains("BE-X"), "{why}: {text}");
    }
}

#[test]
fn a_row_added_after_the_save_is_refused() {
    let save = "await context.SaveChangesAsync(cancellationToken);";
    let late = TAGGED
        .replace(save, "")
        .replace(
            "await context.Tags.AddRangeAsync(",
            "await context.SaveChangesAsync(cancellationToken);\n        await context.Tags.AddRangeAsync(",
        );
    let text = tagged(TAG, &late);
    assert!(text.contains("BE-X"), "{text}");
}
