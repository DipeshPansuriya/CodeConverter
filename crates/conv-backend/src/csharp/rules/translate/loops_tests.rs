//! RealWorld's article create (row 2920, slice 3b): labels found or added in a
//! loop, a slug searched until it is free, rows added with the new one.

use conv_core::model::SourceFile;

use crate::csharp::rules::tests::{codes_of, convert_project, one, part_of};

pub(super) const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" /><PackageReference Include=\"Mediator.Abstractions\" Version=\"3.0.0\" /></ItemGroup></Project>";

pub(super) const PROGRAM: &str = r#"
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddDbContext<Db>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Db")));
var app = builder.Build();
app.Run();
"#;

pub(super) const MODEL: &str = r#"
using Mediator;
using Microsoft.EntityFrameworkCore;
using System.ComponentModel.DataAnnotations.Schema;
using System.Text.Json.Serialization;
public class Person { public int PersonId { get; init; } public string? Username { get; set; } }
public class Post
{
    public int PostId { get; init; }
    public string? Slug { get; set; }
    public string? Title { get; set; }
    public Person? Author { get; init; }
    [NotMapped]
    public List<string> Labels => [.. PostLabels.Where(x => x.LabelId is not null).Select(x => x.LabelId!)];
    [JsonIgnore]
    public List<PostLabel> PostLabels { get; init; } = new();
}
public class Label { public string? LabelId { get; init; } public List<PostLabel> PostLabels { get; init; } = new(); }
public class PostLabel
{
    public int PostId { get; init; }
    public Post? Post { get; init; }
    public string? LabelId { get; init; }
    public Label? Label { get; init; }
}
public record Command(string Title, List<string>? Labels) : IRequest<Envelope>;
public record Envelope(Post Post);
"#;

pub(super) const CONTEXT: &str = r#"public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Person> Persons { get; init; } = null!;
    public DbSet<Post> Posts { get; init; } = null!;
    public DbSet<Label> Labels { get; init; } = null!;
    public DbSet<PostLabel> PostLabels { get; init; } = null!;
    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<PostLabel>(b => { b.HasKey(t => new { t.PostId, t.LabelId }); });
    }
}"#;

pub(super) const AUTHOR: &str = r#"var author = await context.Persons.FirstAsync(x => x.PersonId == 1, cancellationToken);
"#;

pub(super) const FOUND: &str = r#"        var labels = new List<Label>();
        foreach (var label in (message.Labels ?? []).Distinct(StringComparer.Ordinal))
        {
            var t = await context.Labels.FindAsync([label], cancellationToken);
            if (t == null)
            {
                t = new Label { LabelId = label };
                await context.Labels.AddAsync(t, cancellationToken);
                // saved at once
                await context.SaveChangesAsync(cancellationToken);
            }
            labels.Add(t);
        }
"#;

const POST: &str = r#"        var post = new Post { Author = author, Title = message.Title, Slug = message.Title };
        await context.Posts.AddAsync(post, cancellationToken);
"#;

pub(super) const END: &str = r#"        await context.SaveChangesAsync(cancellationToken);
        return new Envelope(post);"#;

/// The written text of the handler with `body`.
fn written_with_model(
    model: &str,
    context: &str,
    extra: &str,
    program: &str,
    body: &str,
) -> String {
    let source = format!(
        r#"{model}
{context}
{extra}
public class Handler(Db context) : IRequestHandler<Command, Envelope>
{{
    public async ValueTask<Envelope> Handle(Command message, CancellationToken cancellationToken)
    {{
        {body}
    }}
}}
"#
    );
    let mut files = one(&source);
    files.push(SourceFile::new("Program.cs", program));
    let done = convert_project(&files, &[("App.csproj", MANIFEST)]);
    let part = part_of(&done, "A.cs", "Handler.Handle");
    // The warnings REPORT.md names the function with, after its text.
    format!("{part}\n// codes: {:?}", codes_of(&done, "Handler.Handle"))
}

fn written_with(context: &str, extra: &str, program: &str, body: &str) -> String {
    written_with_model(MODEL, context, extra, program, body)
}

fn written(body: &str) -> String {
    written_with(CONTEXT, "", PROGRAM, body)
}

fn converted(text: &str) {
    assert!(!text.contains("BE-X"), "{text}");
}

fn refused(text: &str, why: &str) {
    assert!(text.contains("BE-X"), "{why}: {text}");
}

fn found_or_added() -> String {
    format!("{AUTHOR}{FOUND}{POST}{END}")
}

#[test]
fn a_row_is_found_by_its_key_or_added_and_saved_in_the_loop() {
    let text = written(&found_or_added());
    converted(&text);
    // The tracker is asked first, then the database.
    assert!(
        text.contains(".tracker().find::<crate::A::Label>("),
        "{text}"
    );
    assert!(text.contains("FROM \\\"Labels\\\""), "{text}");
    assert!(text.contains("conv_seen.insert("), "{text}");
    assert!(text.contains(".tracker().add(&"), "{text}");
    assert_eq!(text.matches(".save().await").count(), 2, "{text}");
    assert!(text.contains("labels.push("), "{text}");
}

#[test]
fn a_loop_of_another_shape_stops_the_body() {
    for (from, to) in [
        ("labels.Add(t);", "labels.Add(t); labels.Add(t);"),
        ("labels.Add(t);", "labels.Add(t); var n = 1;"),
        ("LabelId = label }", "LabelId = message.Title }"),
        ("FindAsync([label]", "FindAsync([message.Title]"),
        (
            "StringComparer.Ordinal)",
            "StringComparer.OrdinalIgnoreCase)",
        ),
        ("if (t == null)", "if (t != null)"),
        (
            "await context.SaveChangesAsync(cancellationToken);\n            }",
            "}",
        ),
    ] {
        let body = format!("{AUTHOR}{}{POST}{END}", FOUND.replacen(from, to, 1));
        assert_ne!(body, found_or_added(), "{from}");
        refused(&written(&body), to);
    }
    // Another use of the list, after the loop.
    let used = format!("{AUTHOR}{FOUND}        labels.Clear();\n{POST}{END}");
    refused(&written(&used), "the list is changed");
}

const FREE: &str = r#"        var slug = message.Title;
        var unique = slug;
        for (var i = 1; await context.Posts.AnyAsync(x => x.Slug == unique, cancellationToken); i++)
        {
            unique = $"{slug}-{i}";
        }
"#;

fn searched() -> String {
    let post = POST.replace("Slug = message.Title", "Slug = unique");
    format!("{AUTHOR}{FOUND}{FREE}{post}{END}")
}

#[test]
fn a_query_is_asked_until_it_says_no() {
    let text = written(&searched());
    converted(&text);
    assert!(text.contains("let mut i: i32 = 1;"), "{text}");
    assert!(text.contains("while { "), "{text}");
    assert!(text.contains("SELECT EXISTS"), "{text}");
    assert!(text.contains("unique = format!("), "{text}");
    assert!(text.contains("i = i.wrapping_add(1);"), "{text}");
    assert!(text.contains("Slug: Some(unique"), "{text}");
}

#[test]
fn a_for_loop_of_another_shape_stops_the_body() {
    for (from, to) in [
        ("i++", "i += 2"),
        (
            "unique = $\"{slug}-{i}\";",
            "unique = $\"{slug}-{i}\"; break;",
        ),
        ("unique = $\"{slug}-{i}\";", "i = 3;"),
        (
            "unique = $\"{slug}-{i}\";",
            "unique = message.Title.ToLowerInvariant();",
        ),
        (
            "await context.Posts.AnyAsync(x => x.Slug == unique, cancellationToken)",
            "i < 3",
        ),
        ("var i = 1;", "var i = slug.Length;"),
    ] {
        let free = FREE.replacen(from, to, 1);
        assert_ne!(free, FREE, "{from}");
        let body = searched().replace(FREE, &free);
        refused(&written(&body), to);
    }
}

const ROWS: &str = r#"        await context.PostLabels.AddRangeAsync(labels.Select(x => new PostLabel { Post = post, Label = x }), cancellationToken);
"#;

/// The context's own begin, which RealWorld's behaviour calls.
pub(super) const BEGINS: &str = r#"public class Db : DbContext
{
    private IDbContextTransaction? _currentTransaction;
    public async Task BeginTransactionAsync(CancellationToken cancellationToken)
    {
        if (_currentTransaction != null) { return; }
        if (Database.IsRelational())
        {
            _currentTransaction = await Database.BeginTransactionAsync(Database.IsSqlite() ? IsolationLevel.Serializable : IsolationLevel.ReadCommitted, cancellationToken);
        }
    }
"#;

pub(super) const BEHAVIOUR: &str = r#"public interface IReadOnlyRequest { }
public class Wrap<TRequest, TResponse>(Db context) : IPipelineBehavior<TRequest, TResponse> where TRequest : IRequest<TResponse>
{
    public async ValueTask<TResponse> Handle(TRequest request, MessageHandlerDelegate<TRequest, TResponse> next, CancellationToken cancellationToken)
    {
        if (request is IReadOnlyRequest) { return await next(request, cancellationToken); }
        TResponse? result;
        try
        {
            await context.BeginTransactionAsync(cancellationToken);
            result = await next(request, cancellationToken);
            await context.CommitTransactionAsync(cancellationToken);
        }
        catch (Exception)
        {
            await context.RollbackTransactionAsync();
            throw;
        }
        return result;
    }
}"#;

pub(super) const REGISTERED: &str =
    "builder.Services.AddScoped(typeof(IPipelineBehavior<,>), typeof(Wrap<,>));\nvar app";

fn wrapping() -> String {
    CONTEXT.replace("public class Db : DbContext\n{\n", BEGINS)
}

fn joined() -> String {
    searched().replace(END, &format!("{ROWS}{END}"))
}

fn written_wrapped(context: &str, behaviour: &str, registered: &str, body: &str) -> String {
    let program = PROGRAM.replace("var app", registered);
    written_with(context, behaviour, &program, body)
}

#[test]
fn rows_of_a_string_key_are_added_inside_a_proven_transaction() {
    let text = written_wrapped(&wrapping(), BEHAVIOUR, REGISTERED, &joined());
    converted(&text);
    assert!(text.contains("for conv_item in labels.iter() {"), "{text}");
    assert!(text.contains("Some(Some(conv_made_post))"), "{text}");
    assert!(text.contains("post.PostLabels.push("), "{text}");
    assert!(
        text.contains("LabelId: conv_item.LabelId.clone()"),
        "{text}"
    );
    assert!(text.contains("conv_item.PostId = post.PostId"), "{text}");
    // Only the last save writes rows that differ in a string key.
    assert_eq!(text.matches(".save_ordinal().await").count(), 1, "{text}");
    // Named in REPORT.md (DECISIONS 24).
    assert!(text.contains("BE-W023"), "{text}");
}

/// DECISIONS 24: what EF saved (spikes/b2wo, the current culture) against the
/// ordinal order for keys of only lower-case ASCII letters and digits.
#[test]
fn lower_case_keys_keep_their_order_except_in_cultures_that_move_letters() {
    let recorded = include_str!("../../../../../../spikes/b2wo/expected/sqlite.txt");
    let plain = |case: &str| -> Vec<&str> {
        let block = recorded.split(&format!("## {case}\n")).nth(1).unwrap();
        block
            .split("\n## ")
            .next()
            .unwrap()
            .lines()
            .filter(|line| line.contains("INSERT INTO \"Code\""))
            .filter_map(|line| line.split("@p0='").nth(1)?.split('\'').next())
            .filter(|key| {
                key.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
            .collect()
    };
    let ordinal = |keys: &[&str]| {
        let mut keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
        keys.sort();
        keys
    };
    let usual = plain("ins-string-keys");
    assert_eq!(usual, ["a", "a10", "a9", "b"]);
    assert_eq!(ordinal(&usual), usual);
    // da-DK sorts "aa" after "z": the claim does not hold in every culture.
    let danish = plain("ins-string-keys-culture-da");
    assert_eq!(danish, ["b", "z", "aa"]);
    assert_ne!(ordinal(&danish), danish);
}

#[test]
fn without_the_proof_rows_of_a_string_key_refuse_the_handler() {
    let body = joined();
    let good = |text: &str| !text.contains("BE-X");
    let wrapped = wrapping();
    assert!(good(&written_wrapped(
        &wrapped, BEHAVIOUR, REGISTERED, &body
    )));
    for (why, context, behaviour, registered) in [
        ("not registered", wrapped.clone(), BEHAVIOUR.to_owned(), "var app".to_owned()),
        (
            "registered under a condition",
            wrapped.clone(),
            BEHAVIOUR.to_owned(),
            REGISTERED.replace("builder.Services", "if (args.Length > 0) builder.Services"),
        ),
        ("no begin", CONTEXT.to_owned(), BEHAVIOUR.to_owned(), REGISTERED.to_owned()),
        (
            "nothing begun",
            wrapped.clone(),
            BEHAVIOUR.replace("await context.BeginTransactionAsync(cancellationToken);", ""),
            REGISTERED.to_owned(),
        ),
        (
            "the request passes by",
            wrapped.clone(),
            BEHAVIOUR.replace("request is IReadOnlyRequest", "request is IRequest"),
            REGISTERED.to_owned(),
        ),
        (
            "a trigger",
            wrapped.replace("b.HasKey(t => new { t.PostId, t.LabelId });", "b.HasKey(t => new { t.PostId, t.LabelId }); b.ToTable(t => t.HasTrigger(\"seen\"));"),
            BEHAVIOUR.to_owned(),
            REGISTERED.to_owned(),
        ),
    ] {
        refused(&written_wrapped(&context, &behaviour, &registered, &body), why);
    }
}

#[test]
fn an_add_of_another_shape_stops_the_body() {
    let wrapped = wrapping();
    for (from, to) in [
        ("Post = post, Label = x", "Post = post, LabelId = x.LabelId"),
        ("Post = post, Label = x", "Post = post"),
        ("labels.Select(x", "labels.Where(y => true).Select(x"),
        (
            "Label = x }), cancellationToken);",
            "Label = x }), cancellationToken);\n        post.Title = \"x\";",
        ),
    ] {
        let rows = ROWS.replacen(from, to, 1);
        assert_ne!(rows, ROWS, "{from}");
        let body = joined().replace(ROWS, &rows);
        refused(&written_wrapped(&wrapped, BEHAVIOUR, REGISTERED, &body), to);
    }
    // Something but the answer after the save.
    let body = joined().replace(
        "return new Envelope(post);",
        "var n = post.Labels.Count;\n        return new Envelope(post);",
    );
    refused(
        &written_wrapped(&wrapped, BEHAVIOUR, REGISTERED, &body),
        "after the save",
    );
    // A member of the parent that asks the new rows for their other end.
    let asks = written_with_model(
        &MODEL.replace("Select(x => x.LabelId!)", "Select(x => x.Label!.LabelId!)"),
        &wrapped,
        BEHAVIOUR,
        &PROGRAM.replace("var app", REGISTERED),
        &joined(),
    );
    refused(&asks, "the list is asked for a navigation");
}

/// RealWorld's override, on the context of the other tests.
const ANSWERS: &str = r#"public class Db : DbContext
{
    private static readonly string[] UniqueFields = ["Slug"];
    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        try { return await base.SaveChangesAsync(cancellationToken); }
        catch (DbUpdateException exception) when (exception.InnerException is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 } or SqlException { Number: 2601 or 2627 })
        {
            var detail = exception.InnerException.Message;
            var field = UniqueFields.FirstOrDefault(name => detail.Contains($"Posts.{name}", StringComparison.Ordinal) || detail.Contains($"IX_Posts_{name}", StringComparison.Ordinal));
            if (field == null) { throw; }
            throw new RestException(HttpStatusCode.Conflict, field.ToLowerInvariant(), Constants.IN_USE);
        }
    }
"#;

const ERRORS: &str = r#"public class RestException(HttpStatusCode code, string field, string message) : Exception
{
    public HttpStatusCode Code { get; } = code;
    public string Field { get; } = field;
    public string Reason { get; } = message;
}
public static class Constants { public const string IN_USE = "has already been taken"; }"#;

#[test]
fn a_unique_index_answers_as_the_override_does_from_every_save() {
    let context = wrapping().replace("public class Db : DbContext\n{\n", ANSWERS);
    let text = written_wrapped(
        &context,
        &format!("{BEHAVIOUR}\n{ERRORS}"),
        REGISTERED,
        &joined(),
    );
    converted(&text);
    assert_eq!(
        text.matches(".tracker().take_unique()").count(),
        2,
        "{text}"
    );
    assert_eq!(
        text.matches("\"has already been taken\"").count(),
        2,
        "{text}"
    );
    assert!(text.contains("StatusCode::CONFLICT"), "{text}");
    assert!(text.contains("Posts.{conv_name}"), "{text}");
}

/// RealWorld's registration: the list in the options of `AddMediator`.
const LISTED: &str = "builder.Services.AddMediator(options => { options.PipelineBehaviors = [typeof(Other<,>), typeof(Wrap<,>),]; });\nvar app";

#[test]
fn the_behaviour_may_be_registered_in_the_mediator_options() {
    let body = joined();
    let listed = written_wrapped(&wrapping(), BEHAVIOUR, LISTED, &body);
    converted(&listed);
    for (why, registered) in [
        ("not listed", LISTED.replace("typeof(Wrap<,>),", "")),
        (
            "under a condition",
            LISTED.replace(
                "options.PipelineBehaviors",
                "if (args.Length > 0) options.PipelineBehaviors",
            ),
        ),
        (
            "set again",
            LISTED.replace("]; });", "]; options.PipelineBehaviors = []; });"),
        ),
        (
            "added under a condition",
            LISTED.replace("builder.Services", "if (args.Length > 0) builder.Services"),
        ),
        ("of no mediator", LISTED.replace("AddMediator", "AddOther")),
    ] {
        refused(
            &written_wrapped(&wrapping(), BEHAVIOUR, &registered, &body),
            why,
        );
    }
}
