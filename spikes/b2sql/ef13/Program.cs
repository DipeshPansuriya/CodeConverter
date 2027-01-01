// Row 3024 (L13): what EF Core says when a trigger does `ROLLBACK; BEGIN TRAN`.
// The trigger is not named in the model; keys are given, so no OUTPUT is sent.
using Microsoft.EntityFrameworkCore;

var address = Environment.GetEnvironmentVariable("B2_ADDRESS") + ";Database=ef13";
using (var db = new Db(address))
{
    db.Database.EnsureDeleted();
    db.Database.EnsureCreated();
    db.Database.ExecuteSqlRaw("CREATE TRIGGER W_again ON W AFTER INSERT AS IF EXISTS (SELECT 1 FROM inserted WHERE V = 9) BEGIN ROLLBACK; BEGIN TRAN END");
}

void Case(string what, Action<Db> body)
{
    using var db = new Db(address);
    db.Database.ExecuteSqlRaw("DELETE FROM W; DELETE FROM P");
    var said = "ok";
    try { body(db); }
    catch (Exception e) { said = e.GetType().Name + ": " + (e.InnerException ?? e).GetType().Name; }
    using var after = new Db(address);
    Console.WriteLine($"{what}: {said}; rows left P={after.P.Count()} W={after.W.Count()}");
}

Case("transaction, two saves, commit", db =>
{
    using var tx = db.Database.BeginTransaction();
    db.P.Add(new P { Id = 1, V = 1 });
    db.SaveChanges();
    db.W.Add(new W { Id = 2, V = 9 });
    db.SaveChanges();
    Console.WriteLine("  both saves said ok");
    tx.Commit();
});

Case("transaction, a save after the trigger", db =>
{
    using var tx = db.Database.BeginTransaction();
    db.W.Add(new W { Id = 2, V = 9 });
    db.SaveChanges();
    db.P.Add(new P { Id = 3, V = 1 });
    db.SaveChanges();
    Console.WriteLine("  the later save said ok");
    tx.Commit();
});

Case("one save of two tables", db =>
{
    db.P.Add(new P { Id = 1, V = 1 });
    db.W.Add(new W { Id = 2, V = 9 });
    db.SaveChanges();
});

public class P { public int Id { get; set; } public int V { get; set; } }
public class W { public int Id { get; set; } public int V { get; set; } }

public class Db(string address) : DbContext
{
    public DbSet<P> P => Set<P>();
    public DbSet<W> W => Set<W>();
    protected override void OnConfiguring(DbContextOptionsBuilder o) => o.UseSqlServer(address);
    protected override void OnModelCreating(ModelBuilder m)
    {
        m.Entity<P>().ToTable("P").Property(x => x.Id).ValueGeneratedNever();
        m.Entity<W>().ToTable("W").Property(x => x.Id).ValueGeneratedNever();
    }
}
