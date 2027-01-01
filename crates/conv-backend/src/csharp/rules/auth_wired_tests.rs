//! Login converted into a new app (row 2914): a planted app of its own, and
//! what closes it. The answers were compared with ASP.NET by hand (100 cases).

use conv_core::model::SourceFile;

use crate::csharp::rules::tests::convert;

const PROGRAM: &str = r#"using App;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddCors();
builder.Services.AddControllers();
builder.Services.AddJwt(builder.Configuration);
builder.Services.AddAuthorization();
var app = builder.Build();
app.UseCors(x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod());
app.UseAuthentication();
app.UseAuthorization();
app.MapControllers();
app.Run();
"#;

const LOGIN: &str = r#"using System.Text;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.IdentityModel.Tokens;

namespace App;

public static class Login
{
    public static void AddJwt(this IServiceCollection services, IConfiguration configuration)
    {
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(configuration["Jwt:SigningKey"] ?? "");
        }
        catch (FormatException)
        {
            throw new InvalidOperationException("Jwt:SigningKey must be base64.");
        }
        if (
            bytes.Length < 40
            || bytes.Distinct().Count() < 20
            || Encoding.UTF8.GetString(bytes).Contains("not-a-real-secret", StringComparison.Ordinal)
            || Repeats(bytes)
        )
        {
            throw new InvalidOperationException("Jwt:SigningKey is weak.");
        }
        var signingKey = new SymmetricSecurityKey(bytes);
        var tokenValidationParameters = new TokenValidationParameters
        {
            ValidateIssuerSigningKey = true,
            ValidAlgorithms = [SecurityAlgorithms.HmacSha256],
            RequireSignedTokens = true,
            RequireExpirationTime = true,
            IssuerSigningKey = signingKey,
            ValidateIssuer = true,
            ValidIssuer = "issuer",
            ValidateAudience = true,
            ValidAudience = "audience",
            ValidateLifetime = true,
            ClockSkew = TimeSpan.Zero,
        };
        services
            .AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
            .AddJwtBearer(options =>
            {
                options.TokenValidationParameters = tokenValidationParameters;
                options.MapInboundClaims = false;
                options.Events = new JwtBearerEvents
                {
                    OnMessageReceived = (context) =>
                    {
                        var token = context.HttpContext.Request.Headers.Authorization.ToString();
                        if (token.StartsWith("Token ", StringComparison.OrdinalIgnoreCase))
                        {
                            context.Token = token["Token ".Length..].Trim();
                        }

                        return Task.CompletedTask;
                    },
                };
            });
    }

    private static bool Repeats(byte[] data)
    {
        for (var step = 1; step <= data.Length / 2; step++)
        {
            var same = true;
            for (var at = step; at < data.Length; at++)
            {
                if (data[at] == data[at % step])
                {
                    continue;
                }

                same = false;
                break;
            }

            if (same)
            {
                return true;
            }
        }

        return false;
    }
}
"#;

const CONTROLLER: &str = r#"using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Mvc;

namespace App;

[ApiController]
[Route("api/me")]
public class MeController : ControllerBase
{
    [Authorize(Roles = "admin")]
    [HttpGet]
    public string Get() => "me";
}
"#;

/// The routes file of the new app and whether `conv_auth.rs` is in it.
fn made(program: &str, login: &str, controller: &str) -> (String, bool) {
    let found = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("Login.cs", login),
        SourceFile::new("MeController.cs", controller),
    ]);
    let routes = found.files.get("src/conv_routes.rs");
    (
        routes.map(|f| f.render().text).unwrap_or_default(),
        found.files.contains_key("src/conv_auth.rs"),
    )
}

#[test]
fn a_known_login_guards_its_route() {
    let (routes, module) = made(PROGRAM, LOGIN, CONTROLLER);
    assert!(module);
    assert!(
        routes.contains("conv_guard(&[crate::conv_auth::Requirement::Role(&[\"admin\"])], true,"),
        "{routes}"
    );
    assert!(routes.contains("if key.weak(40, 20, \"not-a-real-secret\", true)"));
}

#[test]
fn what_is_not_known_leaves_the_route_closed() {
    let open = "conv_guard(&[";
    let swapped = PROGRAM.replace(
        "app.UseAuthentication();\napp.UseAuthorization();",
        "app.UseAuthorization();\napp.UseAuthentication();",
    );
    let logins = [
        LOGIN.replace("OnMessageReceived", "OnTokenValidated"),
        LOGIN.replace("break;", "continue;"),
        LOGIN.replace(
            "if (data[at] == data[at % step])",
            "if (data[at] != data[at % step])",
        ),
        LOGIN.replace("|| Repeats(bytes)", "|| false"),
        LOGIN.replace("bytes.Length < 40", "bytes.Length < 40 && Debug"),
        LOGIN.replace(
            "var signingKey",
            "bytes = new byte[32];\n        var signingKey",
        ),
        LOGIN.replace(
            "Convert.FromBase64String(configuration[\"Jwt:SigningKey\"] ?? \"\")",
            "Convert.FromBase64String(configuration[\"Jwt:SigningKey\"] ?? \"YWJj\")",
        ),
    ];
    for login in &logins {
        assert_ne!(login, LOGIN);
        let (routes, module) = made(PROGRAM, login, CONTROLLER);
        assert!(!module && !routes.contains(open), "{login}");
    }
    assert_ne!(swapped, PROGRAM);
    let (routes, module) = made(&swapped, LOGIN, CONTROLLER);
    assert!(!module && !routes.contains(open), "{routes}");
    for controller in [
        CONTROLLER.replace("Roles = \"admin\"", "Policy = \"x\""),
        CONTROLLER.replace("public string Get", "public override string Get"),
        CONTROLLER.replace("[HttpGet]", "[HttpGet]\n    [MyAuthorize]"),
    ] {
        assert_ne!(controller, CONTROLLER);
        let (routes, _) = made(PROGRAM, LOGIN, &controller);
        assert!(!routes.contains(open), "{controller}");
    }
}

/// A scheme named by a constant of the project is the scheme it spells.
#[test]
fn a_scheme_named_by_a_constant_is_read() {
    let named = |scheme: &str, names: &str| {
        let controller = CONTROLLER.replace(
            "Roles = \"admin\"",
            &format!("AuthenticationSchemes = {scheme}"),
        ) + names;
        made(PROGRAM, LOGIN, &controller)
            .0
            .contains("conv_guard(&[")
    };
    let one = "public static class Names { public const string Scheme = \"Bearer\"; }\n";
    assert!(named("Names.Scheme", one));
    let other = one.replace("\"Bearer\"", "\"Cookies\"");
    assert!(!named("Names.Scheme", &other));
    assert!(!named("Names.Scheme", ""));
    let twice =
        format!("{one}public static class Names {{ public static string Scheme => \"x\"; }}\n");
    assert!(!named("Names.Scheme", &twice));
}

/// Row 2928: what `MapIdentityApi` adds answers 501 at its own addresses.
#[test]
fn the_identity_addresses_are_registered_and_listed() {
    let program = PROGRAM.replace(
        "app.MapControllers();",
        "app.MapGroup(\"/api/Users\").MapIdentityApi<AppUser>();\napp.MapControllers();",
    );
    let found = convert(&[
        SourceFile::new("Program.cs", &program),
        SourceFile::new("Login.cs", LOGIN),
        SourceFile::new("MeController.cs", CONTROLLER),
    ]);
    let routes = found.files["src/conv_routes.rs"].render().text;
    let (_, access) =
        crate::rustgen::router_with(&found.plan, &[], Vec::new(), &Default::default());
    let listed: Vec<String> = access
        .iter()
        .filter(|r| r.path.contains(" /api/Users/"))
        .map(|r| {
            assert!(!r.open, "{}", r.path);
            assert!(r.verb.is_empty(), "{}", r.path);
            r.path.clone()
        })
        .collect();
    let all = [
        "POST /api/Users/register",
        "POST /api/Users/login",
        "POST /api/Users/refresh",
        "GET /api/Users/confirmEmail",
        "POST /api/Users/resendConfirmationEmail",
        "POST /api/Users/forgotPassword",
        "POST /api/Users/resetPassword",
        "POST /api/Users/manage/2fa",
        "GET /api/Users/manage/info",
        "POST /api/Users/manage/info",
    ];
    assert_eq!(listed, all);
    for path in ["/api/Users/refresh", "/api/Users/manage/info"] {
        assert!(routes.contains(path), "{routes}");
    }
}

const STORE: &str = r#"using Microsoft.EntityFrameworkCore;

namespace App;

public class Buyer
{
    public int BuyerId { get; set; }
    public string? Name { get; set; }
}

public class ShopContext : DbContext
{
    public ShopContext(DbContextOptions<ShopContext> options) : base(options) { }
    public DbSet<Buyer> Buyers => Set<Buyer>();
}
"#;

const EVENT: &str = r#"options.Events = new JwtBearerEvents
                {
                    OnTokenValidated = async context =>
                    {
                        var identity = context.Principal?.Identity as ClaimsIdentity;
                        var subject = identity?.FindFirst("sub");
                        if (
                            subject is null
                            || identity!.FindAll("sub").Count() != 1
                            || identity.FindAll("rev").Count() != 1
                            || identity.FindFirst("rev")?.Value != "7"
                            || !subject.Value.StartsWith("id:", StringComparison.Ordinal)
                            || !int.TryParse(subject.Value[3..], NumberStyles.None, CultureInfo.InvariantCulture, out var number)
                            || number <= 0
                        )
                        {
                            context.Fail("bad");
                            return;
                        }
                        var db = context.HttpContext.RequestServices.GetRequiredService<ShopContext>();
                        if (!await db.Buyers.AnyAsync(x => x.BuyerId == number, context.HttpContext.RequestAborted))
                        {
                            context.Fail("gone");
                            return;
                        }
                    },"#;

#[test]
fn the_check_of_the_user_is_run_in_front_of_the_routes() {
    let program = PROGRAM.replace(
        "builder.Services.AddCors();",
        "builder.Services.AddCors();\nbuilder.Services.AddDbContext<ShopContext>(o => o.UseSqlite(\"Data Source=shop.db\"));",
    );
    let login = LOGIN.replace(
        "options.Events = new JwtBearerEvents\n                {",
        EVENT,
    );
    assert_ne!(login, LOGIN);
    let found = convert(&[
        SourceFile::new("Program.cs", &program),
        SourceFile::new("Login.cs", &login),
        SourceFile::new("Store.cs", STORE),
        SourceFile::new("MeController.cs", CONTROLLER),
    ]);
    let routes = found.files["src/conv_routes.rs"].render().text;
    assert!(found.files.contains_key("src/conv_auth.rs"), "{routes}");
    for part in [
        "async fn conv_token_validated(",
        "SELECT EXISTS (SELECT 1 FROM ",
        "match conv_token_validated(&user).await",
        "crate::conv_auth::rejected(options)",
    ] {
        assert!(routes.contains(part), "{part}: {routes}");
    }
    // .NET 8 and later find a claim by its exact type, older ones without
    // regard to case: only a token that reads the same in both passes.
    for claim in ["sub", "rev"] {
        let counted = format!("conv_count(user, {claim:?}) != 1");
        assert!(routes.contains(&counted), "{routes}");
    }
    assert!(crate::rustgen::auth::TEMPLATE.contains(".filter(move |(t, _)| t == kind)"));
    // An entity the queries cannot read leaves login closed.
    let other = login.replace("db.Buyers.AnyAsync", "db.Sellers.AnyAsync");
    let (routes, module) = made(&program, &other, CONTROLLER);
    assert!(!module && !routes.contains("conv_guard(&["), "{routes}");
}

const MINE: &str = r#"using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Mvc;

namespace App;

[ApiController]
[Route("api/mine")]
public class MineController : ControllerBase
{
    [Authorize]
    [HttpGet]
    public string Get() => User.FindFirst("sub")!.Value;
}
"#;

const HOOKED: &str = r#"using Microsoft.EntityFrameworkCore;

namespace App;

public class LogContext : DbContext
{
    public override Task<int> SaveChangesAsync(CancellationToken token = default) =>
        base.SaveChangesAsync(token);
}
"#;

/// What still stands on the way of the one route, with every action walked.
fn on_the_way(login: &str, controller: &str) -> Vec<String> {
    on_the_way_of([PROGRAM, HOOKED], login, controller)
}

/// [`on_the_way`] with one certain SQLite database behind the context.
fn on_the_way_on_sqlite(login: &str, controller: &str) -> Vec<String> {
    let program = PROGRAM.replace(
        "var app",
        "builder.Services.AddDbContext<LogContext>(o => o.UseSqlite(\"Data Source=a.db\"));\nvar app",
    );
    let hooked = HOOKED.replace(
        "public override",
        "public DbSet<Line> Lines { get; set; } = null!;\n    public override",
    ) + "public class Line { public int Id { get; set; } }\n";
    on_the_way_of([&program, &hooked], login, controller)
}

fn on_the_way_of([program, hooked]: [&str; 2], login: &str, controller: &str) -> Vec<String> {
    crate::csharp::rules::setup::WALK_ALL.set(true);
    let found = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("Login.cs", login),
        SourceFile::new("MineController.cs", controller),
        SourceFile::new("Log.cs", hooked),
    ]);
    crate::csharp::rules::setup::WALK_ALL.set(false);
    let access: Vec<_> = found.drafts.iter().flat_map(|(_, d)| &d.routes).collect();
    let route = access.iter().find(|r| r.path.contains("api/mine"));
    let route = route.expect("the route is listed");
    route
        .around
        .iter()
        .filter(|s| s.state != conv_core::model::AroundState::Converted)
        .map(|s| s.kind.clone())
        .collect()
}

/// Mode B: the caller of a converted login is verified, so reading it is no
/// reason to keep an address closed. Everything else still is.
#[test]
fn with_login_converted_reading_the_caller_does_not_close() {
    let walk = "walk of the code".to_owned();
    let hook = "save hook".to_owned();
    let way = on_the_way(LOGIN, MINE);
    assert!(!way.contains(&walk), "{way:?}");
    // Nothing on the way writes, so no save hook can run for this GET.
    assert!(!way.contains(&hook), "{way:?}");
    // It may write: the walk tells only the worst thing it met.
    let posted = MINE.replace("[HttpGet]", "[HttpPost]");
    assert!(on_the_way(LOGIN, &posted).contains(&walk));
    let both = MINE.replace("[HttpGet]", "[HttpGet]\n    [HttpDelete]");
    assert!(on_the_way(LOGIN, &both).contains(&walk));
    // Not followed stays closed.
    let unknown = MINE.replace(
        "=> User.FindFirst(\"sub\")!.Value;",
        "{ dynamic x = User; return x.Name; }",
    );
    assert!(on_the_way(LOGIN, &unknown).contains(&walk));
    // Mode A: login that is not converted leaves the caller unverified.
    let unread = LOGIN.replace("OnMessageReceived", "OnChallenge");
    assert!(on_the_way(&unread, MINE).contains(&walk));

    // With saving on (row 2983) the walk of a route that writes accepts both
    // a write and a read of the verified caller. The save hook of this
    // project is not converted, so the address stays closed by it.
    crate::csharp::rules::saving::with_saving(true, || {
        let way = on_the_way_on_sqlite(LOGIN, &posted);
        assert!(!way.contains(&walk) && way.contains(&hook), "{way:?}");
        // With no certain database a write stays closed by its walk too.
        assert!(on_the_way(LOGIN, &posted).contains(&walk));
        // A GET that shares the action, a call that is not followed and a
        // caller that is not verified still close.
        assert!(on_the_way(LOGIN, &both).contains(&walk));
        assert!(on_the_way(LOGIN, &unknown).contains(&walk));
        assert!(on_the_way(&unread, &posted).contains(&walk));
        assert!(on_the_way(&unread, MINE).contains(&walk));
    });
}

/// Karan F1: a GET that writes and also reads the caller must stay closed.
#[test]
fn a_get_that_writes_and_reads_the_caller_stays_closed() {
    let walk = "walk of the code".to_owned();
    let read = "User.FindFirst(\"sub\")!.Value";
    let write = "File.AppendAllText(\"log\", \"x\")";
    let body = |text: String| {
        MINE.replace(
            "=> User.FindFirst(\"sub\")!.Value;",
            &format!("{{ {text} }}"),
        )
    };
    for text in [
        format!("{write}; return {read};"),
        format!("var who = {read}; {write}; return who;"),
    ] {
        assert!(
            on_the_way(LOGIN, &body(text.clone())).contains(&walk),
            "{text}"
        );
    }
}

const STORED: &str = r#"using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Mvc;

namespace App;

[ApiController]
[Route("api/mine")]
public class MineController : ControllerBase
{
    private readonly Store _store;
    public MineController(Store store) { _store = store; }
    [Authorize]
    [HttpGet]
    public string Get() { _store.Run(); return User.FindFirst("sub")!.Value; }
}
"#;

const PARTS: &str = r#"using Microsoft.EntityFrameworkCore;
using MediatR;

namespace App;

public class Item { public int Id { get; set; } public string Name { get; set; } }
public class BaseContext : DbContext { public void Flush() => base.SaveChanges(); }
public interface IUnit { int SaveChanges(); }
public class LogContext : BaseContext, IUnit
{
    public DbSet<Item> Items { get; set; }
    public override Task<int> SaveChangesAsync(CancellationToken token = default) =>
        base.SaveChangesAsync(token);
}
public class Flusher
{
    private readonly LogContext _db;
    public Flusher(LogContext db) { _db = db; }
    public void Done() { _db.SaveChanges(); }
}
public class Store
{
    private readonly LogContext _db;
    private readonly Flusher _flusher;
    private readonly IMediator _bus;
    public Store(LogContext db, Flusher flusher, IMediator bus)
    {
        _db = db;
        _flusher = flusher;
        _bus = bus;
    }
    public void Run() { PLANT }
}
"#;

/// The way of the address whose service does `plant`, beside `more`.
fn stored(plant: &str, more: &str) -> Vec<String> {
    crate::csharp::rules::setup::WALK_ALL.set(true);
    let parts = PARTS.replace("PLANT", plant);
    let more =
        format!("using MediatR;\nusing Microsoft.EntityFrameworkCore;\nnamespace App;\n{more}");
    let found = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Login.cs", LOGIN),
        SourceFile::new("MineController.cs", STORED),
        SourceFile::new("Parts.cs", &parts),
        SourceFile::new("More.cs", &more),
    ]);
    crate::csharp::rules::setup::WALK_ALL.set(false);
    let routes = found.drafts.iter().flat_map(|(_, d)| &d.routes);
    let route = routes.into_iter().find(|r| r.path.contains("api/mine"));
    route
        .expect("the route is listed")
        .around
        .iter()
        .filter(|s| s.state != conv_core::model::AroundState::Converted)
        .map(|s| format!("{}: {}", s.kind, s.why))
        .collect()
}

fn hooked(way: &[String]) -> bool {
    way.iter().any(|s| s.starts_with("save hook"))
}

const NOTED: &str = "public class Seen : INotification {}\npublic class SeenHandler : INotificationHandler<Seen>\n{\n    private readonly LogContext _db;\n    public SeenHandler(LogContext db) { _db = db; }\n    public Task Handle(Seen note, CancellationToken token) { HANDLE return Task.CompletedTask; }\n}\n";

const AROUND_IT: &str = "public class Ping : IRequest<int> {}\npublic class PingHandler : IRequestHandler<Ping, int>\n{\n    public Task<int> Handle(Ping ping, CancellationToken token) => Task.FromResult(1);\n}\npublic class Saving<TRequest, TResponse> : IPipelineBehavior<TRequest, TResponse>\n{\n    private readonly LogContext _db;\n    public Saving(LogContext db) { _db = db; }\n    public async Task<TResponse> Handle(TRequest request, RequestHandlerDelegate<TResponse> next, CancellationToken token)\n    {\n        HANDLE\n        return await next();\n    }\n}\n";

/// The save hook is lifted for a GET only when nothing on its way saves.
#[test]
fn a_save_hook_stays_for_a_get_that_can_save() {
    let read = "var all = _db.Items.ToList();";
    let way = stored(read, "");
    assert!(!hooked(&way), "{way:?}");
    for plant in [
        "_db.SaveChanges();",
        "_flusher.Done();",
        "_db.Flush();",
        "((IUnit)_db).SaveChanges();",
        "Func<int> save = _db.SaveChanges; save();",
        "_db.Items.Where(i => i.Id > 0).ExecuteDelete();",
        "_db.Items.ExecuteUpdate(s => s.SetProperty(i => i.Name, \"x\"));",
        "_db.Database.ExecuteSqlRaw(\"delete from Items\");",
        "var rows = _db.Items.FromSqlRaw(\"delete from Items returning *\").ToList();",
        "var one = _db.Items.First(); one.Name = \"x\"; _flusher.Done();",
    ] {
        let way = stored(plant, "");
        assert!(hooked(&way), "{plant}: {way:?}");
    }
}

#[test]
fn a_save_hook_stays_when_a_handler_or_behaviour_saves() {
    for (send, parts) in [
        ("_bus.Publish(new Seen());", NOTED),
        ("_bus.Send(new Ping());", AROUND_IT),
    ] {
        let quiet = stored(
            send,
            &parts.replace("HANDLE", "var all = _db.Items.ToList();"),
        );
        assert!(!hooked(&quiet), "{send}: {quiet:?}");
        let saving = stored(send, &parts.replace("HANDLE", "_db.SaveChanges();"));
        assert!(hooked(&saving), "{send}: {saving:?}");
    }
}

/// `value[5..]` is read. On a project type it calls `Slice`, which is walked.
#[test]
fn a_range_is_walked_and_so_is_the_slice_it_calls() {
    let way = stored("var rest = \"user:1\"[5..];", "");
    assert!(way.is_empty() || !hooked(&way), "{way:?}");
    let own = "public class Rows\n{\n    private readonly LogContext _db;\n    public Rows(LogContext db) { _db = db; }\n    public int Length => 9;\n    public int Slice(int from, int count) { HANDLE return from; }\n}\npublic class Reader\n{\n    public static int Of(Rows rows) => rows[5..];\n}\n";
    let run = "var rest = Reader.Of(new Rows(_db));";
    let quiet = stored(run, &own.replace("HANDLE", ""));
    assert!(!hooked(&quiet), "{quiet:?}");
    let saving = stored(run, &own.replace("HANDLE", "_db.SaveChanges();"));
    assert!(hooked(&saving), "{saving:?}");
    // The same through an indexer that takes the range.
    let own = own.replace(
        "public int Slice(int from, int count) { HANDLE return from; }",
        "public int this[System.Range part] { get { HANDLE return 1; } }",
    );
    let saving = stored(run, &own.replace("HANDLE", "_db.SaveChanges();"));
    assert!(hooked(&saving), "{saving:?}");
}

const MAPPED: &str = r#"using Riok.Mapperly.Abstractions;
public class Thing
{
    public int Id { get; init; }
    public string? Name { get; set; }
    public List<Item> Parts { get; init; } = new();
}
public class Card
{
    public string? Name { get; init; }
    public bool Seen { get; set; }
}
[Mapper]
public partial class Cards
{
    [MapperIgnoreSource(nameof(Thing.Id))]
    [MapperIgnoreSource(nameof(Thing.Parts))]
    [MapperIgnoreTarget(nameof(Card.Seen))]
    public partial Card Of(Thing thing);
}
"#;

/// A Mapperly method has no code here. It is read only in the one shape whose
/// whole effect is known: plain properties of the same name and type.
#[test]
fn a_plain_mapper_is_read_and_anything_else_of_mapperly_is_not() {
    let run = "var card = new Cards().Of(new Thing());";
    let way = stored(run, MAPPED);
    assert!(!hooked(&way), "{way:?}");
    for (from, to) in [
        (
            "[Mapper]",
            "[Mapper(EnumMappingStrategy = EnumMappingStrategy.ByName)]",
        ),
        ("[Mapper]", "[Mapper]\n[Other]"),
        ("using Riok.Mapperly.Abstractions;", "using Other;"),
        (
            "public partial class Cards",
            "public partial class Cards : Base",
        ),
        (
            "    public partial Card Of(Thing thing);",
            "    public partial Card Of(Thing thing);\n    private string Map(string name) => name;",
        ),
        (
            "[MapperIgnoreTarget(nameof(Card.Seen))]",
            "[MapProperty(\"Id\", \"Seen\")]",
        ),
        ("    [MapperIgnoreTarget(nameof(Card.Seen))]\n", ""),
        (
            "public string? Name { get; init; }",
            "public Item? Name { get; init; }",
        ),
        (
            "public string? Name { get; init; }",
            "public string Name { get; init; }",
        ),
        (
            "public string? Name { get; set; }",
            "public string? Name => Stamp();",
        ),
        (
            "public string? Name { get; set; }",
            "public string? Name { get { return null; } set { } }",
        ),
        (
            "public class Card\n{",
            "public class Card\n{\n    public Card() { }",
        ),
        ("public class Card\n{", "public class Card : Base\n{"),
        ("public class Thing\n{", "public class Thing : Base\n{"),
        ("Of(Thing thing)", "Of(Thing thing, int extra)"),
        (
            "[Mapper]",
            "[assembly: MapperDefaults(AllowNullPropertyAssignment = false)]\n[Mapper]",
        ),
    ] {
        let more = MAPPED.replacen(from, to, 1);
        assert_ne!(more, MAPPED, "{from}");
        let way = stored(run, &more);
        assert!(hooked(&way), "{to}: {way:?}");
    }
}

/// Two actions of one name are walked one by one: each is closed or open by
/// what its own body reaches, and by the overloads it calls.
#[test]
fn an_overloaded_action_is_walked_by_itself() {
    let two = MINE.replace(
        "    public string Get() => User.FindFirst(\"sub\")!.Value;\n",
        "    public string Get() => FIRST;\n\n    [Authorize]\n    [HttpGet(\"{id}\")]\n    public string Get(int id) { File.AppendAllText(\"log\", \"x\"); return \"x\"; }\n",
    );
    let ways = |first: &str| {
        let controller = two.replace("FIRST", first);
        crate::csharp::rules::setup::WALK_ALL.set(true);
        let found = convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("Login.cs", LOGIN),
            SourceFile::new("MineController.cs", &controller),
        ]);
        crate::csharp::rules::setup::WALK_ALL.set(false);
        let routes = found.drafts.iter().flat_map(|(_, d)| &d.routes);
        let mut ways: Vec<(String, bool)> = routes
            .filter(|r| r.path.contains("api/mine"))
            .map(|r| {
                let closed = r.around.iter().any(|s| s.kind == "walk of the code");
                (r.path.clone(), closed)
            })
            .collect();
        ways.sort();
        ways.into_iter()
            .map(|(_, closed)| closed)
            .collect::<Vec<_>>()
    };
    assert_eq!(ways("User.FindFirst(\"sub\")!.Value"), [false, true]);
    // Calling the other one brings it on the way.
    assert_eq!(ways("Get(1)"), [true, true]);
}
