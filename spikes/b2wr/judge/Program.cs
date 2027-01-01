// The judge for RealWorld-shaped writes (row 2920), after spikes/b2w. EF runs each case of ../cases.tsv on a fresh copy of one seed.
//   run     <engine> <base> <results> <sql>   EF side: results and statements
//   prepare <engine> <base> <list>            a fresh copy per case for the converted side
//   report  <engine> <base> <said> <results>  converted side: what it said, plus what is stored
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

var engine = args[1];
var basis = args[2];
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
    var capture = new Capture();
    var (context, run) = Make(c.Class, engine, address, capture);
    string said = "-", error = "none", cause = "";
    using (context)
    {
        try
        {
            var task = (Task)run.GetType().GetMethod(c.Name)!.Invoke(run, null)!;
            await task;
            // A "Twice" case is answered by its second request, with a context of its own.
            if (c.Name.EndsWith("Twice"))
            {
                var (second, again) = Make(c.Class, engine, address, capture);
                using (second)
                {
                    task = (Task)again.GetType().GetMethod(c.Name)!.Invoke(again, null)!;
                    await task;
                }
            }
            said = Show(task.GetType().GetProperty("Result")!.GetValue(task));
        }
        catch (RestException e) { error = $"RestException {(int)e.Code} {Errors(e)}"; }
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
    var b = new DbContextOptionsBuilder<ConduitContext>();
    b.AddInterceptors(extra);
    if (engine == "sqlite") b.UseSqlite(address); else b.UseNpgsql(address);
    var c = new ConduitContext(b.Options);
    return (c, new ConduitWrites(c));
}

static string Errors(RestException e) =>
    string.Join(",", ((Dictionary<string, string[]>)e.Errors!).Select(x => $"{x.Key}={string.Join(";", x.Value)}"));

// A date of today is made at run time (database default, audit): it is masked.
static string Mask(string text) => Regex.Replace(text, @"\d{4}-\d\d-\d\d[ T]\d\d:\d\d:\d\d(\.\d+)?(\+00(:00)?|Z)?", m =>
    Math.Abs((DateTime.Parse(m.Value[..10], CultureInfo.InvariantCulture) - DateTime.UtcNow.Date).TotalDays) <= 1 ? "<now>" : m.Value);

static string Value(object? v) => v switch
{
    null or DBNull => "<null>",
    string s => $"'{s}'",
    DateTime d => d.ToString("yyyy-MM-dd HH:mm:ss.ffffff", CultureInfo.InvariantCulture),
    _ => Convert.ToString(v, CultureInfo.InvariantCulture)!,
};

static string Show(object? v) => Value(v);

static string Address(string engine, string basis, string database) =>
    engine == "sqlite" ? $"Data Source={basis}/{database}.db;Pooling=False" : $"{basis};Database={database};Pooling=false";

static DbConnection Open(string engine, string address)
{
    DbConnection c = engine == "sqlite" ? new Microsoft.Data.Sqlite.SqliteConnection(address) : new Npgsql.NpgsqlConnection(address);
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

static string[] Kinds(string engine) => ["Conduit"];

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
    await Sql(engine, address, engine == "sqlite"
        ? "CREATE TRIGGER locked BEFORE DELETE ON \"Articles\" WHEN OLD.\"Slug\" = 'locked' BEGIN SELECT RAISE(ABORT, 'locked'); END"
        : "CREATE FUNCTION locked() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN IF OLD.\"Slug\" = 'locked' THEN RAISE EXCEPTION 'locked'; END IF; RETURN OLD; END $f$; " +
          "CREATE TRIGGER locked BEFORE DELETE ON \"Articles\" FOR EACH ROW EXECUTE FUNCTION locked()");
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

// The one seed, made by EF; the triggers come after it. The article "locked" cannot be deleted.
static async Task Seed(string engine, string basis)
{
    var address = Address(engine, basis, "seed");
    if (engine == "sqlite") File.Delete($"{basis}/seed.db");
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
            await Add(new Person { Username = "ann", Email = "ann@x", Phone = "1" });
            await Add(new Person { Username = "bob", Email = "bob@x", Phone = "2" });
            await Add(new Tag { TagId = "a" });
            var ann = await ((ConduitContext)context).Persons.FirstAsync(x => x.PersonId == 1);
            await Add(new Article { Slug = "one", Title = "One", Author = ann });
            await Add(new Article { Slug = "two", Title = "Two", Author = ann });
            await Add(new ArticleTag { ArticleId = 1, TagId = "a" });
            await Add(new ArticleFavorite { ArticleId = 1, PersonId = 2 });
            await Add(new FollowedPeople { ObserverId = 2, TargetId = 1 });
            await Add(new Comment { Body = "c1", ArticleId = 1, AuthorId = 2, CreatedAt = at });
            await Add(new Comment { Body = "c2", ArticleId = 1, AuthorId = 1, CreatedAt = at });
            await Add(new Article { Slug = "locked", Title = "Locked", Author = ann });
            await Add(new Comment { Body = "c3", ArticleId = 3, AuthorId = 2, CreatedAt = at });
            await Add(new ArticleTag { ArticleId = 3, TagId = "a" });
        }
    }
    await Triggers(engine, address);
}

static async Task<string> Copy(string engine, string basis, string database)
{
    if (engine == "sqlite") File.Copy($"{basis}/seed.db", $"{basis}/{database}.db", true);
    else
    {
        await Sql(engine, Address(engine, basis, "postgres"), $"DROP DATABASE IF EXISTS {database}");
        await Sql(engine, Address(engine, basis, "postgres"), $"CREATE DATABASE {database} TEMPLATE seed");
    }
    return Address(engine, basis, database);
}
