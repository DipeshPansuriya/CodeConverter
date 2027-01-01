//! Row 2921: the database and login set-up methods.

use conv_core::model::{Project, RouteAccess, SourceFile};

use super::super::behaviours::pipeline;

use super::super::tests::{convert, convert_skipped};

const PROGRAM: &str = r#"using Shop;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDatabase(builder.Configuration);
builder.Services.AddLogin(builder.Configuration);
builder.Services.AddAuthorization();
var app = builder.Build();
app.UseAuthentication();
app.UseAuthorization();
app.MapControllers();
app.Run();
"#;

const SETUP: &str = r#"namespace Shop;
public static class Setup
{
    public static void AddDatabase(this IServiceCollection services, IConfiguration configuration)
    {
        var provider = configuration["Db:Provider"] ?? "sqlite";
        var connection = configuration.GetConnectionString("Shop");
        switch (provider.Trim().ToLowerInvariant())
        {
            case "sqlite":
                services.AddDbContext<LiteContext>(o => o.UseSqlite(connection ?? "Data Source=s.db"));
                services.AddScoped<ShopContext>(sp => sp.GetRequiredService<LiteContext>());
                break;
            case "sqlserver":
                if (string.IsNullOrWhiteSpace(connection))
                {
                    throw new InvalidOperationException("no address");
                }
                services.AddDbContext<ServerContext>(o => o.UseSqlServer(connection));
                services.AddScoped<ShopContext>(sp => sp.GetRequiredService<ServerContext>());
                break;
            default:
                throw new InvalidOperationException("unknown provider");
        }
    }

    public static void AddLogin(this IServiceCollection services, IConfiguration configuration)
    {
        services.AddOptions();
        byte[] key;
        try
        {
            key = Convert.FromBase64String(configuration["Jwt:Key"] ?? "");
        }
        catch (FormatException)
        {
            throw new InvalidOperationException("bad key");
        }
        if (key.Length < 32 || key.Distinct().Count() < 16 || Repeats(key))
        {
            throw new InvalidOperationException("weak key");
        }
        var signing = new SymmetricSecurityKey(key);
        var credentials = new SigningCredentials(signing, SecurityAlgorithms.HmacSha256);
        var issuer = "issuer";
        services.Configure<IssuerOptions>(o =>
        {
            o.Issuer = issuer;
            o.Credentials = credentials;
        });
        var parameters = new TokenValidationParameters
        {
            IssuerSigningKey = credentials.Key,
            ValidAlgorithms = [SecurityAlgorithms.HmacSha256],
            ClockSkew = TimeSpan.Zero,
        };
        services
            .AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
            .AddJwtBearer(options =>
            {
                options.TokenValidationParameters = parameters;
                options.MapInboundClaims = false;
                options.Events = new JwtBearerEvents
                {
                    OnTokenValidated = async context => { context.Fail("x"); },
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

    private static bool Repeats(byte[] key)
    {
        for (var i = 1; i < key.Length; i++)
        {
            if (key[i] == key[0]) continue;
            return false;
        }
        return true;
    }
}
public class IssuerOptions { public string Issuer { get; set; } public object Credentials { get; set; } }
"#;

const DATA: &str = r#"using Microsoft.EntityFrameworkCore;
namespace Shop;
public class ShopContext : DbContext
{
    public DbSet<Item> Items { get; set; }
}
public class LiteContext : ShopContext { }
public class ServerContext : ShopContext { }
public class Item { public int Id { get; set; } }
"#;

const APP: &str = r#"using Microsoft.AspNetCore.Mvc;
[Route("c")]
public class C : ControllerBase
{
    [HttpGet] public int Get() => 1;
}
"#;

fn run(program: &str, setup: &str, more: &[(&str, &str)]) -> (RouteAccess, String) {
    let mut files = vec![
        SourceFile::new("Program.cs", program),
        SourceFile::new("S.cs", setup),
        SourceFile::new("D.cs", DATA),
        SourceFile::new("C.cs", APP),
    ];
    files.extend(more.iter().map(|(p, t)| SourceFile::new(*p, *t)));
    let c = convert(&files);
    let router = c
        .drafts
        .iter()
        .find(|(_, d)| !d.routes.is_empty())
        .map(|(_, d)| format!("{:?}", d.files))
        .unwrap_or_default();
    let mut routes: Vec<RouteAccess> = c
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .filter(|r| r.path == "/c")
        .collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    (routes.remove(0), router)
}

#[test]
fn the_two_set_up_methods_open_the_route_with_the_check_and_the_guard() {
    let (found, router) = run(PROGRAM, SETUP, &[]);
    assert!(found.open, "{found:#?}");
    for wanted in ["conv_check_database(); ", "conv_no_login", "Db:Provider"] {
        assert!(router.contains(wanted), "{wanted} not in {router}");
    }
}

#[test]
fn a_changed_set_up_method_closes() {
    for (from, to) in [
        // the database
        (
            "case \"sqlite\":",
            "case \"sqlite\":\n                Audit.Start();",
        ),
        (
            "throw new InvalidOperationException(\"unknown provider\");",
            "break;",
        ),
        (
            "o.UseSqlite(connection ?? \"Data Source=s.db\")",
            "o.UseSqlite(Find(connection))",
        ),
        (
            "o.UseSqlite(connection ?? \"Data Source=s.db\")",
            "o.UseSqlite(connection).AddInterceptors(new Audit())",
        ),
        // login: an event that reads a cookie or the query
        (
            "context.HttpContext.Request.Headers.Authorization.ToString()",
            "context.HttpContext.Request.Query[\"access_token\"].ToString()",
        ),
        (
            "return Task.CompletedTask;",
            "context.Token ??= context.Request.Cookies[\"t\"];\n                        return Task.CompletedTask;",
        ),
        (
            "options.MapInboundClaims = false;",
            "options.ForwardDefaultSelector = c => \"other\";",
        ),
        (
            "options.MapInboundClaims = false;",
            "options.Authority = \"http://x\";",
        ),
        (
            "services.AddOptions();",
            "services.AddOptions();\n        services.AddCookie();",
        ),
        ("Repeats(key))", "Repeats(key) || Install(services))"),
        ("if (key[i] == key[0]) continue;", "Audit.Seen(key);"),
    ] {
        let setup = SETUP.replacen(from, to, 1);
        assert_ne!(setup, SETUP, "{from}");
        let (found, _) = run(PROGRAM, &setup, &[]);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

#[test]
fn something_else_that_touches_login_closes() {
    for (path, text) in [
        ("T.cs", "class T : IClaimsTransformation { }"),
        ("P.cs", "class P : IAuthorizationPolicyProvider { }"),
        ("appsettings.json", "{\"Authentication\":{\"Schemes\":{}}}"),
    ] {
        let (found, _) = run(PROGRAM, SETUP, &[(path, text)]);
        assert!(!found.open, "{path}: {found:#?}");
    }
    for (from, to) in [
        (
            "builder.Services.AddAuthorization();",
            "builder.Services.AddAuthorization(o => o.FallbackPolicy = o.DefaultPolicy);",
        ),
        ("builder.Services.AddLogin(builder.Configuration);\n", ""),
    ] {
        let program = PROGRAM.replace(from, to);
        let (found, _) = run(&program, SETUP, &[]);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

const BEHAVIOUR: &str = r#"namespace Shop;
public interface IReads { }
public class Wrap<TRequest, TResponse>(ShopContext context) : IPipelineBehavior<TRequest, TResponse>
    where TRequest : notnull, IMessage
{
    public async ValueTask<TResponse> Handle(TRequest request, MessageHandlerDelegate<TRequest, TResponse> next, CancellationToken token)
    {
        if (request is IReads)
        {
            return await next(request, token);
        }
        await context.BeginTransactionAsync(token);
        return await next(request, token);
    }
}
public record Read : IRequest<int>, IReads;
public record Write : IRequest<int>;
public class ReadHandler : IRequestHandler<Read, int>
{
    public async ValueTask<int> Handle(Read message, CancellationToken token) => 1;
}
public class WriteHandler : IRequestHandler<Write, int>
{
    public async ValueTask<int> Handle(Write message, CancellationToken token) => 1;
}
public static class More
{
    public static void AddMore(this IServiceCollection services)
    {
        services.AddMediator(o => { o.PipelineBehaviors = [typeof(Wrap<,>)]; });
    }
}
"#;

const SENDS: &str = r#"using Microsoft.AspNetCore.Mvc;
using Shop;
[Route("c")]
public class C(IMediator mediator) : ControllerBase
{
    [HttpGet] public ValueTask<int> Get(CancellationToken token) => mediator.Send(new Read(), token);
}
"#;

fn send(behaviour: &str, controller: &str) -> RouteAccess {
    let program = "using Shop;\nvar builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nbuilder.Services.AddMore();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";
    let c = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("B.cs", behaviour),
        SourceFile::new("D.cs", DATA),
        SourceFile::new("C.cs", controller),
    ]);
    c.drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .find(|r| r.path == "/c")
        .unwrap()
}

#[test]
fn a_marked_request_passes_the_behaviour_and_no_other_does() {
    let found = send(BEHAVIOUR, SENDS);
    assert!(found.open, "{found:#?}");
    let found = send(BEHAVIOUR, &SENDS.replace("new Read()", "new Write()"));
    assert!(!found.open, "{found:#?}");
    for (from, to) in [
        ("if (request is IReads)", "if (request is IReads && true)"),
        (
            "return await next(request, token);\n        }\n        await",
            "Log(request);\n            return await next(request, token);\n        }\n        await",
        ),
        ("(ShopContext context)", "(Audit audit)"),
        (
            "public async ValueTask<TResponse>",
            "static Wrap() { }\n    public async ValueTask<TResponse>",
        ),
    ] {
        let changed = BEHAVIOUR.replacen(from, to, 1);
        assert_ne!(changed, BEHAVIOUR, "{from}");
        let found = send(&changed, SENDS);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

#[test]
fn an_address_opens_only_when_its_walk_is_clean() {
    let hooked = DATA.replace(
        "public DbSet<Item> Items { get; set; }",
        "public DbSet<Item> Items { get; set; }\n    public override int SaveChanges() => 0;",
    );
    let open = |app: &str| {
        let c = convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("S.cs", SETUP),
            SourceFile::new("D.cs", &hooked),
            SourceFile::new("C.cs", app),
        ]);
        c.drafts
            .iter()
            .flat_map(|(_, d)| d.routes.clone())
            .find(|r| r.path == "/c")
            .unwrap()
    };
    let clean = open(APP);
    assert!(clean.open, "{clean:#?}");
    let asks = open(&APP.replace("Get() => 1", "Get() => User.Identity == null ? 1 : 2"));
    assert!(!asks.open, "{asks:#?}");
    let writes = open(&APP.replace(
        "Get() => 1",
        "Get() { new ShopContext().SaveChanges(); return 1; }",
    ));
    assert!(!writes.open, "{writes:#?}");
}

#[test]
fn a_test_project_that_nothing_names_does_not_stop_sends() {
    let harness = "class H { void A(IServiceProvider p) { p.GetRequiredService<IMediator>(); } }";
    let tests = "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /></ItemGroup></Project>";
    let blocked = |app: &str| {
        let files = [
            ("src/App.csproj", app),
            ("t/T.csproj", tests),
            ("t/H.cs", harness),
        ];
        pipeline(&Project {
            root: Default::default(),
            files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
            skipped: Vec::new(),
        })
        .blocked
    };
    assert_eq!(blocked("<Project />"), None);
    let named = "<Project><ProjectReference Include=\"../t/T.csproj\" /></Project>";
    assert!(blocked(named).is_some());
}

/// The route `/c` of the whole sample with one file put in place of another.
fn with(program: &str, setup: &str, data: &str, app: &str, skipped: bool) -> bool {
    let files = [
        ("Program.cs", program),
        ("S.cs", setup),
        ("D.cs", data),
        ("C.cs", app),
    ];
    let files: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect();
    let c = match skipped {
        false => convert(&files),
        true => convert_skipped(&files, &[("Guard.cs", "too large")]),
    };
    c.drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .any(|r| r.path == "/c" && r.open)
}

/// What a caller of the reach walk has to check beside it (row 2915).
#[test]
fn what_the_walk_does_not_see_still_closes() {
    assert!(with(PROGRAM, SETUP, DATA, APP, false));
    assert!(
        !with(PROGRAM, SETUP, DATA, APP, true),
        "a file that is not read"
    );
    let controllers = "builder.Services.AddControllers();";
    for to in [
        "builder.Services.AddControllers(o => o.Filters.Add<Audit>());",
        "builder.Services.AddControllers(o => o.Conventions.Add(new Audit()));",
        "builder.Services.AddControllers(o => o.ModelBinderProviders.Insert(0, new Audit()));",
        "builder.Services.AddControllers().AddJsonOptions(o => o.JsonSerializerOptions.Converters.Add(new Audit()));",
        "builder.Services.AddControllers();\nbuilder.Services.AddResponseCaching();",
        "builder.Services.AddControllers();\nbuilder.Services.AddCors(o => o.AddDefaultPolicy(p => p.AllowCredentials()));",
        "builder.Services.AddControllers();\nbuilder.Services.AddMediatorCaching();",
    ] {
        let program = PROGRAM.replace(controllers, to);
        assert!(!with(&program, SETUP, DATA, APP, false), "{to}");
    }
    for (from, to) in [
        (
            "app.MapControllers();",
            "app.MapControllers().RequireAuthorization();",
        ),
        (
            "app.MapControllers();",
            "app.UseResponseCaching();\napp.MapControllers();",
        ),
        (
            "app.MapControllers();",
            "app.UseCors(\"any\");\napp.MapControllers();",
        ),
        (
            "app.MapControllers();",
            "app.UseTenant();\napp.MapControllers();",
        ),
        (
            "app.MapControllers();",
            "app.MapControllers();\napp.MapGet(\"/m\", () => 1);",
        ),
    ] {
        let program = PROGRAM.replace(from, to);
        assert!(!with(&program, SETUP, DATA, APP, false), "{to}");
    }
    for to in [
        "public class LiteContext : ShopContext { protected override void OnConfiguring(DbContextOptionsBuilder b) => b.UseLazyLoadingProxies(); }",
        "public class LiteContext : ShopContext { void M(ModelBuilder b) => b.Entity<Item>().Navigation(x => x.Id).AutoInclude(); }",
    ] {
        let data = DATA.replace("public class LiteContext : ShopContext { }", to);
        assert!(!with(PROGRAM, SETUP, &data, APP, false), "{to}");
    }
    let options = format!("{SETUP}public class JsonOptions {{ }}\n");
    assert!(
        !with(PROGRAM, &options, DATA, APP, false),
        "a framework options name"
    );
    for attribute in [
        "[ResponseCache(Duration = 60)]",
        "[OutputCache]",
        "[EnableCors]",
    ] {
        let app = APP.replace("[HttpGet]", &format!("{attribute}\n    [HttpGet]"));
        assert!(!with(PROGRAM, SETUP, DATA, &app, false), "{attribute}");
    }
    // Inherited: the walk is asked for the class that declares the action.
    let inherited = "using Microsoft.AspNetCore.Mvc;\npublic class BaseController : ControllerBase\n{\n    [HttpGet] public int Get() => 1;\n}\n[Route(\"c\")]\npublic class C : BaseController { }\n";
    assert!(!with(PROGRAM, SETUP, DATA, inherited, false), "inherited");
    // Two classes of one name in one file.
    let twice = format!(
        "{APP}namespace Other {{ public class C : ControllerBase {{ [HttpPost] public int Get() => 2; }} }}\n"
    );
    assert!(
        !with(PROGRAM, SETUP, DATA, &twice, false),
        "two of one name"
    );
}

/// With no login, database set-up or read-through, the walk still runs.
#[test]
fn an_address_is_walked_in_a_project_without_any_of_the_set_up() {
    let program = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";
    let open = |app: &str| with(program, "", "", app, false);
    super::WALK_ALL.set(true);
    assert!(open(APP));
    assert!(!open(&APP.replace(
        "Get() => 1",
        "Get() => User.Identity == null ? 1 : 2"
    )));
    assert!(!open(
        &APP.replace("Get() => 1", "Get() => Elsewhere.Read()")
    ));
}
