// The EF Core judge of GET /api/tags, with every database setting left at its default.
//   judge seed <rows>   EnsureCreated (SQLite: the file is then in WAL mode) and synthetic tags
//   judge defaults      prints the ADO.NET defaults of the two drivers
//   judge               serves GET /api/tags
// B2_ENGINE sqlite|postgres, B2_CS the connection string (environment only, never printed).
using Microsoft.EntityFrameworkCore;

if (args is ["defaults"])
{
    var s = new Microsoft.Data.Sqlite.SqliteConnectionStringBuilder();
    var n = new Npgsql.NpgsqlConnectionStringBuilder();
    using var c = new Microsoft.Data.Sqlite.SqliteConnection();
    Console.WriteLine($"Sqlite: DefaultTimeout={s.DefaultTimeout} s (command timeout and busy retry), Pooling={s.Pooling}, no pool size keyword");
    Console.WriteLine($"Npgsql: MaxPoolSize={n.MaxPoolSize}, MinPoolSize={n.MinPoolSize}, Timeout={n.Timeout} s, CommandTimeout={n.CommandTimeout} s, MaxAutoPrepare={n.MaxAutoPrepare}");
    return;
}

var sqlite = Environment.GetEnvironmentVariable("B2_ENGINE") == "sqlite";
var address = Environment.GetEnvironmentVariable("B2_CS")!;
var builder = WebApplication.CreateBuilder();
builder.Logging.SetMinimumLevel(LogLevel.Error);
builder.Services.AddDbContext<Ctx>(o => { if (sqlite) o.UseSqlite(address); else o.UseNpgsql(address); });
var app = builder.Build();

if (args is ["seed", var rows])
{
    using var scope = app.Services.CreateScope();
    var db = scope.ServiceProvider.GetRequiredService<Ctx>();
    db.Database.EnsureCreated();
    var count = int.Parse(rows);
    db.Database.SetCommandTimeout(600);
    if (sqlite)
        db.Database.ExecuteSqlRaw("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{0}) INSERT INTO \"Tags\" SELECT printf('tag%08d',i) FROM n", count);
    else
        db.Database.ExecuteSqlRaw("INSERT INTO \"Tags\" SELECT 'tag'||lpad(i::text,8,'0') FROM generate_series(1,{0}) i", count);
    return;
}

app.MapGet("/api/tags", async (Ctx db) =>
{
    var tags = await db.Tags.OrderBy(x => x.TagId).AsNoTracking().ToListAsync();
    return Results.Json(new { tags = tags.Select(x => x.TagId).ToList() });
});
app.Run();

public class Tag { public string TagId { get; set; } = ""; }
public class Ctx(DbContextOptions<Ctx> o) : DbContext(o)
{
    public DbSet<Tag> Tags => Set<Tag>();
}
