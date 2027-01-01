using System.Data.Common;
using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using Microsoft.Data.SqlClient;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.ChangeTracking;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Microsoft.EntityFrameworkCore.Infrastructure;
using Microsoft.EntityFrameworkCore.Storage;
using Npgsql;

public record Case(string Name, string What, Action<Db> Seed, Action<Run> Act);

// What the database is asked to do, in order. "command" lines mark one round trip.
public class Recorder : DbCommandInterceptor, IDbTransactionInterceptor
{
    public StringBuilder Out;
    public bool On;
    public List<object> Quiet;   // parameter values in send order, instead of the statement text
    int command, statement;
    public void Reset(StringBuilder o) { Out = o; command = statement = 0; On = false; }

    void Command(DbCommand c)
    {
        if (Quiet != null) Quiet.AddRange(c.Parameters.Cast<DbParameter>().Select(x => x.Value));
        if (!On) return;
        var parts = c.CommandText.Replace("\r", "").Split(';').Select(s => s.Trim()).Where(s => s.Length > 0).ToList();
        Out.AppendLine($"  command {++command} ({parts.Count} statement{(parts.Count == 1 ? "" : "s")})");
        foreach (var p in parts)
        {
            var used = c.Parameters.Cast<DbParameter>()
                .Where(x => Regex.IsMatch(p, Regex.Escape(x.ParameterName) + @"(?!\d)"))
                .Select(x => $"{x.ParameterName}={Text(x.Value)}");
            Out.AppendLine($"    s{++statement}: {Regex.Replace(p, @"\s*\n\s*", " ")}  [{string.Join(", ", used)}]");
        }
    }
    void Line(string s) { if (On) Out.AppendLine("  " + s); }

    public override InterceptionResult<DbDataReader> ReaderExecuting(DbCommand c, CommandEventData d, InterceptionResult<DbDataReader> r) { Command(c); return r; }
    public override InterceptionResult<int> NonQueryExecuting(DbCommand c, CommandEventData d, InterceptionResult<int> r) { Command(c); return r; }
    public override InterceptionResult<object> ScalarExecuting(DbCommand c, CommandEventData d, InterceptionResult<object> r) { Command(c); return r; }
    public DbTransaction TransactionStarted(DbConnection c, TransactionEndEventData d, DbTransaction t) { Line("BEGIN"); return t; }
    public void TransactionCommitted(DbTransaction t, TransactionEndEventData d) => Line("COMMIT");
    public void TransactionRolledBack(DbTransaction t, TransactionEndEventData d) => Line("ROLLBACK");
    public void CreatedSavepoint(DbTransaction t, TransactionEventData d) => Line("SAVEPOINT");
    public void RolledBackToSavepoint(DbTransaction t, TransactionEventData d) => Line("ROLLBACK TO SAVEPOINT");
    public void ReleasedSavepoint(DbTransaction t, TransactionEventData d) => Line("RELEASE SAVEPOINT");

    public static string Text(object v) => v switch
    {
        null or DBNull => "null",
        string s => "'" + s + "'",
        IFormattable f => f.ToString(null, CultureInfo.InvariantCulture),
        _ => v.ToString()
    };
}

public class Run(Db db, StringBuilder o, Recorder rec, Func<Db> fresh)
{
    public Db Db => db;
    public void Note(string s) => o.AppendLine("  note: " + s);

    // Another writer, not recorded: what "someone else" does before the save.
    public void Other(Action<Db> change)
    {
        var on = rec.On; rec.On = false;
        using (var other = fresh()) { change(other); other.SaveChanges(); }
        rec.On = on;
        Note("someone else changed the database here (not recorded)");
    }

    // For rows whose keys differ from run to run: the values sent, in order, and nothing printed.
    public List<object> SaveQuiet()
    {
        var sent = rec.Quiet = [];
        o.AppendLine(" SaveChanges (statements not listed)");
        o.AppendLine($"  returned {db.SaveChanges()}");
        rec.Quiet = null;
        return sent;
    }

    // One SaveChanges: the statements, the returned number or the error, then the tracker.
    public void Save(string label = "SaveChanges")
    {
        o.AppendLine($" {label}");
        rec.On = true;
        try { var n = db.SaveChanges(); rec.On = false; o.AppendLine($"  returned {n}"); }
        catch (Exception e)
        {
            rec.On = false;
            o.AppendLine($"  threw {e.GetType().Name}: {Message(e)}");
            if (e is DbUpdateException u && u.Entries.Count > 0)
                o.AppendLine("  exception entries: " + string.Join(", ", u.Entries.Select(x => $"{Name(x)} {x.State}").Order(StringComparer.Ordinal)));
        }
        Tracker("tracker after");
    }

    static string Message(Exception e)
    {
        var inner = e; while (inner.InnerException != null) inner = inner.InnerException;
        var line = inner.Message.Split('\n')[0].Trim();
        var at = line.IndexOf(" See https://", StringComparison.Ordinal);
        return at < 0 ? line : line[..at];
    }

    static string Name(EntityEntry e)
    {
        var key = e.Metadata.FindPrimaryKey().Properties.Select(p => e.Property(p.Name))
            .Select(p => p.IsTemporary ? "temp" : Recorder.Text(p.CurrentValue));
        return $"{e.Metadata.ShortName().Replace("Dictionary<string, object>", "join")}{{{string.Join(",", key)}}}";
    }

    public void Tracker(string label)
    {
        var auto = db.ChangeTracker.AutoDetectChangesEnabled;
        db.ChangeTracker.AutoDetectChangesEnabled = false;   // print what the tracker holds, detect nothing
        var lines = new List<string>();
        foreach (var e in db.ChangeTracker.Entries())
        {
            var values = e.Properties.Select(p =>
            {
                var now = p.IsTemporary ? "temp" : Recorder.Text(p.CurrentValue);
                var was = e.State is EntityState.Added || Equals(p.OriginalValue, p.CurrentValue) ? "" : $" (original {Recorder.Text(p.OriginalValue)})";
                return $"{p.Metadata.Name}={now}{was}{(p.IsModified ? "*" : "")}";
            });
            lines.Add($"    {Name(e)} {e.State}: {string.Join(", ", values)}");
        }
        db.ChangeTracker.AutoDetectChangesEnabled = auto;
        o.AppendLine($"  {label}:" + (lines.Count == 0 ? " empty" : ""));
        foreach (var l in lines.Order(StringComparer.Ordinal)) o.AppendLine(l);
    }
}

public static class Harness
{
    public static int Main(string[] args)
    {
        CultureInfo.DefaultThreadCurrentCulture = CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        var (engine, basis, file) = (args[0], args[1], args[2]);
        var all = Cases.All().ToList();
        if (all.Select(c => c.Name).Distinct().Count() != all.Count) throw new Exception("two cases share a name");
        var whole = new StringBuilder();
        var rec = new Recorder();
        foreach (var c in all)
        {
            var address = engine == "sqlite"
                ? new SqliteConnectionStringBuilder { DataSource = Path.Combine(basis, "c.db"), Pooling = false }.ToString()
                : engine == "sqlserver"
                // The server's address holds a password: it comes by the environment.
                ? new SqlConnectionStringBuilder(Environment.GetEnvironmentVariable("B2_ADDRESS")) { InitialCatalog = "b2wo", Pooling = false }.ToString()
                : new NpgsqlConnectionStringBuilder(basis) { Database = "b2wo", Pooling = false, IncludeErrorDetail = false }.ToString();
            var builder = new DbContextOptionsBuilder<Db>().AddInterceptors(rec).EnableSensitiveDataLogging(false);
            var options = (engine == "sqlite" ? builder.UseSqlite(address)
                : engine == "sqlserver" ? builder.UseSqlServer(address) : builder.UseNpgsql(address)).Options;
            Db Fresh() => new(options);
            var o = new StringBuilder();
            rec.Reset(o);
            o.AppendLine($"## {c.Name}").AppendLine($"# {c.What}");
            // A seed SQL Server refuses is that case's answer, not the end of the run.
            try
            {
                using (var db = Fresh()) { db.Database.EnsureDeleted(); Create(db, engine); c.Seed?.Invoke(db); db.SaveChanges(); }
                using (var db = Fresh()) c.Act(new Run(db, o, rec, Fresh));
            }
            catch (Exception e) { rec.On = false; o.AppendLine($"  threw outside SaveChanges {e.GetType().Name}: {e.Message.Split('\n')[0].Split(" See https://")[0]}"); }
            o.AppendLine(" tables");
            // A schema the server refused has no tables to print.
            try { using var db = Fresh(); Tables(db, o); }
            catch (Exception e) when (engine == "sqlserver") { o.AppendLine($"  unreadable {e.Message.Split('\n')[0]}"); }
            whole.Append(Guids(o.ToString())).AppendLine();
        }
        File.WriteAllText(file, whole.ToString().Replace("\r", ""));
        Console.WriteLine($"{engine}: {all.Count} cases");
        return 0;
    }

    // SQL Server refuses a second cascade path to a table (error 1785). Only the
    // database's ON DELETE of the key it names is left out; EF's model is unchanged.
    static readonly HashSet<string> Uncascaded = [];
    static void Create(Db db, string engine)
    {
        if (engine != "sqlserver") { db.Database.EnsureCreated(); return; }
        var creator = db.GetService<IRelationalDatabaseCreator>();
        while (true)
        {
            creator.Create();
            var script = db.Database.GenerateCreateScript();
            foreach (var key in Uncascaded)
                script = Regex.Replace(script, $@"(CONSTRAINT \[{key}\] FOREIGN KEY[^\n]*?) ON DELETE (CASCADE|SET NULL)", "$1");
            try
            {
                foreach (var batch in Regex.Split(script, @"^GO\r?$", RegexOptions.Multiline))
                    if (batch.Trim().Length > 0) db.Database.ExecuteSqlRaw(batch.Replace("{", "{{").Replace("}", "}}"));
                return;
            }
            catch (SqlException e) when (e.Number == 1785 && Regex.Match(e.Message, "constraint '([^']+)'") is { Success: true } m && Uncascaded.Add(m.Groups[1].Value))
            {
                creator.Delete();
            }
        }
    }

    // Every non-empty table, rows sorted here (ordinal) so that collation plays no part.
    static void Tables(Db db, StringBuilder o)
    {
        var connection = db.Database.GetDbConnection();
        db.Database.OpenConnection();
        var names = db.GetService<ISqlGenerationHelper>();
        foreach (var (table, schema) in db.Model.GetEntityTypes().Select(t => (t.GetTableName(), t.GetSchema())).OrderBy(t => t.Item1, StringComparer.Ordinal))
        {
            using var command = connection.CreateCommand();
            command.CommandText = $"SELECT * FROM {names.DelimitIdentifier(table, schema)}";
            using var r = command.ExecuteReader();
            var rows = new List<object[]>();
            while (r.Read()) { var v = new object[r.FieldCount]; r.GetValues(v); rows.Add(v); }
            if (rows.Count == 0) continue;
            var columns = Enumerable.Range(0, r.FieldCount).Select(r.GetName);
            var text = rows.Select(v => "(" + string.Join(", ", v.Select(Cell)) + ")").OrderBy(Loose, Comparer<string>.Create(Natural));
            o.AppendLine($"  {table}({string.Join(", ", columns)}): {string.Join(" ", text)}");
        }
    }
    // Rows that differ only by a made GUID are ordered by their other columns.
    static string Loose(string row) => Regex.Replace(row, "[0-9a-f]{8}-(?!0000-0000-0000-)[0-9a-f-]{27}", "~");
    // Both providers print a GUID the same way.
    static string Cell(object v) => v is string s && Guid.TryParse(s, out var g) ? g.ToString() : Recorder.Text(v);
    static int Natural(string a, string b)
    {
        string Pad(string s) => Regex.Replace(s, @"\d+", m => m.Value.PadLeft(10, '0'));
        return string.CompareOrdinal(Pad(a), Pad(b));
    }

    // GUIDs made by EF differ from run to run: number them by first appearance.
    // GUIDs written in a case (their middle is all zeros) stay.
    static string Guids(string text)
    {
        var seen = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        return Regex.Replace(text, "[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}", m =>
        {
            var v = m.Value.ToLowerInvariant();
            if (v[8..24] == "-0000-0000-0000-") return v;
            if (!seen.TryGetValue(v, out var name)) seen[v] = name = $"<guid{seen.Count + 1}>";
            return name;
        });
    }
}
