// Row 2966. `prepare` seeds one database per case with the case's own seed; `tables`
// prints each database as ../../judge does (its Harness.Tables, by reflection).
//   dotnet judge.dll prepare|tables <engine> <base> <dir> <names file>
using System.Globalization;
using System.Reflection;
using System.Text;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;
using Npgsql;

public static class Dump
{
    public static void Main(string[] args)
    {
        CultureInfo.DefaultThreadCurrentCulture = CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        var (mode, engine, basis, dir) = (args[0], args[1], args[2], args[3]);
        var cases = Cases.All().ToDictionary(c => c.Name);
        var tables = typeof(Harness).GetMethod("Tables", BindingFlags.NonPublic | BindingFlags.Static)!;
        var n = 0;
        foreach (var name in File.ReadAllLines(args[4]))
        {
            var address = engine == "sqlite"
                ? new SqliteConnectionStringBuilder { DataSource = Path.Combine(basis, $"c{n}.db"), Pooling = false }.ToString()
                : new NpgsqlConnectionStringBuilder(basis) { Database = $"c{n}", Pooling = false }.ToString();
            n++;
            var builder = new DbContextOptionsBuilder<Db>();
            using var db = new Db((engine == "sqlite" ? builder.UseSqlite(address) : builder.UseNpgsql(address)).Options);
            if (mode == "prepare")
            {
                db.Database.EnsureDeleted();
                db.Database.EnsureCreated();
                cases[name].Seed?.Invoke(db);
                db.SaveChanges();
                File.WriteAllText(Path.Combine(dir, name + ".address"), address);
            }
            else
            {
                var o = new StringBuilder();
                tables.Invoke(null, [db, o]);
                File.WriteAllText(Path.Combine(dir, name + ".tables"), o.ToString());
            }
        }
    }
}
