// The judge for saving. EF runs each case of ../cases.tsv on a fresh copy of one seed.
//   run     <engine> <base> <results> <sql>   EF side: results and statements
//   prepare <engine> <base> <list>            a fresh copy per case for the converted side
//   report  <engine> <base> <said> <results>  converted side: what it said, plus what is stored
//   exec    <engine> <address> <sql>          the other session, for the converted side
//   sqlserver-text <cases> <sql>              (the SQL Server build) text only
using System.Data.Common;
using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Microsoft.EntityFrameworkCore.Infrastructure;
using Microsoft.EntityFrameworkCore.Storage;
using Shop;

CultureInfo.DefaultThreadCurrentCulture = CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
var mode = args[0];
var cases = File.ReadAllLines(Path.Combine(Environment.GetEnvironmentVariable("B2W_HERE")!, "cases.tsv"))
    .Select(x => x.Split('\t')).Select((x, i) => (Name: x[0], Class: x[1], Database: $"c{i:000}")).ToList();

#if SQLSERVER
if (mode == "sqlserver-text")
{
var text = new StringBuilder("-- SQL Server: statement text only, NOT RUN (no server). Answers were made up.\n");
foreach (var c in cases)
{
    var capture = new Capture();
    var (context, run) = Make(c.Class, "sqlserver", "Server=127.0.0.1;Database=none", capture, new NoConnection(), new NoTransaction(), new NoServer());
    var stopped = "";
    using (context)
    {
        // Only statements are wanted; what a case does with made-up answers is not looked at.
        try { await (Task)run.GetType().GetMethod(c.Name)!.Invoke(run, null)!; }
        catch (Exception e) { stopped = e.GetType().Name; }
    }
    text.Append($"## {c.Name}\n").Append(string.Concat(capture.Lines.Select(x => x + "\n")));
    if (stopped != "") text.Append($"-- stopped here ({stopped}): the text above may be incomplete\n");
}
File.WriteAllText(args[1], Mask(text.ToString()));
return;
}
#endif
var engine = args[1];
var basis = args[2];
// SQLite has no sequences, so EF cannot make a UseHiLo model on it: those cases are PostgreSQL only.
if (engine == "sqlite") cases.RemoveAll(x => x.Class == "Catalog");
if (mode == "exec")
{
    await Sql(engine, basis, args[3]);
    return;
}
if (mode == "prepare")
{
    await Seed(engine, basis);
    var list = new StringBuilder();
    foreach (var c in cases) list.Append($"{c.Name}\t{await Copy(engine, basis, c.Database)}\n");
    File.WriteAllText(args[3], list.ToString());
    return;
}
if (mode == "report")
{
    var report = new StringBuilder();
    foreach (var c in cases)
    {
        var said = Path.Combine(args[3], c.Name);
        report.Append($"## {c.Name}\n").Append(File.ReadAllText(said)).Append(await Stored(engine, Address(engine, basis, c.Database)));
    }
    File.WriteAllText(args[4], Mask(report.ToString()));
    return;
}
await Seed(engine, basis);
var results = new StringBuilder();
var statements = new StringBuilder();
foreach (var c in cases)
{
    var address = await Copy(engine, basis, c.Database);
    OtherSession.Real = x => Sql(engine, address, x);
    var capture = new Capture();
    var (context, run) = Make(c.Class, engine, address, capture);
    string said = "-", error = "none", cause = "";
    using (context)
    {
        try
        {
            var task = (Task)run.GetType().GetMethod(c.Name)!.Invoke(run, null)!;
            await task;
            said = Show(task.GetType().GetProperty("Result")!.GetValue(task));
        }
        catch (AppError e) { error = $"AppError {e.Field} {e.Message}"; }
        catch (Exception e)
        {
            error = e.GetType().Name;
            var inner = e;
            while (inner.InnerException is not null) inner = inner.InnerException;
            cause = $"-- {inner.GetType().Name}: {inner.Message.Split('\n')[0]}\n";
        }
    }
    results.Append($"## {c.Name}\nreturn: {said}\nerror: {error}\n").Append(await Stored(engine, address));
    statements.Append($"## {c.Name}\n").Append(string.Concat(capture.Lines.Select(x => x + "\n"))).Append(cause);
}
File.WriteAllText(args[3], Mask(results.ToString()));
File.WriteAllText(args[4], Mask(statements.ToString()));

// One scope: a context and the controller that holds it.
static (DbContext, object) Make(string kind, string engine, string address, params IInterceptor[] extra)
{
    DbContextOptions<T> Options<T>() where T : DbContext
    {
        var b = new DbContextOptionsBuilder<T>();
        if (typeof(T) == typeof(TodoContext)) b.AddInterceptors(new AuditInterceptor(), new DispatchEventsInterceptor());
        b.AddInterceptors(extra);
#if SQLSERVER
        b.UseSqlServer(address.StartsWith("db:") ? $"{Environment.GetEnvironmentVariable("B2_ADDRESS")};Database={address[3..]};Pooling=false" : address);
#else
        if (engine == "sqlite") b.UseSqlite(address); else b.UseNpgsql(address);
#endif
        return b.Options;
    }
    switch (kind)
    {
        case "Shop": { var c = new ShopContext(Options<ShopContext>()); return (c, new ShopWrites(c)); }
        case "Conduit": { var c = new ConduitContext(Options<ConduitContext>()); return (c, new ConduitWrites(c)); }
        case "Todo": { var c = new TodoContext(Options<TodoContext>()); return (c, new TodoWrites(c)); }
        case "Order": { var c = new OrderContext(Options<OrderContext>()); return (c, new OrderWrites(c)); }
        default: { var c = new CatalogContext(Options<CatalogContext>()); return (c, new CatalogWrites(c)); }
    }
}

// A date of today is made at run time (database default, audit): it is masked.
static string Mask(string text) => Regex.Replace(text, @"\d{4}-\d\d-\d\d[ T]\d\d:\d\d:\d\d(\.\d+)?(\+00(:00)?|Z)?", m =>
    Math.Abs((DateTime.Parse(m.Value[..10], CultureInfo.InvariantCulture) - DateTime.UtcNow.Date).TotalDays) <= 1 ? "<now>" : m.Value);

static string Value(object? v) => v switch
{
    null or DBNull => "<null>",
    string s => $"'{s}'",
    DateTime d => d.ToString("yyyy-MM-dd HH:mm:ss.ffffff", CultureInfo.InvariantCulture),
    DateTimeOffset o => o.ToString("yyyy-MM-dd HH:mm:ss.ffffffzzz", CultureInfo.InvariantCulture),
    _ => Convert.ToString(v, CultureInfo.InvariantCulture)!,
};

static string Show(object? v) => v switch
{
    List<int> x => string.Join(",", x),
    List<string> x => string.Join(",", x.Select(y => Value(y))),
    Sample s => string.Join("|", new object?[] { s.Id, s.Text, s.Note, s.Code, s.Count, s.Amount, s.At, s.Loose }.Select(Value)),
    Gadget g => string.Join("|", new object?[] { g.Id, g.Name, g.Status, g.Qty, g.Made, g.Total }.Select(Value)),
    _ => Value(v),
};

// SQL Server's address holds a password, so only "db:<name>" is ever passed around.
static string Address(string engine, string basis, string database) => engine switch
{
    "sqlite" => $"Data Source={basis}/{database}.db;Pooling=False",
    "sqlserver" => "db:" + database,
    _ => $"{basis};Database={database};Pooling=false",
};

static string Resolve(string address) => address.StartsWith("db:")
    ? $"{Environment.GetEnvironmentVariable("B2_ADDRESS")};Database={address[3..]};Pooling=false"
    : address;

static DbConnection Open(string engine, string address)
{
#if SQLSERVER
    DbConnection c = new Microsoft.Data.SqlClient.SqlConnection(Resolve(address));
#else
    DbConnection c = engine == "sqlite" ? new Microsoft.Data.Sqlite.SqliteConnection(address) : new Npgsql.NpgsqlConnection(address);
#endif
    c.Open();
    return c;
}

static async Task Sql(string engine, string address, string text)
{
    using var connection = Open(engine, address);
    using var command = connection.CreateCommand();
    command.CommandText = text;
    await command.ExecuteNonQueryAsync();
}

static async Task<List<object[]>> Rows(DbConnection connection, string text)
{
    using var command = connection.CreateCommand();
    command.CommandText = text;
    using var reader = await command.ExecuteReaderAsync();
    var rows = new List<object[]>();
    while (await reader.ReadAsync())
    {
        var row = new object[reader.FieldCount];
        reader.GetValues(row);
        rows.Add(row);
    }
    return rows;
}

static string[] Kinds(string engine) =>
    engine == "sqlite" ? ["Shop", "Conduit", "Todo", "Order"] : ["Shop", "Conduit", "Todo", "Order", "Catalog"];

// Every table of every context with its columns and key, from EF's model.
static List<(string Table, string[] Columns, string[] Key)> Tables(string engine)
{
    var list = new List<(string, string[], string[])>();
    foreach (var kind in Kinds(engine))
    {
        var (context, _) = Make(kind, "sqlite", "Data Source=:memory:");
        using (context)
            foreach (var type in context.Model.GetEntityTypes().OrderBy(x => x.GetTableName(), StringComparer.Ordinal))
                list.Add((type.GetTableName()!, type.GetProperties().Select(p => p.GetColumnName()).ToArray(),
                    type.FindPrimaryKey()!.Properties.Select(p => p.GetColumnName()).ToArray()));
    }
    return list;
}

// What the case wrote (by triggers, in order, with the columns of each update), then all rows.
static async Task<string> Stored(string engine, string address)
{
    using var connection = Open(engine, address);
    var text = new StringBuilder("writes:\n");
    // SQL Server has no write log (see Triggers): only the rows left are compared there.
    if (engine != "sqlserver")
        foreach (var row in await Rows(connection, "SELECT \"Line\" FROM \"WriteLog\" ORDER BY \"Id\"")) text.Append($"  {row[0]}\n");
    text.Append("rows:\n");
    foreach (var t in Tables(engine))
    {
        var columns = string.Join(", ", t.Columns.Select(x => $"\"{x}\""));
        var order = string.Join(", ", t.Key.Select(x => $"\"{x}\""));
        foreach (var row in await Rows(connection, $"SELECT {columns} FROM \"{t.Table}\" ORDER BY {order}"))
            text.Append($"  {t.Table}|{string.Join("|", row.Select(Value))}\n");
    }
    return text.ToString();
}

static async Task Triggers(string engine, string address)
{
    var id = engine == "sqlite" ? "INTEGER PRIMARY KEY AUTOINCREMENT" : "SERIAL PRIMARY KEY";
    await Sql(engine, address, $"CREATE TABLE \"WriteLog\" (\"Id\" {id}, \"Line\" TEXT NOT NULL)");
    var n = 0;
    foreach (var t in Tables(engine))
    {
        var events = new List<(string Label, string When, string Row)> { ("insert", "INSERT", "NEW"), ("delete", "DELETE", "OLD") };
        events.AddRange(t.Columns.Select(c => ($"update[{c}]", $"UPDATE OF \"{c}\"", "OLD")));
        foreach (var e in events)
        {
            var name = $"w{n++:0000}";
            var key = string.Join(" || ',' || ", t.Key.Select(k => $"{e.Row}.\"{k}\""));
            var insert = $"INSERT INTO \"WriteLog\" (\"Line\") VALUES ('{e.Label} {t.Table} ' || {key});";
            await Sql(engine, address, engine == "sqlite"
                ? $"CREATE TRIGGER {name} AFTER {e.When} ON \"{t.Table}\" BEGIN {insert} END"
                : $"CREATE FUNCTION {name}() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN {insert} RETURN NULL; END $f$; " +
                  $"CREATE TRIGGER {name} AFTER {e.When} ON \"{t.Table}\" FOR EACH ROW EXECUTE FUNCTION {name}()");
        }
    }
}

// The one seed, made by EF; the triggers come after it.
static async Task Seed(string engine, string basis, string database = "seed")
{
    var address = Address(engine, basis, database);
    if (engine == "sqlite") File.Delete($"{basis}/seed.db");
    else if (engine == "sqlserver")
        await Sql(engine, "db:master", $"IF DB_ID('{database}') IS NOT NULL BEGIN ALTER DATABASE [{database}] SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE [{database}] END");
    else await Sql(engine, Address(engine, basis, "postgres"), "DROP DATABASE IF EXISTS seed WITH (FORCE)");
    var first = true;
    foreach (var kind in Kinds(engine))
    {
        var (context, _) = Make(kind, engine, address);
        using (context)
        {
            if (first) context.Database.EnsureCreated();
            else ((IRelationalDatabaseCreator)context.GetService<IDatabaseCreator>()).CreateTables();
            first = false;
            var at = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc);
            // One save per row, so the generated ids follow this order.
            async Task Add(object row) { context.Add(row); await context.SaveChangesAsync(); }
            if (context is ShopContext)
            {
                foreach (var name in new[] { "ann", "bob", "cat" }) await Add(new Author { Email = name + "@x", Name = name, Nick = name == "bob" ? "b" : null });
                foreach (var tag in new[] { "a", "b", "c" }) await Add(new Tag { TagId = tag });
                await Add(new Article { Slug = "one", Title = "One", AuthorId = 1 });
                await Add(new Article { Slug = "two", Title = "Two", AuthorId = 2 });
                await Add(new ArticleTag { ArticleId = 1, TagId = "a" });
                await Add(new ArticleTag { ArticleId = 1, TagId = "b" });
                await Add(new ArticleTag { ArticleId = 2, TagId = "b" });
                await Add(new Comment { Body = "c1", ArticleId = 1, AuthorId = 2 });
                await Add(new Comment { Body = "c2", ArticleId = 1, AuthorId = 3 });
                await Add(new Folder { Name = "f1" });
                await Add(new Folder { Name = "f2" });
                await Add(new Entry { Name = "e1", FolderId = 1 });
                await Add(new Entry { Name = "e2", FolderId = 1 });
                await Add(new Ticket { Title = "t", Priority = 1, Version = 1 });
                await Add(new Sample { Text = "one", Note = "n", Count = 1, Amount = 1.5m, At = at });
                await Add(new Sample { Text = "two", Count = 2, Amount = 2m, At = at });
                await Add(new Gadget { Name = "old", Status = "used", Qty = 2, Made = at });
            }
            if (context is ConduitContext) await Add(new Person { Username = "ann", Email = "ann@x", Phone = "1" });
            if (context is TodoContext)
            {
                // No interceptor values for the seed: they would be today's.
                await Add(new TodoItem { Title = "seeded" });
                var then = engine == "sqlserver" ? "2001-01-01T00:00:00" : "2001-01-01 00:00:00+00";
                var update = $"UPDATE \"TodoItems\" SET \"Created\" = '{then}', \"CreatedBy\" = 'seed', \"LastModified\" = '{then}', \"LastModifiedBy\" = 'seed'";
                await context.Database.ExecuteSqlRawAsync(update);
            }
        }
    }
    if (engine != "sqlserver") await Triggers(engine, address);
}

static async Task<string> Copy(string engine, string basis, string database)
{
    if (engine == "sqlite") File.Copy($"{basis}/seed.db", $"{basis}/{database}.db", true);
    else if (engine == "sqlserver") await Seed(engine, basis, database);
    else
    {
        await Sql(engine, Address(engine, basis, "postgres"), $"DROP DATABASE IF EXISTS {database}");
        await Sql(engine, Address(engine, basis, "postgres"), $"CREATE DATABASE {database} TEMPLATE seed");
    }
    return Address(engine, basis, database);
}
