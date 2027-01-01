// Row 2966. ../cases.tsv: name, fault, steps "op,slug,commentId,person" (space between steps).
// Create ops ("comnew", "artnew") name a payload of ../payloads.json instead of a slug;
// "name@x" puts x for {n} in its texts. RW_CASES names another case file.
//   left    <engine> <base> <out>          row counts of the race database
//   run     <engine> <base> <out>          EF side, one fresh copy of the seed per case
//   prepare <engine> <base> <list>         a copy per case (and "race") for the converted side
//   report  <engine> <base> <said> <out>   converted side: what it said, plus what is stored
//   race    <engine> <base> <races> <out> [tx]  EF side: two requests at once, outcomes counted;
//                                           tx = in the transaction RealWorld's behaviour opens
using System.Data.Common;
using System.Globalization;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Microsoft.EntityFrameworkCore;

CultureInfo.DefaultThreadCurrentCulture = CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
var (mode, engine, basis) = (args[0], args[1], args[2]);
var here = Environment.GetEnvironmentVariable("B2W_HERE")!;
var cases = File.ReadAllLines(Path.Combine(here, Environment.GetEnvironmentVariable("RW_CASES") ?? "cases.tsv")).Where(x => x.Length > 0 && x[0] != '#')
    // These faults need a trigger that acts before the write, or one that skips it, and SQL Server
    // refuses a write with OUTPUT (EF's and the converted one) on a table with any trigger.
    .Where(x => engine != "sqlserver" || x.Split('\t')[1] is not ("update_zero" or "tagdel_zero" or "slug_taken_up" or "slug_taken"))
    .Select((x, i) => (Name: x.Split('\t')[0], Fault: x.Split('\t')[1], Steps: x.Split('\t')[2].Split(' '), Database: $"c{i:000}")).ToList();
var inTransaction = args.Length > 5 && args[5] == "tx";
var web = new JsonSerializerOptions(JsonSerializerDefaults.Web);
var payloads = JsonSerializer.Deserialize<Dictionary<string, Payload>>(File.ReadAllText(Path.Combine(here, "payloads.json")), web)!;
var raw = JsonDocument.Parse(File.ReadAllText(Path.Combine(here, "payloads.json"))).RootElement;
var clock = DateTime.UtcNow;

if (mode == "run")
{
    await Seed("seed");
    var o = new StringBuilder();
    foreach (var c in cases)
    {
        var address = await Copy(c.Database);
        await Fault(address, c.Fault);
        o.Append($"## {c.Name}\n");
        foreach (var step in c.Steps) o.Append(Dates(await Step(address, step)));
        o.Append(Dates(await Stored(address)));
    }
    File.WriteAllText(args[3], o.ToString());
}
else if (mode == "prepare")
{
    await Seed("seed");
    var list = new StringBuilder();
    foreach (var c in cases)
    {
        var address = await Copy(c.Database);
        await Fault(address, c.Fault);
        list.Append($"{c.Name}\t{address}\t{string.Join(' ', c.Steps)}\n");
    }
    File.WriteAllText(args[3], list.ToString());
}
else if (mode == "report")
{
    var o = new StringBuilder();
    foreach (var c in cases)
    {
        o.Append($"## {c.Name}\n");
        foreach (var line in File.ReadAllLines(Path.Combine(args[3], c.Name)))
            o.Append(Dates(line.StartsWith("return: {") ? "return: " + Canon(JsonNode.Parse(line[8..])) : line)).Append('\n');
        o.Append(Dates(await Stored(Address(c.Database))));
    }
    File.WriteAllText(args[4], o.ToString());
}
else if (mode == "left")
{
    var o = new StringBuilder();
    foreach (var table in new[] { "FollowedPeople", "ArticleFavorites", "Comments", "Articles", "Tags", "ArticleTags" })
        o.Append($"{table} {await Count(Address("race"), $"SELECT count(*) FROM \"{table}\"")}\n");
    // Half-saved: an article of a tagged race request with no tag; a new tag with no article.
    o.Append($"tagged race articles without a tag {await Count(Address("race"), "SELECT count(*) FROM \"Articles\" a WHERE (a.\"Title\" LIKE 'Left %' OR a.\"Title\" LIKE 'Right %') AND NOT EXISTS (SELECT 1 FROM \"ArticleTags\" t WHERE t.\"ArticleId\" = a.\"ArticleId\")")}\n");
    o.Append($"race tags without an article {await Count(Address("race"), "SELECT count(*) FROM \"Tags\" g WHERE g.\"TagId\" LIKE 'tag-%' AND NOT EXISTS (SELECT 1 FROM \"ArticleTags\" t WHERE t.\"TagId\" = g.\"TagId\")")}\n");
    File.WriteAllText(args[3], o.ToString());
}
else if (mode == "race")
{
    await Seed("race");
    var address = Address("race");
    var o = new StringBuilder();
    var n = 0;
    foreach (var line in File.ReadAllLines(args[3]).Where(x => x.Length > 0))
    {
        var f = line.Split('\t');
        var rounds = int.Parse(f[1]);
        var tally = new SortedDictionary<string, int>(StringComparer.Ordinal);
        for (var i = 0; i < rounds; i++, n++)
        {
            var pair = f[2].Split(' ').Select(s => s.Replace("{a}", $"k{n}").Replace("{c}", $"{n + 1001}")).ToArray();
            var run = pair.Select(s => Task.Run(() => Step(address, s))).ToArray();
            var said = await Task.WhenAll(run).WaitAsync(TimeSpan.FromSeconds(30));
            var key = string.Join(" | ", said.Select(Short).Order(StringComparer.Ordinal));
            tally[key] = tally.GetValueOrDefault(key) + 1;
        }
        foreach (var t in tally) o.Append($"{f[0]}\t{t.Value}\t{t.Key}\n");
        o.Append($"{f[0]}\tfavourites left\t{await Count(address, $"SELECT count(*) FROM \"ArticleFavorites\" WHERE \"ArticleId\" > {1000 + n - rounds} AND \"ArticleId\" <= {1000 + n} AND \"PersonId\" <> 3")}\n");
    }
    File.WriteAllText(args[4], o.ToString());
}

// A date written during this run cannot be compared by value. It becomes <now> when it is
// within the run (UTC), keeping the separator and the Z; more than 7 decimals stays visible.
// In an answer a new updatedAt must be 0 to 1 s after its createdAt.
string Dates(string text)
{
    DateTime At(Match m) => DateTime.Parse(m.Groups[1].Value + " " + m.Groups[2].Value + m.Groups[3].Value, CultureInfo.InvariantCulture);
    const string date = @"(\d{4}-\d\d-\d\d)([T ])(\d\d:\d\d:\d\d(?:\.\d+)?)(Z?)";
    DateTime Value(string v) => DateTime.Parse(v.TrimEnd('Z'), CultureInfo.InvariantCulture);
    var made = Regex.Matches(text, "\"createdAt\":\"([^\"]+)\",");
    foreach (var m in made.Reverse())
    {
        var up = Regex.Match(text[m.Index..], "\"updatedAt\":\"([^\"]+)\"");
        if (up.Success && Value(m.Groups[1].Value) > clock.AddHours(-2) && (Value(up.Groups[1].Value) - Value(m.Groups[1].Value)) is var d && (d < TimeSpan.Zero || d > TimeSpan.FromSeconds(1)))
            text = text.Insert(text.IndexOf('\n', m.Index) is var end && end < 0 ? text.Length : end, " <dates out of order>");
    }
    return Regex.Replace(text, date, m =>
    {
        var at = Value(m.Groups[1].Value + " " + m.Groups[3].Value);
        if (at < clock.AddHours(-2) || at > DateTime.UtcNow.AddMinutes(5)) return m.Value;
        var digits = m.Groups[3].Value.Length - 9;
        return $"<now{m.Groups[2].Value}{m.Groups[4].Value}{(digits > 7 ? $",digits={digits}" : "")}>";
    });
}
static string Short(string said)
{
    var error = said.Split('\n').First(x => x.StartsWith("error: "))[7..];
    return error == "none" ? "ok" : error;
}
async Task<long> Count(string address, string sql)
{
    using var c = Open(address);
    using var q = c.CreateCommand();
    q.CommandText = sql;
    return Convert.ToInt64(await q.ExecuteScalarAsync());
}
Db Context(string address)
{
    var b = new DbContextOptionsBuilder<Db>();
    if (engine == "sqlite") b.UseSqlite(address); else if (engine == "sqlserver") b.UseSqlServer(address); else b.UseNpgsql(address);
    return new Db(b.Options);
}
async Task<string> Step(string address, string step)
{
    var p = step.Split(',');
    using var db = Context(address);
    try
    {
        using var tx = inTransaction
            ? await db.Database.BeginTransactionAsync(engine == "sqlite" ? System.Data.IsolationLevel.Serializable : System.Data.IsolationLevel.ReadCommitted)
            : null;
        int? me = int.Parse(p[3]) is var person && person > 0 ? person : null;
        var value = p[0] switch
        {
            "comnew" => await db.CommentCreate(Named(p[1]), me),
            "artnew" => await db.ArticleCreate(Named(p[1]), me),
            "artget" => await db.ArticleGet(p[1], me),
            "artedit" => await db.ArticleEdit(p[1].Split(':')[0], Edited(p[1].Split(':')[1]), me),
            _ => await db.Handle(p[0], p[1], int.Parse(p[2]), int.Parse(p[3])),
        };
        if (tx != null) await tx.CommitAsync();
        var said = value is string s ? s : Canon(JsonSerializer.SerializeToNode(value, value!.GetType(), web));
        return $"return: {said}\nerror: none\n";
    }
    catch (RestException e) { return $"return: -\nerror: RestException {(int)e.Code} {e.Said}\n"; }
    catch (Exception e) { return $"return: -\nerror: {e.GetType().Name}\n"; }
}
// The "article" object of an edit request, as sent: a missing tagList is not an empty one.
JsonElement Edited(string name)
{
    var at = name.Split('@');
    var n = at.Length > 1 ? at[1] : "";
    return JsonDocument.Parse(raw.GetProperty(at[0]).GetProperty("article").GetRawText().Replace("{n}", n)).RootElement;
}
Payload Named(string name)
{
    var at = name.Split('@');
    var p = payloads[at[0]];
    var n = at.Length > 1 ? at[1] : "";
    string? Fill(string? v) => v?.Replace("{n}", n).Replace("{long}", string.Concat(Enumerable.Repeat("abcdefghij", 10000)));
    return new Payload(Fill(p.Slug), Fill(p.Title), Fill(p.Description), Fill(p.Body), p.Tags?.Select(x => Fill(x)!).ToArray());
}
// Key order is not part of the answer.
static string Canon(JsonNode? n) => n switch
{
    JsonObject o => "{" + string.Join(",", o.OrderBy(x => x.Key, StringComparer.Ordinal).Select(x => $"\"{x.Key}\":{Canon(x.Value)}")) + "}",
    JsonArray a => "[" + string.Join(",", a.Select(Canon)) + "]",
    null => "null",
    _ => n.ToJsonString(new JsonSerializerOptions { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping }),
};
string Address(string database) =>
    // The race database is pooled, as an app is: thousands of new connections in a row are
    // dropped by Docker's port forwarder.
    engine == "sqlite" ? $"Data Source={basis}/{database}.db;Pooling=False" : $"{basis};Database={database};Pooling={database == "race"}";
DbConnection Open(string address)
{
    DbConnection c = engine == "sqlite" ? new Microsoft.Data.Sqlite.SqliteConnection(address)
        : engine == "sqlserver" ? new Microsoft.Data.SqlClient.SqlConnection(address) : new Npgsql.NpgsqlConnection(address);
    c.Open();
    return c;
}
async Task Sql(string address, string text)
{
    using var c = Open(address);
    using var q = c.CreateCommand();
    q.CommandText = text;
    await q.ExecuteNonQueryAsync();
}
async Task Trigger(string address, string name, string when, string table, string body, bool raise)
{
    if (engine == "sqlite")
        await Sql(address, $"CREATE TRIGGER {name} {when} ON \"{table}\" BEGIN {(raise ? "SELECT RAISE(ABORT, 'planted');" : body)} END");
    else
        await Sql(address, $"CREATE FUNCTION {name}() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN {(raise ? "RAISE EXCEPTION 'planted';" : body + " RETURN NULL;")} END $f$; " +
            $"CREATE TRIGGER {name} {when} ON \"{table}\" FOR EACH ROW EXECUTE FUNCTION {name}()");
}
// SQL Server, without triggers: a check no new or changed row passes, and for a delete a table
// that holds the key of every row.
async Task SqlServerFault(string address, string fault)
{
    var check = fault switch
    {
        "tag_zfail" => ("Tags", "[TagId] <> N'zfail'"),
        "article_update" or "article_insert" => ("Articles", "1 = 0"),
        "tag_insert" => ("Tags", "1 = 0"),
        "fav_insert" => ("ArticleFavorites", "1 = 0"),
        "follow_insert" => ("FollowedPeople", "1 = 0"),
        "comment_insert" => ("Comments", "1 = 0"),
        "articletag_insert" => ("ArticleTags", "1 = 0"),
        _ => ((string, string)?)null,
    };
    if (check is var (table, test))
    {
        await Sql(address, $"ALTER TABLE [{table}] WITH NOCHECK ADD CONSTRAINT zz_fault CHECK ({test})");
        return;
    }
    var (parent, key) = fault switch
    {
        "comments_delete" => ("Comments", "[CommentId]"),
        "tags_delete" => ("ArticleTags", "[ArticleId], [TagId]"),
        "fav_delete" => ("ArticleFavorites", "[ArticleId], [PersonId]"),
        "follow_delete" => ("FollowedPeople", "[ObserverId], [TargetId]"),
        _ => throw new Exception($"no fault {fault}"),
    };
    await Sql(address, $"SELECT {key} INTO zz_fault FROM [{parent}] UNION ALL SELECT {key} FROM [{parent}] WHERE 1 = 0");
    await Sql(address, $"ALTER TABLE zz_fault ADD CONSTRAINT zz_fault_fk FOREIGN KEY ({key}) REFERENCES [{parent}] ({key})");
}
async Task Fault(string address, string fault)
{
    if (engine == "sqlserver")
    {
        if (fault != "none") await SqlServerFault(address, fault);
        return;
    }
    // Faults of the create handlers that are not a plain "raise after a write".
    if (fault == "tag_zfail")
    {
        if (engine == "sqlite") await Sql(address, "CREATE TRIGGER zz_fault AFTER INSERT ON \"Tags\" WHEN NEW.\"TagId\" = 'zfail' BEGIN SELECT RAISE(ABORT, 'planted'); END");
        else await Sql(address, "CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN IF NEW.\"TagId\" = 'zfail' THEN RAISE EXCEPTION 'planted'; END IF; RETURN NULL; END $f$; " +
            "CREATE TRIGGER zz_fault AFTER INSERT ON \"Tags\" FOR EACH ROW EXECUTE FUNCTION zz_fault()");
        return;
    }
    // The row is gone when the statement arrives: it changes nothing and raises nothing.
    if (fault is "update_zero" or "tagdel_zero")
    {
        var (before, on) = fault == "update_zero" ? ("BEFORE UPDATE", "Articles") : ("BEFORE DELETE", "ArticleTags");
        if (engine == "sqlite") await Sql(address, $"CREATE TRIGGER zz_fault {before} ON \"{on}\" BEGIN SELECT RAISE(IGNORE); END");
        else await Sql(address, "CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN RETURN NULL; END $f$; " +
            $"CREATE TRIGGER zz_fault {before} ON \"{on}\" FOR EACH ROW EXECUTE FUNCTION zz_fault()");
        return;
    }
    // Somebody else takes the new slug between the check and the update.
    if (fault == "slug_taken_up")
    {
        const string rival = "INSERT INTO \"Articles\" (\"Slug\", \"CreatedAt\", \"UpdatedAt\") VALUES (NEW.\"Slug\", '2001-01-01', '2001-01-01');";
        if (engine == "sqlite") await Sql(address, $"CREATE TRIGGER zz_fault BEFORE UPDATE ON \"Articles\" WHEN NEW.\"Slug\" IS NOT OLD.\"Slug\" BEGIN {rival} END");
        else await Sql(address, $"CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN IF NEW.\"Slug\" IS DISTINCT FROM OLD.\"Slug\" THEN {rival} END IF; RETURN NEW; END $f$; " +
            "CREATE TRIGGER zz_fault BEFORE UPDATE ON \"Articles\" FOR EACH ROW EXECUTE FUNCTION zz_fault()");
        return;
    }
    // Somebody else takes the slug between the check and the insert: a real unique error.
    if (fault == "slug_taken")
    {
        const string rival = "INSERT INTO \"Articles\" (\"Slug\", \"CreatedAt\", \"UpdatedAt\") VALUES (NEW.\"Slug\", '2001-01-01', '2001-01-01');";
        if (engine == "sqlite") await Sql(address, $"CREATE TRIGGER zz_fault BEFORE INSERT ON \"Articles\" BEGIN {rival} END");
        else await Sql(address, $"CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN IF pg_trigger_depth() = 1 THEN {rival} END IF; RETURN NEW; END $f$; " +
            "CREATE TRIGGER zz_fault BEFORE INSERT ON \"Articles\" FOR EACH ROW EXECUTE FUNCTION zz_fault()");
        return;
    }
    var (when, table) = fault switch
    {
        "none" => ("", ""),
        "article_update" => ("AFTER UPDATE", "Articles"),
        "tag_insert" => ("AFTER INSERT", "Tags"),
        "comments_delete" => ("AFTER DELETE", "Comments"),
        "tags_delete" => ("AFTER DELETE", "ArticleTags"),
        "fav_insert" => ("AFTER INSERT", "ArticleFavorites"),
        "fav_delete" => ("AFTER DELETE", "ArticleFavorites"),
        "follow_insert" => ("AFTER INSERT", "FollowedPeople"),
        "follow_delete" => ("AFTER DELETE", "FollowedPeople"),
        "comment_insert" => ("AFTER INSERT", "Comments"),
        "article_insert" => ("AFTER INSERT", "Articles"),
        "articletag_insert" => ("AFTER INSERT", "ArticleTags"),
        _ => throw new Exception($"no fault {fault}"),
    };
    // "zz": fires after the write log, so a write that stays would be seen.
    if (table != "") await Trigger(address, "zz_fault", when, table, "", true);
}
async Task Seed(string database)
{
    var address = Address(database);
    if (engine == "sqlite") File.Delete($"{basis}/{database}.db");
    else if (engine == "sqlserver") await Drop(database);
    else await Sql(Address("postgres"), $"DROP DATABASE IF EXISTS {database} WITH (FORCE)");
    using (var db = Context(address))
    {
        db.Database.EnsureCreated();
        var at = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc);
        async Task<T> Add<T>(T row) where T : class
        {
            var entry = db.Add(row);
            // SQL Server takes a key for an identity column only when told to.
            var given = engine == "sqlserver" && entry.Metadata.FindPrimaryKey()!.Properties is [{ ValueGenerated: Microsoft.EntityFrameworkCore.Metadata.ValueGenerated.OnAdd } id]
                && entry.Property(id.Name) is { CurrentValue: > 0, IsTemporary: false };
            if (!given)
            {
                await db.SaveChangesAsync();
                return row;
            }
            await db.Database.OpenConnectionAsync();
            var named = entry.Metadata.GetTableName();
#pragma warning disable EF1002
            await db.Database.ExecuteSqlRawAsync($"SET IDENTITY_INSERT [{named}] ON");
            await db.SaveChangesAsync();
            await db.Database.ExecuteSqlRawAsync($"SET IDENTITY_INSERT [{named}] OFF");
#pragma warning restore EF1002
            await db.Database.CloseConnectionAsync();
            return row;
        }
        var ann = await Add(new Person { Username = "ann", Email = "ann@x", Bio = "a bio", Image = "http://x/a.png" });
        await Add(new Person { Username = "bob", Email = "bob@x" });
        await Add(new Person { Username = "cat", Email = "cat@x", Bio = "" });
        await Add(new Tag { TagId = "a" });
        await Add(new Tag { TagId = "b" });
        Article New(string slug, string? body) => new() { Slug = slug, Title = slug.ToUpper(), Description = "d \"q\" <é>", Body = body, Author = ann, CreatedAt = at, UpdatedAt = at.AddHours(1) };
        await Add(New("one", "body"));
        await Add(New("two", null));
        await Add(New("three", "b3"));
        await Add(New("locked", "l"));
        await Add(new ArticleTag { ArticleId = 1, TagId = "a" });
        await Add(new ArticleTag { ArticleId = 1, TagId = "b" });
        await Add(new ArticleTag { ArticleId = 4, TagId = "a" });
        await Add(new ArticleFavorite { ArticleId = 1, PersonId = 2 });
        await Add(new ArticleFavorite { ArticleId = 1, PersonId = 3 });
        await Add(new FollowedPeople { ObserverId = 2, TargetId = 1 });
        await Add(new FollowedPeople { ObserverId = 3, TargetId = 2 });
        await Add(new Comment { Body = "c1", ArticleId = 1, AuthorId = 2, CreatedAt = at, UpdatedAt = at });
        await Add(new Comment { Body = "c2", ArticleId = 1, AuthorId = 1, CreatedAt = at, UpdatedAt = at });
        await Add(new Comment { Body = "c3", ArticleId = 4, AuthorId = 2, CreatedAt = at, UpdatedAt = at });
        if (database == "race")
            for (var i = 0; i < 400; i++)
            {
                var id = 1001 + i;
                await Add(new Article { ArticleId = id, Slug = $"k{i}", Title = "k", Author = ann, CreatedAt = at, UpdatedAt = at });
                await Add(new ArticleTag { ArticleId = id, TagId = "a" });
                await Add(new ArticleFavorite { ArticleId = id, PersonId = 3 });
                var followed = await Add(new Person { PersonId = 1001 + i, Username = $"k{i}", Email = $"k{i}@x" });
                await Add(new FollowedPeople { ObserverId = 3, TargetId = followed.PersonId });
                await Add(new Comment { CommentId = 1001 + i, Body = "k", ArticleId = id, AuthorId = 2, CreatedAt = at, UpdatedAt = at });
            }
    }
    if (database == "race") return;
    if (engine == "sqlserver")
    {
        // No write log by trigger: the writes are read from the database's own log, after this mark.
        // Every case database is a copy of this one.
        await Sql(address, "CREATE TABLE zz_mark (lsn nvarchar(46) NOT NULL)");
        await Sql(address, "INSERT INTO zz_mark SELECT ISNULL(MAX([Current LSN]), N'') FROM fn_dblog(NULL, NULL)");
        await Sql(Address("master"), "BACKUP DATABASE seed TO DISK = N'/var/opt/mssql/data/seed.bak' WITH INIT, FORMAT");
        return;
    }
    // The write log, after the seed.
    var key = engine == "sqlite" ? "INTEGER PRIMARY KEY AUTOINCREMENT" : "SERIAL PRIMARY KEY";
    await Sql(address, $"CREATE TABLE \"WriteLog\" (\"Id\" {key}, \"Line\" TEXT NOT NULL)");
    var n = 0;
    foreach (var (table, columns, keys) in Tables())
        foreach (var (label, when, row) in new[] { ("insert", "INSERT", "NEW"), ("update", "UPDATE", "OLD"), ("delete", "DELETE", "OLD") })
        {
            var ids = string.Join(" || ',' || ", keys.Select(k => $"{row}.\"{k}\""));
            await Trigger(address, $"w{n++:00}", $"AFTER {when}", table, $"INSERT INTO \"WriteLog\" (\"Line\") VALUES ('{label} {table} ' || {ids});", false);
        }
    // Which article columns a statement sets, changed or not: only EF's may be written.
    foreach (var column in Tables().Single(x => x.Table == "Articles").Columns)
        await Trigger(address, $"x{n++:00}", $"AFTER UPDATE OF \"{column}\"", "Articles", $"INSERT INTO \"WriteLog\" (\"Line\") VALUES ('set Articles.{column}');", false);
}
async Task<string> Copy(string database)
{
    if (engine == "sqlite") File.Copy($"{basis}/seed.db", $"{basis}/{database}.db", true);
    else if (engine == "sqlserver")
    {
        await Drop(database);
        await Sql(Address("master"), $"RESTORE DATABASE {database} FROM DISK = N'/var/opt/mssql/data/seed.bak' WITH " +
            $"MOVE N'seed' TO N'/var/opt/mssql/data/{database}.mdf', MOVE N'seed_log' TO N'/var/opt/mssql/data/{database}.ldf'");
    }
    else
    {
        await Sql(Address("postgres"), $"DROP DATABASE IF EXISTS {database}");
        await Sql(Address("postgres"), $"CREATE DATABASE {database} TEMPLATE seed");
    }
    return Address(database);
}
async Task Drop(string database)
{
    // A pooled connection to a dropped database is dead, and the next use of it fails.
    Microsoft.Data.SqlClient.SqlConnection.ClearAllPools();
    await Sql(Address("master"),
        $"IF DB_ID(N'{database}') IS NOT NULL BEGIN ALTER DATABASE {database} SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE {database} END");
}
List<(string Table, string[] Columns, string[] Key)> Tables()
{
    using var db = Context(Address("seed"));
    return db.Model.GetEntityTypes().OrderBy(x => x.GetTableName(), StringComparer.Ordinal)
        .Select(t => (t.GetTableName()!, t.GetProperties().Select(p => p.GetColumnName()).ToArray(),
            t.FindPrimaryKey()!.Properties.Select(p => p.GetColumnName()).ToArray())).ToList();
}
async Task<string> Stored(string address)
{
    using var c = Open(address);
    var text = new StringBuilder();
    async Task Rows(string prefix, string sql)
    {
        using var q = c.CreateCommand();
        q.CommandText = sql;
        using var r = await q.ExecuteReaderAsync();
        while (await r.ReadAsync())
        {
            var v = new object[r.FieldCount];
            r.GetValues(v);
            text.Append(prefix).Append(string.Join("|", v.Select(x => x switch
            {
                DBNull => "<null>",
                byte[] b => Convert.ToHexString(b),
                DateTime d => d.ToString("yyyy-MM-dd HH:mm:ss.ffffff"),
                _ => Convert.ToString(x, CultureInfo.InvariantCulture),
            }))).Append('\n');
        }
    }
    // SQL Server: one line per row written, in the order of the database's log, rolled back ones too.
    await Rows("write ", engine != "sqlserver" ? "SELECT \"Line\" FROM \"WriteLog\" ORDER BY \"Id\"" :
        "SELECT CASE l.Operation WHEN 'LOP_INSERT_ROWS' THEN 'insert ' WHEN 'LOP_DELETE_ROWS' THEN 'delete ' ELSE 'update ' END + t.name " +
        "FROM fn_dblog(NULL, NULL) l JOIN sys.tables t ON 1 = 1 JOIN sys.indexes i ON i.object_id = t.object_id AND i.type = 1 " +
        "WHERE l.AllocUnitName = N'dbo.' + t.name + N'.' + i.name AND t.name <> 'zz_mark' AND t.name <> 'zz_fault' " +
        "AND l.Operation IN ('LOP_INSERT_ROWS', 'LOP_DELETE_ROWS', 'LOP_MODIFY_ROW', 'LOP_MODIFY_COLUMNS') " +
        "AND l.[Current LSN] > (SELECT lsn FROM zz_mark) " +
        // As a trigger's log: nothing of a transaction that was rolled back.
        "AND l.[Transaction ID] NOT IN (SELECT [Transaction ID] FROM fn_dblog(NULL, NULL) WHERE Operation = 'LOP_ABORT_XACT') " +
        "ORDER BY l.[Current LSN]");
    foreach (var (table, columns, keys) in Tables())
        await Rows($"row {table}|", $"SELECT {string.Join(", ", columns.Select(x => $"\"{x}\""))} FROM \"{table}\" ORDER BY {string.Join(", ", keys.Select(x => $"\"{x}\""))}");
    return text.ToString();
}
