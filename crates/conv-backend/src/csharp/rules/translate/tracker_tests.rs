//! RealWorld's delete handlers (row 2920): a row read with `Include`, its owner
//! asked through the navigation, then removed.

use conv_core::model::SourceFile;

use crate::csharp::rules::tests::{convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" /><PackageReference Include=\"Mediator.Abstractions\" Version=\"3.0.0\" /></ItemGroup></Project>";

pub(super) const PROGRAM: &str = r#"
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddDbContext<Db>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Db")));
builder.Services.AddHttpContextAccessor();
builder.Services.AddScoped<ICurrent, Current>();
var app = builder.Build();
app.Run();
"#;

pub(super) const CONTEXT: &str = r#"public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Person> Persons => Set<Person>();
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Note> Notes => Set<Note>();
    public DbSet<Draft> Drafts => Set<Draft>();
}"#;

pub(super) const PLAIN: &str = r#"public class Current(IHttpContextAccessor http) : ICurrent
{
    public int? Id()
    {
        var subject = http.HttpContext?.User.FindFirst("sub")?.Value;
        return subject is not null && subject.StartsWith("user:", System.StringComparison.Ordinal) && int.TryParse(subject[5..], System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out var id) && id > 0 ? id : null;
    }
}"#;

/// The written text of the handler.
pub(super) fn written_with(context: &str, access: &str, program: &str, body: &str) -> String {
    written_beside(context, access, program, body, None)
}

/// The same with one more file in the project.
fn written_beside(
    context: &str,
    access: &str,
    program: &str,
    body: &str,
    extra: Option<(&str, &str)>,
) -> String {
    let dated = if body.contains("UpdatedAt") {
        "public DateTime UpdatedAt { get; set; }"
    } else {
        ""
    };
    let source = format!(
        r#"
using System;
using System;
using Mediator;
using Microsoft.EntityFrameworkCore;
public class Person {{ public int PersonId {{ get; init; }} public string? Username {{ get; set; }} }}
public class Article
{{
    public int ArticleId {{ get; init; }}
    public string? Slug {{ get; set; }}
    public string? Title {{ get; set; }}
    {dated}
    public Person? Author {{ get; init; }}
    public List<Note> Notes {{ get; init; }} = new();
    public List<Draft> Drafts {{ get; init; }} = new();
}}
public class Note {{ public int NoteId {{ get; init; }} public int ArticleId {{ get; init; }} public Person? Author {{ get; init; }} }}
public class Draft {{ public int DraftId {{ get; init; }} public int? ArticleId {{ get; init; }} }}
{context}

public record Command(string Slug, int Id, List<string>? Names) : IRequest;
public class Handler(Db context, ICurrent current) : IRequestHandler<Command>
{{
    public async ValueTask<Unit> Handle(Command message, CancellationToken cancellationToken)
    {{
        {body}
    }}
}}
"#
    );
    let mut files = one(&source);
    files.push(SourceFile::new("Program.cs", program));
    files.push(SourceFile::new(
        "ICurrent.cs",
        "#nullable enable\npublic interface ICurrent { int? Id(); }\n",
    ));
    files.push(SourceFile::new(
        "Current.cs",
        format!("#nullable enable\nusing Microsoft.AspNetCore.Http;\n{access}\n"),
    ));
    files.extend(extra.map(|(path, text)| SourceFile::new(path, text.to_owned())));
    let done = convert_project(&files, &[("App.csproj", MANIFEST)]);
    let part = part_of(&done, "A.cs", "Handler.Handle");
    // The warnings REPORT.md names the function with, after its text.
    let codes = crate::csharp::rules::tests::codes_of(&done, "Handler.Handle");
    format!("{part}\n// codes: {codes:?}")
}

fn written(body: &str) -> String {
    written_with(CONTEXT, PLAIN, PROGRAM, body)
}

const DELETE: &str = r#"var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken) ?? throw new InvalidOperationException();
        if (article.Author?.PersonId != current.Id()) { throw new InvalidOperationException(); }
        context.Articles.Remove(article);
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

const NOTE: &str = r#"var article = await context.Articles.Include(x => x.Notes).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken) ?? throw new InvalidOperationException();
        var note = article.Notes.FirstOrDefault(x => x.NoteId == message.Id) ?? throw new InvalidOperationException();
        if (note.Author?.PersonId != current.Id()) { throw new InvalidOperationException(); }
        context.Notes.Remove(note);
        await context.SaveChangesAsync(cancellationToken);
        return Unit.Value;"#;

#[test]
fn a_row_read_with_the_row_it_points_to_is_removed() {
    let text = written(DELETE);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("JOIN \\\"Persons\\\""), "{text}");
    assert!(text.contains("conv_tracked.attach("), "{text}");
    assert!(text.contains(".remove(&crate::conv_db::Model"), "{text}");
    assert!(text.contains(".save().await"), "{text}");
    assert!(text.contains("return Ok(());"), "{text}");
}

#[test]
fn a_row_of_an_included_list_is_removed() {
    let text = written(NOTE);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("Rule::Cascade"), "{text}");
}

fn refused(text: &str, why: &str) {
    assert!(text.contains("BE-X"), "{why}: {text}");
}

#[test]
fn a_service_that_may_reach_the_context_stops_the_save() {
    for access in [
        "public class Current(IServiceProvider services) : ICurrent { public int? Id() { return 1; } }",
        "public class Current(Db db) : ICurrent { public int? Id() { return 1; } }",
        "public class Current(IOther other) : ICurrent { public int? Id() { return 1; } }",
        "public class Current : ICurrent { public int? Id() { return Holder.One; } }\npublic static class Holder { public static int One = 1; }",
    ] {
        refused(&written_with(CONTEXT, access, PROGRAM, DELETE), access);
    }
}

#[test]
fn what_the_save_would_do_otherwise_is_refused() {
    let delete = |from: &str, to: &str| written(&DELETE.replace(from, to));
    let remove = "context.Articles.Remove(article);";
    refused(
        &delete(
            remove,
            &format!("article.Author!.Username = \"x\"; {remove}"),
        ),
        "a change",
    );
    refused(
        &delete(
            remove,
            &format!("context.Persons.Add(new Person()); {remove}"),
        ),
        "an add",
    );
    refused(
        &delete(remove, "context.Articles.Update(article);"),
        "update",
    );
    refused(
        &delete(
            "return Unit.Value;",
            "await context.SaveChangesAsync(cancellationToken); return Unit.Value;",
        ),
        "two saves",
    );
    refused(
        &delete("return Unit.Value;", "current.Id(); return Unit.Value;"),
        "work after the save",
    );
    refused(
        &delete(remove, "context.Persons.Remove(article.Author!);"),
        "a row of another local",
    );
    // EF unlinks a loaded row of an optional relation: not copied.
    refused(
        &delete("x => x.Author)", "x => x.Author).Include(x => x.Drafts)"),
        "optional dependents",
    );
}

#[test]
fn an_unknown_context_or_registration_stops_the_save() {
    let odd = CONTEXT.replace(
        "    public DbSet<Person>",
        "    protected override void OnConfiguring(DbContextOptionsBuilder b) { }\n    public DbSet<Person>",
    );
    refused(&written_with(&odd, PLAIN, PROGRAM, DELETE), "OnConfiguring");
    let odd = PROGRAM.replace(
        "o.UseSqlite(builder.Configuration.GetConnectionString(\"Db\"))",
        "o.UseSqlite(builder.Configuration.GetConnectionString(\"Db\")).UseSnakeCaseNamingConvention()",
    );
    refused(
        &written_with(CONTEXT, PLAIN, &odd, DELETE),
        "a registration",
    );
}

#[test]
fn a_class_whose_name_starts_with_the_context_is_not_the_context() {
    let snapshot = "partial class DbModelSnapshot : ModelSnapshot { protected override void BuildModel(ModelBuilder b) { } }";
    let file = Some(("Snapshot.cs", snapshot));
    let text = written_beside(CONTEXT, PLAIN, PROGRAM, DELETE, file);
    assert!(!text.contains("BE-X"), "{text}");
}

#[test]
fn a_member_named_like_a_type_of_the_project_is_not_that_type() {
    let file = Some(("User.cs", "public class User { }"));
    let text = written_beside(CONTEXT, PLAIN, PROGRAM, DELETE, file);
    assert!(!text.contains("BE-X"), "{text}");
}

#[test]
fn a_type_written_with_its_namespace_or_through_an_extension_is_seen() {
    let holder = (
        "Holder.cs",
        "namespace App;\npublic static class Holder { public static int One = 1; public static int Get(this IHttpContextAccessor http) { return 1; } }",
    );
    for access in [
        "public class Current : ICurrent { public int? Id() { return App.Holder.One; } }",
        "public class Current(IHttpContextAccessor http) : ICurrent { public int? Id() { return http.HttpContext is null ? App.Holder.One : 2; } }",
        "public class Current(IHttpContextAccessor http) : ICurrent { public int? Id() { return http.Get(); } }",
    ] {
        let text = written_beside(CONTEXT, access, PROGRAM, DELETE, Some(holder));
        refused(&text, access);
    }
}

#[test]
fn an_extension_block_stops_every_service_call() {
    let block = "public static class Holder { extension(IHttpContextAccessor http) { public int Get() { return 1; } } }";
    let access = "public class Current(IHttpContextAccessor http) : ICurrent { public int? Id() { return http.Get(); } }";
    let text = written_beside(CONTEXT, access, PROGRAM, DELETE, Some(("Holder.cs", block)));
    refused(&text, block);
}

// Slice 2: several tracked reads, then `Add` or `Remove` of a join row.

const MARKS: &str = r#"public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Person> Persons => Set<Person>();
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Note> Notes => Set<Note>();
    public DbSet<Draft> Drafts => Set<Draft>();
    public DbSet<Mark> Marks => Set<Mark>();
    protected override void OnModelCreating(ModelBuilder b) { b.Entity<Mark>().HasKey(x => new { x.ArticleId, x.PersonId }); }
}
public class Mark { public int ArticleId { get; init; } public Article? Article { get; init; } public int PersonId { get; init; } public Person? Person { get; init; } }"#;

const READS: &str = r#"var article = await context.Articles.FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken);
        if (article == null) { throw new InvalidOperationException(); }
        var person = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == current.Id(), cancellationToken);
        if (person is null) { throw new InvalidOperationException(); }
        var mark = await context.Marks.FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId && x.PersonId == person.PersonId, cancellationToken);
"#;

const ADD: &str = r#"if (mark == null)
        {
            mark = new Mark { Article = article, ArticleId = article.ArticleId, Person = person, PersonId = person.PersonId };
            await context.Marks.AddAsync(mark, cancellationToken);
            await context.SaveChangesAsync(cancellationToken);
        }
"#;

const AGAIN: &str = r#"article = await context.Articles.AsNoTracking().FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId, cancellationToken);
        if (article is null) { throw new InvalidOperationException(); }
        if (article.ArticleId != message.Id) { throw new InvalidOperationException(); }
        return Unit.Value;"#;

fn marked(body: &str) -> String {
    written_with(MARKS, PLAIN, PROGRAM, body)
}

#[test]
fn a_join_row_is_added_from_the_rows_read_and_the_article_read_again() {
    let text = marked(&format!("{READS}        {ADD}        {AGAIN}"));
    assert!(!text.contains("BE-X"), "{text}");
    assert_eq!(text.matches(".tracker().read(").count(), 3, "{text}");
    // Each navigation is looked up on its own: two locks in one would stop.
    assert!(text.contains("let conv_nav0 = "), "{text}");
    assert!(text.contains("let conv_nav1 = "), "{text}");
    assert!(
        text.contains("conv_navs = vec![Some(conv_nav0), Some(conv_nav1)]"),
        "{text}"
    );
    assert!(text.contains(".tracker().add("), "{text}");
    assert!(text.contains(".save().await"), "{text}");
}

#[test]
fn a_join_row_that_is_there_is_removed() {
    let remove = "if (mark != null) { context.Marks.Remove(mark); await context.SaveChangesAsync(cancellationToken); }";
    let text = marked(&format!("{READS}        {remove}\n        {AGAIN}"));
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains("ArgumentNullException"), "{text}");
    assert!(text.contains(".tracker().remove("), "{text}");
}

#[test]
fn what_the_tracker_does_not_copy_yet_stops_the_body() {
    for (why, body) in [
        (
            "a navigation of a tracked row is asked",
            format!(
                "{READS}        var who = article.Author?.PersonId;\n        {ADD}        {AGAIN}"
            ),
        ),
        (
            "a tracked row is changed",
            format!("{READS}        article.Slug = \"x\";\n        {ADD}        {AGAIN}"),
        ),
        (
            "a tracked read after the save",
            format!(
                "{READS}        {ADD}        var other = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == 1, cancellationToken);\n        {AGAIN}"
            ),
        ),
        (
            "two saves",
            format!(
                "{READS}        {ADD}        await context.SaveChangesAsync(cancellationToken);\n        {AGAIN}"
            ),
        ),
        (
            "the object added is not the one just made",
            format!(
                "{READS}        await context.Marks.AddAsync(mark, cancellationToken);\n        await context.SaveChangesAsync(cancellationToken);\n        {AGAIN}"
            ),
        ),
        (
            "a key column left to its default",
            format!(
                "{READS}        {}        {AGAIN}",
                ADD.replace(
                    "Person = person, PersonId = person.PersonId",
                    "Person = person"
                )
                .replace("Article = article, ArticleId = article.ArticleId, ", "")
            ),
        ),
    ] {
        refused(&marked(&body), why);
    }
}

// Slice 2b: a service that reads through the context after the save.

const FOLLOWING: &str = r#"public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Person> Persons => Set<Person>();
    public DbSet<Follow> Follows => Set<Follow>();
    protected override void OnModelCreating(ModelBuilder b)
    {
        b.Entity<Follow>(e =>
        {
            e.HasKey(t => new { t.ObserverId, t.TargetId });
            e.HasOne(pt => pt.Observer).WithMany(p => p.Followers).HasForeignKey(pt => pt.ObserverId).OnDelete(DeleteBehavior.Restrict);
            e.HasOne(pt => pt.Target).WithMany(t => t.Following).HasForeignKey(pt => pt.TargetId).OnDelete(DeleteBehavior.Restrict);
        });
    }
}
public class Person { public int PersonId { get; init; } public string? Username { get; set; } [JsonIgnore] public List<Follow> Following { get; init; } = new(); [JsonIgnore] public List<Follow> Followers { get; init; } = new(); }
public class Follow { public int ObserverId { get; init; } [JsonIgnore] public Person? Observer { get; init; } public int TargetId { get; init; } [JsonIgnore] public Person? Target { get; init; } }
public class View { public string? Username { get; set; } public bool Followed { get; set; } }
public record Answer(View View);
public record Command(string Username) : IRequest<Answer>;
public interface IReader { Task<Answer> Read(string username, CancellationToken token); }
public class RestException : Exception { public RestException(HttpStatusCode code, string field, string message) { } }
public static class Constants { public const string NOT_FOUND = "not found"; }
[Mapper]
public partial class Views
{
    [MapperIgnoreSource(nameof(Person.PersonId))]
    [MapperIgnoreSource(nameof(Person.Following))]
    [MapperIgnoreSource(nameof(Person.Followers))]
    [MapperIgnoreTarget(nameof(View.Followed))]
    public partial View Of(Person person);
}"#;

const READER: &str = r#"var id = current.Id();
        var person = await context.Persons.AsNoTracking().FirstOrDefaultAsync(x => x.Username == username, token);
        if (person is null) { throw new RestException(HttpStatusCode.NotFound, "profile", Constants.NOT_FOUND); }
        var view = mapper.Of(person);
        if (id != null)
        {
            var me = await context.Persons.Include(x => x.Following).Include(x => x.Followers).FirstOrDefaultAsync(x => x.PersonId == id, token);
            if (me is null) { throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND); }
            if (me.Followers.Any(x => x.TargetId == person.PersonId)) { view.Followed = true; }
        }
        return new Answer(view);"#;

const FOLLOW: &str = r#"var target = await context.Persons.FirstOrDefaultAsync(x => x.Username == message.Username, cancellationToken);
        if (target is null) { throw new RestException(HttpStatusCode.NotFound, "profile", Constants.NOT_FOUND); }
        var observer = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == current.Id(), cancellationToken);
        if (observer is null) { throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND); }
        var followed = await context.Follows.FirstOrDefaultAsync(x => x.ObserverId == observer.PersonId && x.TargetId == target.PersonId, cancellationToken);
        if (followed == null)
        {
            followed = new Follow { Observer = observer, ObserverId = observer.PersonId, Target = target, TargetId = target.PersonId };
            await context.Follows.AddAsync(followed, cancellationToken);
            await context.SaveChangesAsync(cancellationToken);
        }
"#;

/// The join row added, then the service asked. `body` is the service's.
fn followed(body: &str, handler: &str) -> String {
    let usings = "using System.Net;\nusing System.Text.Json.Serialization;\nusing Mediator;\nusing Microsoft.EntityFrameworkCore;\nusing Riok.Mapperly.Abstractions;\n";
    let source = format!(
        r#"
{usings}
{FOLLOWING}
public class Reader(Db context, ICurrent current, Views mapper) : IReader
{{
    public async Task<Answer> Read(string username, CancellationToken token)
    {{
        {body}
    }}
}}
public class Handler(Db context, ICurrent current, IReader reader) : IRequestHandler<Command, Answer>
{{
    public async ValueTask<Answer> Handle(Command message, CancellationToken cancellationToken)
    {{
        {handler}
    }}
}}
"#
    );
    let mut files = one(&source);
    let program = PROGRAM.replace(
        "var app",
        "builder.Services.AddSingleton<Views>();\nbuilder.Services.AddScoped<IReader, Reader>();\nvar app",
    );
    files.push(SourceFile::new("Program.cs", program));
    files.push(SourceFile::new(
        "ICurrent.cs",
        "#nullable enable\npublic interface ICurrent { int? Id(); }\n",
    ));
    files.push(SourceFile::new(
        "Current.cs",
        format!("#nullable enable\nusing Microsoft.AspNetCore.Http;\n{PLAIN}\n"),
    ));
    let manifest = MANIFEST.replace(
        "</ItemGroup></Project>",
        "<PackageReference Include=\"Riok.Mapperly\" Version=\"4.0.0\" /></ItemGroup></Project>",
    );
    let done = convert_project(&files, &[("App.csproj", &manifest)]);
    part_of(&done, "A.cs", "Handler.Handle")
}

fn answered() -> String {
    format!("{FOLLOW}        return await reader.Read(message.Username, cancellationToken);")
}

#[test]
fn a_service_that_only_reads_is_asked_after_the_save() {
    let text = followed(READER, &answered());
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains(".save().await"), "{text}");
    assert!(text.contains("::Read(&*self.reader"), "{text}");
}

#[test]
fn a_service_that_writes_or_is_asked_before_the_save_stops_it() {
    let writes = READER.replace(
        "return new Answer",
        "await context.SaveChangesAsync(token); return new Answer",
    );
    refused(&followed(&writes, &answered()), "the service saves");
    let value = READER.replace("x.TargetId == person.PersonId", "x.Target == person");
    refused(&followed(&value, &answered()), "not a key of the rows");
    let early = format!(
        "var early = await reader.Read(message.Username, cancellationToken);\n        {FOLLOW}        return early;"
    );
    refused(&followed(READER, &early), "asked before the save");
    // Not all of the service is converted: the save would stand, the answer not.
    let part = READER.replace(
        "var id = current.Id();",
        "var id = current.Id(); var x = 1;",
    );
    refused(
        &followed(&part, &answered()),
        "a line the reader does not take",
    );
}

const REMARK: &str = r#"var article = await context.Articles.Include(x => x.Notes).FirstOrDefaultAsync(x => x.Slug == message.Slug, cancellationToken);
        if (article == null) { throw new InvalidOperationException(); }
        var person = await context.Persons.FirstAsync(x => x.PersonId == current.Id(), cancellationToken);
        var note = new Note { Author = person };
        await context.Notes.AddAsync(note, cancellationToken);
        article.Notes.Add(note);
        await context.SaveChangesAsync(cancellationToken);
        if (note.NoteId != message.Id) { throw new InvalidOperationException(); }
        return Unit.Value;"#;

#[test]
fn a_new_row_of_a_list_is_added_and_given_the_number_the_database_made() {
    let text = written(REMARK);
    assert!(!text.contains("BE-X"), "{text}");
    assert!(text.contains(".tracker().add_numbered("), "{text}");
    // The list's row gives the key, looked up on its own.
    assert!(text.contains("let Some(conv_row) = &note.Author"), "{text}");
    assert!(text.contains("let conv_nav1 = { "), "{text}");
    assert!(text.contains("let mut note = note;"), "{text}");
    assert!(text.contains("note.NoteId = conv_value;"), "{text}");
    assert!(text.contains("note.ArticleId = conv_value;"), "{text}");
}

#[test]
fn an_added_object_that_is_changed_before_the_save_stops_the_body() {
    for changed in [
        "article.Notes.Add(note);\n        note.NoteId = 4;",
        "article.Notes.Add(note);\n        article.Notes.Add(note);",
        "article.Notes.Add(note);\n        article.Notes.Remove(note);",
    ] {
        let body = REMARK.replace("article.Notes.Add(note);", changed);
        let text = written(&body);
        assert!(text.contains("BE-X"), "{changed}\n{text}");
    }
}

#[test]
fn a_navigation_ef_would_fill_into_the_answer_stops_the_body() {
    let body = |new: &str| {
        let reads = "var article = await context.Articles.FirstAsync(x => x.Slug == message.Slug, cancellationToken);\n        var person = await context.Persons.FirstAsync(x => x.PersonId == current.Id(), cancellationToken);\n";
        format!(
            "{reads}        var mark = new Mark {{ {new} }};\n        await context.Marks.AddAsync(mark, cancellationToken);\n        await context.SaveChangesAsync(cancellationToken);\n        return Unit.Value;"
        )
    };
    // `mark.Article.Author` is in JSON: EF sets it when the article's author
    // is the person read.
    let text = marked(&body("Article = article, Person = person"));
    assert!(text.contains("BE-X"), "{text}");
    // `mark.Article` is in JSON and EF sets it from the key.
    let text = marked(&body("ArticleId = article.ArticleId, Person = person"));
    assert!(text.contains("BE-X"), "{text}");
}

/// A lock of the tracker taken while the statement still holds it never comes
/// back (`tests/tracker_template.rs` runs the shapes). No statement of a body
/// the translator writes asks for it twice.
#[test]
fn no_written_statement_asks_for_the_tracker_twice() {
    let join = marked(&format!("{READS}        {ADD}        {AGAIN}"));
    for text in [written(DELETE), written(NOTE), written(REMARK), join] {
        assert!(!text.contains("BE-X"), "{text}");
        for statement in text.split(';') {
            assert!(statement.matches(".tracker()").count() <= 1, "{statement}");
        }
    }
}
