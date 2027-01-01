//! Row 2983: the transaction behaviour of a write, and the switch for writes.

use conv_core::model::AroundState;
use conv_core::model::SourceFile;

use super::saving::with_saving;
use super::tests::{convert, convert_project};

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDbContext<Db>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Db")));
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class Item { public int Id { get; set; } public string Name { get; set; } = ""; }
public record Answer(string Name);
public record Change(string Name) : IRequest<Answer>;
public record Ask(string Name) : IRequest<Answer>, IReads;
public interface IReads;
public class ChangeHandler : IRequestHandler<Change, Answer>
{
    public async ValueTask<Answer> Handle(Change message, CancellationToken token)
    {
        return new Answer(message.Name);
    }
}
public class AskHandler : IRequestHandler<Ask, Answer>
{
    public async ValueTask<Answer> Handle(Ask message, CancellationToken token)
    {
        return new Answer(message.Name);
    }
}
[Route("asks")]
public class AsksController(IMediator mediator) : ControllerBase
{
    [HttpGet("{name}")]
    public ValueTask<Answer> Get(string name, CancellationToken token) =>
        mediator.Send(new Ask(name), token);
    [HttpPost("{name}")]
    public ValueTask<Answer> Post(string name, CancellationToken token) =>
        mediator.Send(new Change(name), token);
}
"#;

const CONTEXT: &str = r#"using System.Data;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Storage;
namespace Shop;
public class Db(DbContextOptions options) : DbContext(options)
{
    private IDbContextTransaction? _currentTransaction;
    public DbSet<Item> Items { get; init; } = null!;

    public async Task BeginTransactionAsync(CancellationToken cancellationToken)
    {
        if (_currentTransaction != null)
        {
            return;
        }
        if (Database.IsRelational())
        {
            _currentTransaction = await Database.BeginTransactionAsync(
                Database.IsSqlite() ? IsolationLevel.Serializable : IsolationLevel.ReadCommitted,
                cancellationToken
            );
        }
    }

    public async Task CommitTransactionAsync(CancellationToken cancellationToken)
    {
        try
        {
            if (_currentTransaction != null)
            {
                await _currentTransaction.CommitAsync(cancellationToken);
            }
        }
        catch
        {
            await RollbackTransactionAsync();
            throw;
        }
        finally
        {
            if (_currentTransaction != null)
            {
                await _currentTransaction.DisposeAsync();
            }
            _currentTransaction = null;
        }
    }

    public async Task RollbackTransactionAsync()
    {
        try
        {
            if (_currentTransaction != null)
            {
                await _currentTransaction.RollbackAsync();
            }
        }
        finally
        {
            if (_currentTransaction != null)
            {
                await _currentTransaction.DisposeAsync();
            }
            _currentTransaction = null;
        }
    }
}
"#;

const BEHAVIOUR: &str = r#"namespace Shop;
public class Around<TIn, TOut>(Db db) : IPipelineBehavior<TIn, TOut>
    where TIn : notnull, IMessage
{
    public async ValueTask<TOut> Handle(
        TIn asked,
        MessageHandlerDelegate<TIn, TOut> onwards,
        CancellationToken stop
    )
    {
        if (asked is IReads)
        {
            return await onwards(asked, stop);
        }
        TOut? got;

        try
        {
            await db.BeginTransactionAsync(stop);

            got = await onwards(asked, stop);

            await db.CommitTransactionAsync(stop);
        }
        catch (Exception)
        {
            await db.RollbackTransactionAsync();
            throw;
        }

        return got;
    }
}
"#;

const SETUP: &str = r#"namespace Shop;
public static class Setup
{
    public static void Wire(this IServiceCollection services)
    {
        services.AddMediator(options =>
        {
            options.PipelineBehaviors = [typeof(Around<,>)];
        });
    }
}
"#;

/// The two methods on `Sender`, the read one and the write one.
fn sends(context: &str, behaviour: &str, more: &str) -> (String, String) {
    sends_with(true, context, behaviour, more)
}

fn sends_with(on: bool, context: &str, behaviour: &str, more: &str) -> (String, String) {
    let converted = with_saving(on, || {
        convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("A.cs", APP),
            SourceFile::new("C.cs", context),
            SourceFile::new("B.cs", behaviour),
            SourceFile::new("S.cs", SETUP),
            SourceFile::new("M.cs", more),
        ])
    });
    let text: String = converted.files.values().map(|f| f.render().text).collect();
    let method = |request: &str| {
        let part = text
            .split("impl crate::conv_runtime::Sender {")
            .skip(1)
            .find(|p| {
                let head = p.split('{').next().unwrap_or("");
                head.contains(&format!("{request})"))
            })
            .unwrap_or_else(|| panic!("no sender of {request}: {text}"));
        part[..part.find("\n}\n").unwrap_or(part.len())].to_owned()
    };
    (method("Ask"), method("Change"))
}

#[test]
fn a_write_is_sent_inside_the_transaction_the_source_opens() {
    let (read, write) = sends(CONTEXT, BEHAVIOUR, "");
    assert!(!read.contains("conv_transaction"), "{read}");
    assert!(read.contains(".Handle(message)"), "{read}");
    let at = |what: &str| {
        write
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {write}"))
    };
    assert!(at(".begin(true)") < at(".Handle(message)"), "{write}");
    assert!(at(".Handle(message)") < at(".commit()"), "{write}");
    assert!(
        at("Err(error) => {") < at("conv_transaction.rollback().await;"),
        "{write}"
    );
    assert!(write.contains("Err(error)\n"), "{write}");
}

/// The switch as it is shipped: the same project, no write is sent.
#[test]
fn with_saving_off_no_write_is_sent() {
    let (read, write) = sends_with(false, CONTEXT, BEHAVIOUR, "");
    assert!(read.contains(".Handle(message)"), "{read}");
    assert!(write.contains("not_converted(\"BE-X010\")"), "{write}");
    assert!(!write.contains(".Handle(message)"), "{write}");
    assert!(!write.contains("conv_transaction"), "{write}");
}

#[test]
fn any_other_shape_of_the_behaviour_refuses_the_write() {
    let cases = [
        (
            "commit in finally",
            "await db.CommitTransactionAsync(stop);\n        }\n        catch",
            "}\n        finally\n        {\n            await db.CommitTransactionAsync(stop);\n        }\n        catch",
        ),
        (
            "error swallowed",
            "            throw;\n        }\n\n        return got;",
            "        }\n\n        return got!;",
        ),
        (
            "work after commit",
            "return got;",
            "Note(got);\n        return got;",
        ),
        (
            "catches less",
            "catch (Exception)",
            "catch (InvalidOperationException)",
        ),
        (
            "never commits",
            "            await db.CommitTransactionAsync(stop);\n",
            "",
        ),
    ];
    for (name, from, to) in cases {
        let changed = BEHAVIOUR.replacen(from, to, 1);
        assert_ne!(changed, BEHAVIOUR, "{name}");
        let (_, write) = sends(CONTEXT, &changed, "");
        assert!(write.contains("not_converted"), "{name}: {write}");
    }
}

#[test]
fn any_other_shape_of_the_context_refuses_the_write() {
    let cases = [
        (
            "another level",
            "IsolationLevel.ReadCommitted,",
            "IsolationLevel.Snapshot,",
        ),
        (
            "rollback does nothing",
            "await _currentTransaction.RollbackAsync();",
            "await Task.CompletedTask;",
        ),
        (
            "no rollback on a failed commit",
            "            await RollbackTransactionAsync();\n",
            "",
        ),
        (
            "field used elsewhere",
            "public DbSet<Item>",
            "public void Drop() { _currentTransaction = null; }\n    public DbSet<Item>",
        ),
    ];
    for (name, from, to) in cases {
        let changed = CONTEXT.replacen(from, to, 1);
        assert_ne!(changed, CONTEXT, "{name}");
        let (_, write) = sends(&changed, BEHAVIOUR, "");
        assert!(write.contains("not_converted"), "{name}: {write}");
    }
}

#[test]
fn a_project_that_could_change_what_the_transaction_means_refuses_the_write() {
    for (name, more) in [
        (
            "another caller of begin",
            "namespace Shop; public class Job { public async Task Run(Db db) { await db.BeginTransactionAsync(default); } }",
        ),
        (
            "a send inside a send",
            "namespace Shop; public class Job(IMediator mediator) { }",
        ),
        (
            "a second class of the context",
            "namespace Shop; public class Other : Db { } public class Job(Other db) { }",
        ),
        (
            "an extension of its own",
            "namespace Shop; public static class X { public static bool IsSqlite(this object o) => false; }",
        ),
        (
            "a level of its own",
            "namespace Shop; public enum IsolationLevel { Serializable, ReadCommitted }",
        ),
    ] {
        let (read, write) = sends(CONTEXT, BEHAVIOUR, more);
        assert!(write.contains("not_converted"), "{name}: {write}");
        assert!(read.contains(".Handle(message)"), "{name}: {read}");
    }
}

const SAVES: &str = r#"public class ChangeHandler(Db db) : IRequestHandler<Change, Answer>
{
    public async ValueTask<Answer> Handle(Change message, CancellationToken token)
    {
        var item = new Item { Name = message.Name };
        db.Items.Add(item);
        await db.SaveChangesAsync(token);
        return new Answer(message.Name);
    }
}"#;

/// The write route of a project whose handler saves: what on its way still
/// closes it. (The small project has other reasons to stay closed.)
fn stopping(context: &str, more: &str) -> Vec<String> {
    stopping_with(true, context, more)
}

fn stopping_with(on: bool, context: &str, more: &str) -> Vec<String> {
    let at = APP.find("public class ChangeHandler").unwrap();
    let end = APP.find("public class AskHandler").unwrap();
    let app = format!("{}{SAVES}\n{}", &APP[..at], &APP[end..]);
    let converted = with_saving(on, || {
        convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("A.cs", &app),
            SourceFile::new("C.cs", context),
            SourceFile::new("B.cs", BEHAVIOUR),
            SourceFile::new("S.cs", SETUP),
            SourceFile::new("M.cs", more),
        ])
    });
    let route = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.routes)
        .find(|r| r.verb == "POST")
        .expect("a POST route");
    route
        .around
        .iter()
        .filter(|s| s.state != AroundState::Converted)
        .map(|s| format!("{} {}: {}", s.kind, s.name, s.why))
        .collect()
}

#[test]
fn nothing_on_the_way_of_a_route_that_saves_through_the_tracker_closes_it() {
    let stops = stopping(CONTEXT, "");
    assert!(stops.is_empty(), "{stops:#?}");
}

#[test]
fn a_save_hook_that_is_not_converted_closes_the_route() {
    let hooked = CONTEXT.replacen(
        "public DbSet<Item>",
        "public override Task<int> SaveChangesAsync(CancellationToken token = default) => base.SaveChangesAsync(token);\n    public DbSet<Item>",
        1,
    );
    let interceptor = "namespace Shop; public class Watch : SaveChangesInterceptor { }";
    let base =
        "namespace Shop; public class Base : DbContext { public override int SaveChanges() => 0; }";
    for (context, more) in [
        (hooked.as_str(), ""),
        (CONTEXT, interceptor),
        (CONTEXT, base),
    ] {
        let stops = stopping(context, more);
        assert!(
            stops.iter().any(|s| s.starts_with("save hook")),
            "{more}: {stops:#?}"
        );
    }
}

#[test]
fn with_saving_off_a_route_that_saves_stays_closed() {
    let stops = stopping_with(false, CONTEXT, "");
    for kind in ["pipeline behaviour", "walk of the code"] {
        assert!(stops.iter().any(|s| s.starts_with(kind)), "{stops:#?}");
    }
}

/// The write route and the send of a project on another database.
fn on_database(program: &str) -> (Vec<String>, String) {
    let at = APP.find("public class ChangeHandler").unwrap();
    let end = APP.find("public class AskHandler").unwrap();
    let app = format!("{}{SAVES}\n{}", &APP[..at], &APP[end..]);
    let converted = with_saving(true, || {
        convert(&[
            SourceFile::new("Program.cs", program),
            SourceFile::new("A.cs", &app),
            SourceFile::new("C.cs", CONTEXT),
            SourceFile::new("B.cs", BEHAVIOUR),
            SourceFile::new("S.cs", SETUP),
            SourceFile::new("M.cs", ""),
        ])
    });
    let route = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.routes)
        .find(|r| r.verb == "POST")
        .expect("a POST route");
    let stops = route
        .around
        .iter()
        .filter(|s| s.state != AroundState::Converted)
        .map(|s| format!("{} {}: {}", s.kind, s.name, s.why))
        .collect();
    let text = converted.files.values().map(|f| f.render().text).collect();
    (stops, text)
}

/// A write opens only on a database it was judged on.
fn closed_on(program: &str, said: &str) {
    assert_ne!(program, PROGRAM);
    let (stops, text) = on_database(program);
    let why = format!("writing is opened for SQLite, PostgreSQL and SQL Server only, and {said}");
    assert!(stops.iter().any(|s| s.contains(&why)), "{stops:#?}");
    assert!(!text.contains("conv_transaction"), "{text}");
}

#[test]
fn a_postgresql_project_opens_the_write() {
    let (stops, text) = on_database(&PROGRAM.replace("UseSqlite", "UseNpgsql"));
    assert!(stops.is_empty(), "{stops:#?}");
    assert!(text.contains("conv_transaction"), "{text}");
}

#[test]
fn a_sql_server_project_opens_the_write() {
    let (stops, text) = on_database(&PROGRAM.replace("UseSqlite", "UseSqlServer"));
    assert!(stops.is_empty(), "{stops:#?}");
    assert!(text.contains("conv_transaction"), "{text}");
}

#[test]
fn a_database_that_is_not_certain_keeps_the_write_closed() {
    let one = "o.UseSqlite(builder.Configuration.GetConnectionString(\"Db\"))";
    let two = "{ if (args.Length > 0) o.UseSqlite(\"a\"); else o.UseNpgsql(\"b\"); }";
    closed_on(
        &PROGRAM.replace(one, two),
        "which database this project uses is not certain",
    );
}

/// What stops the write route, and the generated code.
fn posted(app: &str, more: &str, packages: &str, on: bool) -> (Vec<String>, String) {
    let project = format!(
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup>{packages}</ItemGroup></Project>"
    );
    let converted = with_saving(on, || {
        convert_project(
            &[
                SourceFile::new("Program.cs", PROGRAM),
                SourceFile::new("A.cs", app),
                SourceFile::new("C.cs", CONTEXT),
                SourceFile::new("B.cs", BEHAVIOUR),
                SourceFile::new("S.cs", SETUP),
                SourceFile::new("M.cs", more),
            ],
            &[("App.csproj", &project)],
        )
    });
    let route = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.routes)
        .find(|r| r.verb == "POST")
        .expect("a POST route");
    let stops: Vec<String> = route
        .around
        .iter()
        .filter(|s| s.state != AroundState::Converted)
        .map(|s| format!("{} {}: {}", s.kind, s.name, s.why))
        .collect();
    let text = converted.files.values().map(|f| f.render().text).collect();
    (stops, text)
}

/// The handler that saves a name made by a `[GeneratedRegex]` method.
fn slugged(slug: &str, on: bool) -> (Vec<String>, String) {
    let at = APP.find("public class ChangeHandler").unwrap();
    let end = APP.find("public class AskHandler").unwrap();
    let saves = SAVES.replace("Name = message.Name", "Name = Slug.Make(message.Name)");
    let app = format!("{}{saves}\n{}", &APP[..at], &APP[end..]);
    posted(&app, slug, "", on)
}

const SLUG: &str = r#"using System.Text.RegularExpressions;
namespace Shop;
public static partial class Slug
{
    public static string Make(string phrase)
    {
        var str = phrase.ToLowerInvariant();
        str = Spaces().Replace(str, "-");
        return str;
    }

    [GeneratedRegex("\\s")]
    private static partial Regex Spaces();
}
"#;

#[test]
fn a_write_may_use_a_generated_regex_the_translator_writes() {
    let (stops, text) = slugged(SLUG, true);
    assert!(stops.is_empty(), "{stops:#?}");
    assert!(!text.contains("Slug.Make not converted"), "{text}");
    assert!(text.contains("conv_c.is_whitespace()"), "{text}");
}

#[test]
fn any_other_generated_regex_keeps_the_write_closed() {
    let replace = "str = Spaces().Replace(str, \"-\");";
    let used = |to: &str| SLUG.replacen(replace, to, 1);
    let cases = [
        SLUG.replacen("\\\\s\")]", "\\\\s\", RegexOptions.IgnoreCase)]", 1),
        SLUG.replacen("\\\\s\")]", "\\\\w\")]", 1),
        SLUG.replacen("    [GeneratedRegex(\"\\\\s\")]\n", "", 1),
        used("str = Spaces().IsMatch(str) ? \"a\" : str;"),
        used("str = Spaces().Replace(str, \"$0\");"),
        used("str = Spaces().Replace(str, str);"),
        used("str = Spaces().Replace(str, \"-\", 1);"),
        format!("{SLUG}public static class Other {{ public static object Get() => Spaces(); }}"),
        format!("{SLUG}public class GeneratedRegexAttribute : System.Attribute {{ }}"),
        format!("{SLUG}public class Regex {{ }}"),
    ];
    for slug in cases {
        assert_ne!(slug, SLUG);
        // The walk refuses it, or the translator leaves the function a stub,
        // which closes the route.
        let (stops, text) = slugged(&slug, true);
        assert!(
            !stops.is_empty() || text.contains("Slug.Make not converted"),
            "{slug}"
        );
    }
}

const MEDIATOR: &str = r#"<PackageReference Include="Mediator.Abstractions" Version="3.0.0" />"#;

const BARE: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

const BODY: &str = r#"using Microsoft.AspNetCore.Mvc;
namespace Shop;
public record Command(string Name) : IRequest<string>;
public class CommandHandler : IRequestHandler<Command, string>
{
    public async ValueTask<string> Handle(Command message, CancellationToken token)
    {
        return message.Name;
    }
}
[ApiController]
[Route("x")]
public class XController : ControllerBase
{
    [HttpPost]
    public string Post([FromBody] Command command) => command.Name;
}
"#;

/// Whether a request record is refused as a body for its base.
fn refused_body(using: &str, more: &str, packages: &str, on: bool) -> bool {
    let project = format!(
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup>{packages}</ItemGroup></Project>"
    );
    let body = format!("{using}\n{BODY}");
    let converted = with_saving(on, || {
        convert_project(
            &[
                SourceFile::new("Program.cs", BARE),
                SourceFile::new("A.cs", &body),
                SourceFile::new("M.cs", more),
            ],
            &[("App.csproj", &project)],
        )
    });
    let text: String = converted.files.values().map(|f| f.render().text).collect();
    text.contains("BE-X011")
}

#[test]
fn the_marker_of_the_mediator_package_is_a_plain_base_of_a_body() {
    assert!(!refused_body("using Mediator;", "", MEDIATOR, true));
    let other = r#"<PackageReference Include="MediatR" Version="12.0.0" />"#;
    assert!(!refused_body("using MediatR;", "", other, true));
    assert!(!refused_body("", "global using Mediator;", MEDIATOR, true));
}

#[test]
fn any_other_marker_keeps_the_body_refused() {
    for (using, more, packages) in [
        ("using Mediator;", "", ""),
        ("using MediatR;", "", MEDIATOR),
        ("", "", MEDIATOR),
        (
            "using Mediator;",
            "namespace Other { public interface IRequest<T> { } } namespace Third { public interface IRequest<T> { } }",
            MEDIATOR,
        ),
    ] {
        assert!(
            refused_body(using, more, packages, true),
            "{using} {more} {packages}"
        );
    }
    assert!(refused_body("using Mediator;", "", MEDIATOR, false));
}
