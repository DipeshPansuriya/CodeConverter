//! Saving (row 2920): a change EF would store is written, or nothing is.

use crate::csharp::rules::tests::{convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" /></ItemGroup></Project>";

const APP: &str = r#"
using System.ComponentModel.DataAnnotations.Schema;
using Microsoft.EntityFrameworkCore;
public class Author
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}
public class Article
{
    public int Id { get; set; }
    public string Title { get; set; } = "";
    public int AuthorId { get; set; }
    public Author Author { get; set; } = null!;
    public List<Tag> Tags { get; set; } = new();
    [NotMapped] public bool Starred { get; set; }
    public void Rename() { Title = "renamed"; }
}
public class Tag
{
    public int Id { get; set; }
    public int ArticleId { get; set; }
}
public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Author> Authors => Set<Author>();
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Tag> Tags => Set<Tag>();
}
public static class Marks
{
    public static void Mark(this List<Article> items) { foreach (var item in items) { item.Title = "marked"; } }
    public static void Star(this List<Article> items) { foreach (var item in items) { item.Starred = true; } }
}
public class Saver
{
    private readonly Db _db;
    public Saver(Db db) { _db = db; }
    public async Task<int> Save()
    {
        _db.Authors.Add(new Author { Name = "x" });
        return await _db.SaveChangesAsync();
    }
}
public class Caller
{
    private readonly Db _db;
    private readonly Saver _saver;
    public Caller(Db db, Saver saver) { _db = db; _saver = saver; }
"#;

/// The written text of `Caller.name`, its body given.
fn written(name: &str, method: &str) -> String {
    written_with("", name, method)
}

/// The same, with `members` added to the context class.
fn written_with(members: &str, name: &str, method: &str) -> String {
    let app = APP.replace(
        "public DbSet<Tag> Tags => Set<Tag>();",
        &format!("public DbSet<Tag> Tags => Set<Tag>();{members}"),
    );
    let source = format!(
        "{app}{method}\n}}\npublic static class Words {{ public const string IN_USE = \"taken\"; }}\npublic class RestException : Exception {{ public RestException(HttpStatusCode code, string field, string message) {{ }} }}\npublic static class Start {{ public static void Add(WebApplicationBuilder b) {{ b.Services.AddDbContext<Db>(o => o.UseSqlite(b.Configuration.GetConnectionString(\"Db\"))); b.Services.AddScoped<Saver>(); b.Services.AddScoped<Caller>(); }} }}\n"
    );
    let done = convert_project(&one(&source), &[("App.csproj", MANIFEST)]);
    part_of(&done, "A.cs", name)
}

#[track_caller]
fn refused(name: &str, method: &str) {
    let text = written(name, method);
    assert!(text.contains("BE-X"), "{text}");
}

#[test]
fn a_list_changed_before_another_call_saves_is_refused() {
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var list = await _db.Articles.ToListAsync(); list.Mark(); return await _saver.Save(); }",
    );
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var list = await _db.Articles.ToListAsync(); foreach (var item in list) { item.Title = \"x\"; } return await _saver.Save(); }",
    );
    let changer = written("Marks.Mark", "");
    assert!(changer.contains("BE-X"), "{changer}");
}

#[test]
fn a_list_changed_in_the_body_that_saves_is_refused() {
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var list = await _db.Articles.ToListAsync(); list.Mark(); _db.Authors.Add(new Author { Name = \"y\" }); return await _db.SaveChangesAsync(); }",
    );
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var list = await _db.Articles.ToListAsync(); foreach (var item in list) { item.Title = \"x\"; } return await _db.SaveChangesAsync(); }",
    );
}

#[test]
fn one_object_changed_before_another_call_saves_is_refused() {
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var a = await _db.Articles.FirstAsync(x => x.Id == 1); a.Title = \"x\"; return await _saver.Save(); }",
    );
}

#[test]
fn an_object_changed_through_a_relation_is_refused() {
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var a = await _db.Articles.Include(x => x.Author).FirstAsync(x => x.Id == 1); a.Author.Name = \"x\"; return await _saver.Save(); }",
    );
    refused(
        "Caller.Go",
        "public async Task<int> Go() { var a = await _db.Articles.Include(x => x.Tags).FirstAsync(x => x.Id == 1); a.Tags.Clear(); return await _saver.Save(); }",
    );
}

#[test]
fn a_helper_that_changes_its_object_is_refused() {
    let method = "private static void Touch(Article a) { a.Title = \"x\"; }\n    public async Task<int> Go() { var a = await _db.Articles.FirstAsync(x => x.Id == 1); Touch(a); return await _saver.Save(); }";
    refused("Caller.Touch", method);
    let entity = written("Article.Rename", "");
    assert!(entity.contains("BE-X"), "{entity}");
}

#[test]
fn a_property_that_is_not_stored_may_still_be_set() {
    let text = written("Marks.Star", "");
    assert!(!text.contains("BE-X"), "{text}");
}

const HOOK: &str = r#"
    private static readonly string[] Unique = ["Name"];
    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        try
        {
            return await base.SaveChangesAsync(cancellationToken);
        }
        catch (DbUpdateException exception)
            when (exception.InnerException
                    is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 }
                        or SqlException { Number: 2601 or 2627 }
            )
        {
            // a comment
            var detail = exception.InnerException.Message;
            var field = Unique.FirstOrDefault(name =>
                detail.Contains($"Authors.{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Authors_{name}", StringComparison.Ordinal)
            );
            if (field == null)
            {
                throw;
            }
            throw new RestException(
                HttpStatusCode.Conflict,
                field.ToLowerInvariant(),
                Words.IN_USE
            );
        }
    }
"#;

const ADDS: &str = "public async Task<int> AddOne() { _db.Authors.Add(new Author { Name = \"x\" }); return await _db.SaveChangesAsync(); }";

#[test]
fn a_known_override_answers_a_taken_name_with_its_conflict() {
    let text = written_with(HOOK, "Caller.AddOne", ADDS);
    assert!(text.contains("StatusCode::CONFLICT"), "{text}");
    assert!(
        text.contains("\"IX_Authors_\"") || text.contains("IX_Authors_"),
        "{text}"
    );
    assert!(text.contains("\"taken\""), "{text}");
}

#[test]
fn an_override_that_is_not_that_shape_is_refused() {
    for (from, to) in [
        (
            "return await base.SaveChangesAsync(cancellationToken);",
            "Stamp(); return await base.SaveChangesAsync(cancellationToken);",
        ),
        ("2067 or 1555", "19"),
        ("throw;", "return 0;"),
        ("field.ToLowerInvariant()", "field"),
    ] {
        let text = written_with(&HOOK.replace(from, to), "Caller.AddOne", ADDS);
        assert!(text.contains("BE-X"), "{from} -> {to}: {text}");
    }
}

/// EF hands out one object for one row; two copies would each be compared and
/// written on their own.
#[test]
fn one_row_read_twice_and_changed_is_refused() {
    refused(
        "Caller.Twice",
        "public async Task<int> Twice() { var one = await _db.Articles.FirstAsync(x => x.Id == 1); var two = await _db.Articles.FirstAsync(x => x.Id == 1); one.Title = \"a\"; two.Title = \"b\"; return await _db.SaveChangesAsync(); }",
    );
}

#[test]
fn a_row_read_or_default_and_thrown_on_when_missing_is_followed() {
    for read in [
        "var one = await _db.Authors.FirstOrDefaultAsync(x => x.Id == 1); if (one is null) { throw new RestException(HttpStatusCode.NotFound, \"a\", Words.IN_USE); }",
        "var one = await _db.Authors.SingleOrDefaultAsync(x => x.Id == 1); if (one == null) { throw new RestException(HttpStatusCode.NotFound, \"a\", Words.IN_USE); }",
        "var one = await _db.Authors.FirstOrDefaultAsync(x => x.Id == 1) ?? throw new RestException(HttpStatusCode.NotFound, \"a\", Words.IN_USE);",
    ] {
        let text = written(
            "Caller.Change",
            &format!(
                "public async Task<int> Change() {{ {read} one.Name = \"b\"; return await _db.SaveChangesAsync(); }}"
            ),
        );
        assert!(
            !text.contains("BE-X") && text.contains("UPDATE"),
            "{read}: {text}"
        );
    }
}

#[test]
fn a_row_that_may_be_missing_and_is_not_thrown_on_is_refused() {
    refused(
        "Caller.Maybe",
        "public async Task<int> Maybe() { var one = await _db.Authors.FirstOrDefaultAsync(x => x.Id == 1); _db.Authors.Add(new Author { Name = \"x\" }); return await _db.SaveChangesAsync(); }",
    );
}

/// Row 2969: `rowisnull` is a name, not the test `row is null`.
#[test]
fn a_guard_is_the_null_test_and_not_a_name_like_it() {
    let guarded = |test: &str| {
        written(
            "Caller.Go",
            &format!(
                "public async Task<int> Go() {{ var oneisnull = false; var one = await _db.Authors.FirstOrDefaultAsync(x => x.Id == 1); if ({test}) {{ throw new RestException(HttpStatusCode.NotFound, \"a\", Words.IN_USE); }} one.Name = \"b\"; return await _db.SaveChangesAsync(); }}"
            ),
        )
    };
    assert!(!guarded("one is null").contains("BE-X"));
    assert!(guarded("oneisnull").contains("BE-X"));
}

/// Row 2969: a call named inside a literal reads nothing without tracking, so
/// a change no statement here stores is not dropped.
#[test]
fn a_literal_does_not_stop_the_tracking_of_a_row() {
    for filter in ["q", ".AsNoTracking("] {
        refused(
            "Caller.Go",
            &format!(
                "public async Task<int> Go() {{ var one = await _db.Authors.FirstAsync(x => x.Name != \"{filter}\"); one.Name = \"x\"; return one.Id; }}"
            ),
        );
    }
}

const POSTGRES: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Npgsql.EntityFrameworkCore.PostgreSQL\" Version=\"10.0.0\" /></ItemGroup></Project>";

/// Row 2969: a method called `newDateTime` is not `new DateTime`.
#[test]
fn only_a_made_date_is_known_to_be_utc() {
    let stamped = |at: &str| {
        let app = APP
            .replace(
                "public string Name { get; set; } = \"\";",
                "public string Name { get; set; } = \"\"; public DateTime At { get; set; }",
            )
            .replace(
                "private readonly Db _db;\n    public Saver",
                "private readonly Db _db;\n    private DateTime newDateTime(int y, DateTimeKind k) => new DateTime(y, 1, 1);\n    public Saver",
            )
            .replace(
                "new Author { Name = \"x\" }",
                &format!("new Author {{ Name = \"x\", At = {at} }}"),
            );
        let source = format!(
            "{app}}}\npublic static class Start {{ public static void Add(WebApplicationBuilder b) {{ b.Services.AddDbContext<Db>(o => o.UseNpgsql(b.Configuration.GetConnectionString(\"Db\"))); b.Services.AddScoped<Saver>(); }} }}\n"
        );
        let done = convert_project(&one(&source), &[("App.csproj", POSTGRES)]);
        part_of(&done, "A.cs", "Saver.Save")
    };
    let utc = stamped("DateTime.UtcNow");
    assert!(!utc.contains("BE-X"), "{utc}");
    let other = stamped("newDateTime(1, DateTimeKind.Utc)");
    assert!(other.contains("BE-X"), "{other}");
}
