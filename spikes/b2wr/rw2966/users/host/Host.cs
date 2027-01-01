// Row 3025. Two modes:
//   serve <sqlite|postgres> <connection string>   RealWorld's user addresses on loopback
//   db    <sqlite|postgres> <base>                one JSON command a line on stdin, for
//                                                 users.py: tables, rows, its hasher
using System.Data.Common;
using System.Text.Json;
using System.Text.Json.Nodes;
using Conduit;
using Conduit.Features;
using Conduit.Features.Users;
using Conduit.Infrastructure;
using Conduit.Infrastructure.Errors;
using Conduit.Infrastructure.Security;
using FluentValidation;
using Mediator;
using Microsoft.EntityFrameworkCore;

System.Globalization.CultureInfo.DefaultThreadCurrentCulture = System.Globalization.CultureInfo.InvariantCulture;
var (mode, engine, basis) = (args[0], args[1], args[2]);
void Use(DbContextOptionsBuilder b, string address)
{
    if (engine == "sqlite") b.UseSqlite(address);
    else if (engine == "sqlserver") b.UseSqlServer(address);
    else b.UseNpgsql(address);
}

if (mode == "db")
{
    var hasher = new PasswordHasher();
    while (Console.ReadLine() is { } line)
    {
        var ask = JsonNode.Parse(line)!;
        var op = (string)ask["op"]!;
        var said = new JsonObject();
        try
        {
            if (op == "hash")
                said["hex"] = Convert.ToHexString(await hasher.Hash((string)ask["password"]!, []));
            else if (op == "verify")
                said["result"] = hasher.Verify((string)ask["password"]!, Convert.FromHexString((string)ask["hash"]!),
                    Convert.FromHexString((string)ask["salt"]!)).ToString();
            else
            {
                var name = (string)ask["db"]!;
                var address = engine == "sqlite" ? $"Data Source={basis}/{name}.db;Pooling=False" : $"{basis};Database={name};Pooling=false";
                if (op == "create")
                {
                    var b = new DbContextOptionsBuilder<ConduitContext>();
                    Use(b, address);
                    using var context = new ConduitContext(b.Options);
                    context.Database.EnsureDeleted();
                    context.Database.EnsureCreated();
                }
                else
                {
                    using DbConnection c = engine == "sqlite" ? new Microsoft.Data.Sqlite.SqliteConnection(address)
                        : engine == "sqlserver" ? new Microsoft.Data.SqlClient.SqlConnection(address)
                        : new Npgsql.NpgsqlConnection(address);
                    c.Open();
                    using var q = c.CreateCommand();
                    q.CommandText = (string)ask["sql"]!;
                    var n = 0;
                    foreach (var a in ask["args"]?.AsArray() ?? new JsonArray())
                    {
                        var p = q.CreateParameter();
                        p.ParameterName = $"@p{n++}";
                        p.Value = a switch
                        {
                            null => DBNull.Value,
                            JsonObject o => Convert.FromHexString((string)o["hex"]!),
                            _ when a.GetValueKind() == JsonValueKind.Number => (int)a,
                            _ => (string)a!,
                        };
                        q.Parameters.Add(p);
                    }
                    var rows = new JsonArray();
                    using (var r = q.ExecuteReader())
                        while (r.Read())
                        {
                            var row = new JsonArray();
                            for (var i = 0; i < r.FieldCount; i++)
                                row.Add(r.IsDBNull(i) ? null : r.GetValue(i) switch
                                {
                                    byte[] bytes => new JsonObject { ["hex"] = Convert.ToHexString(bytes) },
                                    long l => JsonValue.Create(l),
                                    int l => JsonValue.Create(l),
                                    var v => JsonValue.Create(v.ToString()),
                                });
                            rows.Add(row);
                        }
                    said["rows"] = rows;
                }
            }
        }
        catch (Exception e) { said["error"] = e.GetType().Name + ": " + e.Message; }
        Console.WriteLine(said.ToJsonString());
    }
    return;
}

// As Program.cs, for these two controllers.
var builder = WebApplication.CreateBuilder(new WebApplicationOptions { EnvironmentName = "Production" });
builder.Logging.ClearProviders();
builder.WebHost.UseUrls("http://127.0.0.1:0");
builder.Services.AddDbContext<ConduitContext>(o => Use(o, basis));
builder.Services.AddLocalization(x => x.ResourcesPath = "Resources");
builder.Services.AddControllers(opt =>
    {
        opt.Conventions.Add(new ApiRoutePrefixConvention("api"));
        opt.Filters.Add<ValidatorActionFilter>();
    })
    .AddJsonOptions(opt => opt.JsonSerializerOptions.DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never);
builder.Services.AddSingleton<IHttpContextAccessor, HttpContextAccessor>();
builder.Services.AddScoped<IMediator, Sender>();
builder.Services.AddScoped<IRequestHandler<Login.Command, UserEnvelope>, Login.Handler>();
builder.Services.AddScoped<IRequestHandler<Create.Command, UserEnvelope>, Create.Handler>();
builder.Services.AddScoped<IRequestHandler<Edit.Command, UserEnvelope>, Edit.Handler>();
builder.Services.AddScoped<IRequestHandler<Details.Query, UserEnvelope>, Details.QueryHandler>();
builder.Services.AddSingleton<IValidator<Login.Command>, Login.CommandValidator>();
builder.Services.AddSingleton<IValidator<Create.Command>, Create.CommandValidator>();
builder.Services.AddSingleton<IValidator<Edit.Command>, Edit.CommandValidator>();
builder.Services.AddSingleton<IValidator<Details.Query>, Details.QueryValidator>();
builder.Services.AddSingleton<ConduitMapper>();
builder.Services.AddScoped<ICurrentUserAccessor, CurrentUserAccessor>();
builder.Services.AddScoped<IPasswordHasher, PasswordHasher>();
builder.Services.AddScoped<IJwtTokenGenerator, JwtTokenGenerator>();
builder.Services.AddJwt(builder.Configuration);
builder.Services.AddAuthorization();
var app = builder.Build();
app.UseMiddleware<ErrorHandlingMiddleware>();
app.UseRouting();
app.UseAuthentication();
app.UseAuthorization();
app.MapControllers();
await app.StartAsync();
Console.WriteLine($"Listening on {app.Urls.First()}");
await app.WaitForShutdownAsync();
