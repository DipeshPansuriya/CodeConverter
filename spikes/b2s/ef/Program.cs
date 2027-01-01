// The judge of spike B2s. Commands: seed | run | dump | sqltext, then the engine: sqlite | postgres | sqlserver.
// Addresses come from the environment only (B2S_SQLITE, B2S_PG_ADO, B2S_MSSQL_ADO) and are never printed.
using System.Data;
using System.Data.Common;
using System.Globalization;
using B2s;
using Microsoft.Data.SqlClient;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Npgsql;

CultureInfo.DefaultThreadCurrentCulture = CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
var mode = args[0];
var engine = args[1];
var sql = new List<string>();
var current = "seed";

string Env(string name) => Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"{name} is not set");

Ctx New(params IInterceptor[] extra)
{
    var o = new DbContextOptionsBuilder<Ctx>();
    switch (engine)
    {
        case "sqlite": o.UseSqlite($"Data Source={Env("B2S_SQLITE")}"); break;
        case "postgres": o.UseNpgsql(Env("B2S_PG_ADO")); break;
        case "sqlserver":
            o.UseSqlServer(mode == "sqltext" ? "Server=unused;Database=unused;Integrated Security=false" : Env("B2S_MSSQL_ADO"));
            break;
        default: throw new ArgumentException(engine);
    }
    o.AddInterceptors(extra.Length > 0 ? extra : [new Recorder(t => sql.Add($"-- {current}\n{t}"))]);
    return new Ctx(o.Options);
}

var t0 = new DateTime(2026, 1, 2, 3, 4, 5, DateTimeKind.Utc).AddTicks(1234560);
DateTime Utc(int minutes) => t0.AddMinutes(minutes);
DateTime Local0(int minutes) => DateTime.SpecifyKind(t0.AddMinutes(minutes), DateTimeKind.Unspecified);
// PostgreSQL "timestamp with time zone" takes offset zero only.
DateTimeOffset Zoned(int minutes) => engine == "postgres"
    ? new DateTimeOffset(Utc(minutes), TimeSpan.Zero)
    : new DateTimeOffset(Local0(minutes), TimeSpan.FromMinutes(330));
// PostgreSQL keeps microseconds; t0 has no digit below that, so the three engines get equal input.

async Task Seed()
{
    await using var db = New();
    await db.Database.EnsureDeletedAsync();
    await db.Database.EnsureCreatedAsync();
    Person P(string u, string? bio) => new() { Username = u, Email = u + "@example.invalid", Bio = bio, Hash = [1, 2, 255], Salt = [] };
    var alice = P("alice", null);
    var bob = P("Bob", "x");
    var carol = P("carol", "नमस्ते दुनिया 日本語 😀");
    var dave = P("dave_%", "");
    foreach (var p in new[] { alice, bob, carol, dave }) { db.Persons.Add(p); await db.SaveChangesAsync(); }
    var rust = new Tag { TagId = "rust" };
    var dotnet = new Tag { TagId = "dotnet" };
    var hindi = new Tag { TagId = "हिन्दी" };
    db.Tags.AddRange(rust, dotnet, hindi);
    await db.SaveChangesAsync();
    for (var i = 1; i <= 5; i++)
    {
        var a = new Article
        {
            Slug = $"post-{i}", Title = i == 2 ? "शीर्षक two" : $"Title {i}", Description = i == 3 ? null : $"d{i}",
            Body = i == 1 ? new string('L', 100_000) : $"body {i}",
            Author = i % 2 == 0 ? bob : alice,
            CreatedAt = Utc(i == 4 ? 3 : i), UpdatedAt = Utc(i == 4 ? 3 : i), // 3 and 4 tie on CreatedAt
        };
        db.Articles.Add(a);
        await db.SaveChangesAsync();
        db.ArticleTags.Add(new ArticleTag { Article = a, Tag = i % 2 == 0 ? dotnet : rust });
        if (i == 1) db.ArticleTags.Add(new ArticleTag { Article = a, Tag = hindi });
        if (i <= 3) db.ArticleFavorites.Add(new ArticleFavorite { Article = a, Person = carol });
        if (i == 1) db.ArticleFavorites.Add(new ArticleFavorite { Article = a, Person = bob });
        await db.SaveChangesAsync();
    }
    foreach (var (art, who, body) in new[] { (1, carol, "first"), (1, bob, "दूसरा"), (1, alice, "third"), (2, alice, "other") })
    {
        db.Comments.Add(new Comment { ArticleId = art, Author = who, Body = body, CreatedAt = Utc(10), UpdatedAt = Utc(10) });
        await db.SaveChangesAsync();
    }
    db.FollowedPeople.Add(new FollowedPeople { Observer = carol, Target = alice });
    await db.SaveChangesAsync();
    var amounts = new[] { 0.10m, 2.00m, 10.50m, 9999999999999.99m };
    for (var i = 0; i < amounts.Length; i++)
    {
        db.Samples.Add(new Sample
        {
            Code = $"S{i}", Amount = amounts[i], Extra = i == 1 ? null : -amounts[i],
            Legacy = Local0(i), Precise = Utc(i), Zoned = Zoned(i),
            Ref = new Guid($"0a1b2c3d-4e5f-6789-abcd-ef000000000{i}"), Active = i % 2 == 0, Kind = (Kind)(i % 3),
            LongText = new string('x', 5000) + "末", Title = "Ünïcode Ω 中文 🚀", Note = i == 0 ? null : "n" + i,
        });
        await db.SaveChangesAsync();
    }
}

async Task Run(Action<string> output)
{
    void Line(string s) => output($"{current}|{s}");

    current = "q01 lookup by key";
    await using (var db = New())
    {
        var a = await db.Articles.AsNoTracking().FirstOrDefaultAsync(x => x.Slug == "post-2");
        Line(F.Article(a!));
        Line("missing " + ((await db.Persons.FindAsync(999)) is null));
        foreach (var id in new[] { 1, 2, 4 })
        {
            var key = id;
            Line(F.Sample(await db.Samples.AsNoTracking().FirstAsync(x => x.SampleId == key)));
        }
    }

    current = "q02 list filter order page";
    await using (var db = New())
    {
        foreach (var (tag, author, fav, offset, limit) in new (string?, string?, string?, int, int)[]
                 { (null, null, null, 1, 3), ("rust", null, null, 0, 20), (null, "alice", "carol", 0, 1), (null, "ALICE", null, 0, 20) })
        {
            var q = Queries.Filtered(db, tag, author, fav);
            Line($"count {await q.CountAsync()}");
            foreach (var s in await Queries.Page(db, q, 3, offset, limit).ToListAsync())
                Line($"{s.Slug};{s.Title};{s.Description ?? "NULL"};{F.D(s.CreatedAt)};tags={string.Join(",", s.TagList.Order(StringComparer.Ordinal))};favs={s.FavoritesCount};fav={s.Favorited};by={s.Username};follow={s.IsFollowed}");
        }
        var min = 2.00m;
        try
        {
            foreach (var s in await db.Samples.AsNoTracking().Where(x => x.Amount > min).OrderByDescending(x => x.Amount).ToListAsync())
                Line($"amount {s.Code} {s.Amount}");
        }
        catch (Exception e) { Line("decimal filter and order not possible: " + e.GetType().Name); }
    }

    current = "q03 two level include";
    await using (var db = New())
    {
        var a = await Queries.WithComments(db).FirstOrDefaultAsync(x => x.Slug == "post-1");
        foreach (var c in a!.Comments) Line($"comment {c.CommentId};{c.Body};{F.D(c.CreatedAt)};{c.Author!.Username};{c.Author.Bio ?? "NULL"}");
        var all = await Queries.AllData(db).FirstOrDefaultAsync(x => x.Slug == "post-1");
        Line($"author {all!.Author!.Username};favorites {string.Join(",", all.ArticleFavorites.Select(x => x.PersonId))};tags {string.Join(",", all.ArticleTags.Select(x => x.TagId))};body {all.Body!.Length}");
    }

    current = "q04 count";
    await using (var db = New())
    {
        int? me = 3;
        Line($"feed {await Queries.Feed(db, me).CountAsync()}");
        Line($"all {await db.Articles.CountAsync()}");
        Line($"exists {await db.Articles.AnyAsync(x => x.Slug == "post-1")} {await db.Articles.AnyAsync(x => x.Slug == "nope")}");
    }

    current = "q05 insert returning id";
    await using (var db = New())
    {
        var s = new Sample
        {
            Code = "NEW", Amount = 1.005m, Extra = 1234.5m, Legacy = Local0(20), Precise = Utc(21), Zoned = Zoned(22),
            Ref = new Guid("ffeeddcc-bbaa-9988-7766-554433221100"), Active = true, Kind = Kind.Black,
            LongText = new string('é', 20_000), Title = "Здравствуйте, مرحبا", Note = null,
        };
        db.Samples.Add(s);
        await db.SaveChangesAsync();
        Line($"sample id {s.SampleId}");
        await using (var fresh = New()) Line("read back " + F.Sample(await fresh.Samples.AsNoTracking().FirstAsync(x => x.SampleId == s.SampleId)));
        var author = await db.Persons.FirstAsync(x => x.PersonId == 1);
        var tag = await db.Tags.FindAsync("rust");
        var fresh2 = new Tag { TagId = "नया" };
        var a = new Article { Slug = "post-new", Title = "New", Description = "n", Body = "b", Author = author, CreatedAt = Utc(30), UpdatedAt = Utc(30) };
        db.Articles.Add(a);
        db.Tags.Add(fresh2);
        db.ArticleTags.AddRange(new ArticleTag { Article = a, Tag = tag }, new ArticleTag { Article = a, Tag = fresh2 });
        await db.SaveChangesAsync();
        Line($"article id {a.ArticleId}");
    }

    current = "q06 update changed columns";
    await using (var db = New())
    {
        var p = await db.Persons.FirstAsync(x => x.PersonId == 2);
        await using (var other = New())
        {
            var o = await other.Persons.FirstAsync(x => x.PersonId == 2);
            o.Image = "changed-elsewhere";
            await other.SaveChangesAsync();
        }
        p.Bio = "edited";
        p.Username = p.Username;
        Line($"rows {await db.SaveChangesAsync()}");
        Line($"rows with no change {await db.SaveChangesAsync()}");
        var s = await db.Samples.FirstAsync(x => x.SampleId == 3);
        s.Amount = 77.70m;
        s.Note = null;
        s.Active = !s.Active;
        Line($"rows {await db.SaveChangesAsync()}");
    }

    current = "q07 delete with children";
    await using (var db = New())
    {
        var a = await db.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "post-1");
        db.Articles.Remove(a!);
        Line($"rows {await db.SaveChangesAsync()}");
        Line($"left comments {await db.Comments.CountAsync()} tags {await db.ArticleTags.CountAsync()} favorites {await db.ArticleFavorites.CountAsync()}");
    }

    current = "q08 transaction rollback";
    await using (var db = New())
    {
        await using (var tx = await db.Database.BeginTransactionAsync(IsolationLevel.Serializable))
        {
            db.Persons.Add(new Person { Username = "rolled", Email = "rolled@example.invalid" });
            await db.SaveChangesAsync();
            Line($"inside {await db.Persons.CountAsync()}");
            await tx.RollbackAsync();
        }
        db.ChangeTracker.Clear();
        Line($"after rollback {await db.Persons.CountAsync()}");
        await using (var tx = await db.Database.BeginTransactionAsync())
        {
            var a = await db.Articles.Include(x => x.Comments).FirstAsync(x => x.Slug == "post-2");
            a.Comments.Add(new Comment { AuthorId = 1, Body = "kept", CreatedAt = Utc(40), UpdatedAt = Utc(40) });
            await db.SaveChangesAsync();
            await tx.CommitAsync();
        }
        db.ChangeTracker.Clear();
        Line($"after commit {await db.Comments.CountAsync()}");
        // two writes in one SaveChanges: the second fails, the first must not stay
        db.Tags.Add(new Tag { TagId = "half" });
        db.Persons.Add(new Person { Username = "alice", Email = "other@example.invalid" });
        try { await db.SaveChangesAsync(); Line("saved"); }
        catch (DbUpdateException e) { Line(F.Error(e)); }
        await using var fresh = New();
        Line($"half tag stayed {await fresh.Tags.AnyAsync(x => x.TagId == "half")}");
    }

    current = "q09 unique violation";
    async Task Try(string label, Action<Ctx> change)
    {
        await using var db = New();
        change(db);
        try { await db.SaveChangesAsync(); Line(label + " saved"); }
        catch (DbUpdateException e) { Line(label + " " + F.Error(e)); }
    }
    await Try("username", db => db.Persons.Add(new Person { Username = "carol", Email = "z1@example.invalid" }));
    await Try("email", db => db.Persons.Add(new Person { Username = "zed", Email = "carol@example.invalid" }));
    await Try("slug", db => db.Articles.Add(new Article { Slug = "post-2", CreatedAt = Utc(1), UpdatedAt = Utc(1), Author = null }));
    await Try("composite key", db => db.ArticleFavorites.Add(new ArticleFavorite { ArticleId = 2, PersonId = 3 }));
    await Try("foreign key", db => db.ArticleFavorites.Add(new ArticleFavorite { ArticleId = 9999, PersonId = 3 }));
    await Try("not null", db => db.Comments.Add(new Comment { ArticleId = 2, AuthorId = 9999, CreatedAt = Utc(1), UpdatedAt = Utc(1) }));

    current = "q10 null and case";
    await using (var db = New())
    {
        async Task Names(string label, IQueryable<Person> q) =>
            Line($"{label}: {string.Join(",", await q.Select(x => x.Username).ToListAsync())}");
        var people = db.Persons.AsNoTracking();
        string? nothing = null;
        var lower = "bob";
        await Names("eq exact", people.Where(x => x.Username == "Bob").OrderBy(x => x.PersonId));
        await Names("eq other case", people.Where(x => x.Username == lower).OrderBy(x => x.PersonId));
        await Names("tolower", people.Where(x => x.Username!.ToLower() == lower).OrderBy(x => x.PersonId));
        await Names("bio null", people.Where(x => x.Bio == null).OrderBy(x => x.PersonId));
        await Names("bio equals null variable", people.Where(x => x.Bio == nothing).OrderBy(x => x.PersonId));
        await Names("bio not x", people.Where(x => x.Bio != "x").OrderBy(x => x.PersonId));
        await Names("contains case", people.Where(x => x.Username!.Contains("AR")).OrderBy(x => x.PersonId));
        var wild = "_%";
        await Names("contains wildcard", people.Where(x => x.Username!.Contains(wild)).OrderBy(x => x.PersonId));
        await Names("starts with", people.Where(x => x.Username!.StartsWith("B")).OrderBy(x => x.PersonId));
        await Names("non latin", people.Where(x => x.Bio!.Contains("दुनिया")).OrderBy(x => x.PersonId));
        var names = new[] { "alice", "Bob", "nobody" };
        await Names("in list", people.Where(x => names.Contains(x.Username!)).OrderBy(x => x.PersonId));
        await Names("order by bio", people.OrderBy(x => x.Bio).ThenBy(x => x.PersonId));
        await Names("order by name", people.OrderBy(x => x.Username));
        Line("tags " + string.Join(",", await db.Tags.AsNoTracking().OrderBy(x => x.TagId).Select(x => x.TagId).ToListAsync()));
    }
}

// Stored rows, read by one raw reader for every way of writing them.
async Task Dump(Action<string> output)
{
    var tables = new (string, string, string)[]
    {
        ("Persons", "PersonId,Username,Email,Bio,Image,Hash,Salt", "PersonId"),
        ("Articles", "ArticleId,Slug,Title,Description,Body,AuthorPersonId,CreatedAt,UpdatedAt", "ArticleId"),
        ("Comments", "CommentId,Body,AuthorId,ArticleId,CreatedAt,UpdatedAt", "CommentId"),
        ("Tags", "TagId", "TagId"),
        ("ArticleTags", "ArticleId,TagId", "ArticleId,TagId"),
        ("ArticleFavorites", "ArticleId,PersonId", "ArticleId,PersonId"),
        ("FollowedPeople", "ObserverId,TargetId", "ObserverId,TargetId"),
        ("Samples", "SampleId,Code,Amount,Extra,Legacy,Precise,Zoned,Ref,Active,Kind,LongText,Title,Note", "SampleId"),
    };
    await using var db = New();
    var con = db.Database.GetDbConnection();
    await con.OpenAsync();
    if (engine == "postgres")
    {
        await using var set = con.CreateCommand();
        set.CommandText = "SET TIME ZONE 'UTC'";
        await set.ExecuteNonQueryAsync();
    }
    foreach (var (table, columns, order) in tables)
    {
        string Q(string n) => engine == "sqlserver" ? $"[{n}]" : $"\"{n}\"";
        string Sel(string c) => engine switch
        {
            "sqlite" => $"quote({Q(c)})",
            "postgres" => $"{Q(c)}::text",
            _ => $"CONVERT(nvarchar(max), {Q(c)}, {(c is "Hash" or "Salt" ? 1 : 121)})",
        };
        await using var cmd = con.CreateCommand();
        cmd.CommandText = $"SELECT {string.Join(",", columns.Split(',').Select(Sel))} FROM {Q(table)} ORDER BY {string.Join(",", order.Split(',').Select(Q))}";
        await using var r = await cmd.ExecuteReaderAsync();
        while (await r.ReadAsync())
        {
            var cells = new List<string>();
            for (var i = 0; i < r.FieldCount; i++) cells.Add(r.IsDBNull(i) ? "NULL" : F.Short(r.GetString(i)));
            output($"{table}|{string.Join("|", cells)}");
        }
    }
}

// What the driver and EF do with DateTime kinds and offsets (not part of the ten; written down for the rules).
async Task Kinds(Action<string> output)
{
    await Seed();
    var i = 0;
    foreach (var (label, legacy, precise, zoned) in new (string, DateTimeKind, DateTimeKind, int)[]
    {
        ("Utc into Legacy column", DateTimeKind.Utc, DateTimeKind.Utc, 0),
        ("Local into Legacy column", DateTimeKind.Local, DateTimeKind.Utc, 0),
        ("Unspecified into Precise column", DateTimeKind.Unspecified, DateTimeKind.Unspecified, 0),
        ("Local into Precise column", DateTimeKind.Unspecified, DateTimeKind.Local, 0),
        ("offset +05:30", DateTimeKind.Unspecified, DateTimeKind.Utc, 330),
    })
    {
        await using var db = New();
        var s = new Sample
        {
            Code = $"K{i++}", Legacy = DateTime.SpecifyKind(t0, legacy), Precise = DateTime.SpecifyKind(t0, precise),
            Zoned = new DateTimeOffset(DateTime.SpecifyKind(t0, DateTimeKind.Unspecified), TimeSpan.FromMinutes(zoned)),
        };
        db.Samples.Add(s);
        try
        {
            await db.SaveChangesAsync();
            await using var fresh = New();
            var r = await fresh.Samples.AsNoTracking().FirstAsync(x => x.SampleId == s.SampleId);
            output($"{label}: saved; Legacy {F.D(r.Legacy)}; Precise {F.D(r.Precise)}; Zoned {F.O(r.Zoned)}");
        }
        catch (Exception e) { output($"{label}: refused: {(e.InnerException ?? e).GetType().Name}: {(e.InnerException ?? e).Message}"); }
    }
    output($"time zone of the machine: {TimeZoneInfo.Local.Id}; instant written {F.D(t0)}");
    await using var order = New();
    try { output("order by DateTimeOffset: " + string.Join(",", await order.Samples.OrderBy(x => x.Zoned).Select(x => x.Code).ToListAsync())); }
    catch (Exception e) { output("order by DateTimeOffset refused: " + e.GetType().Name); }
    try { output("sum of decimal: " + await order.Samples.Where(x => x.Code != "S3").SumAsync(x => x.Amount)); }
    catch (Exception e) { output("sum of decimal refused: " + e.GetType().Name); }
}

// SQL Server without a server: the connection and every command are intercepted, the text is recorded.
async Task SqlText()
{
    var fake = new Offline(t => sql.Add($"-- {current}\n{t}"));
    Ctx F_() => New(fake, fake.Connections, fake.Transactions);
    async Task Do(string name, Func<Ctx, Task> what)
    {
        current = name;
        await using var db = F_();
        try { await what(db); } catch (Exception) { /* the fake reader has no real rows; the text is already recorded */ }
    }
    await Do("q01 lookup by key", db => db.Articles.AsNoTracking().FirstOrDefaultAsync(x => x.Slug == "post-2"));
    await Do("q02 count", db => Queries.Filtered(db, "rust", "alice", "carol").CountAsync());
    await Do("q02 page", db => Queries.Page(db, Queries.Filtered(db, "rust", "alice", "carol"), 3, 1, 3).ToListAsync());
    var min = 2.00m;
    await Do("q02 decimal filter", db => db.Samples.Where(x => x.Amount > min).OrderByDescending(x => x.Amount).ToListAsync());
    await Do("q03 include", db => Queries.WithComments(db).FirstOrDefaultAsync(x => x.Slug == "post-1"));
    await Do("q03 all data", db => Queries.AllData(db).FirstOrDefaultAsync(x => x.Slug == "post-1"));
    await Do("q04 feed count", db => Queries.Feed(db, 3).CountAsync());
    await Do("q04 exists", db => db.Articles.AnyAsync(x => x.Slug == "post-1"));
    await Do("q05 insert", db =>
    {
        db.Samples.Add(new Sample { Code = "NEW", Amount = 1.005m, Legacy = Local0(1), Precise = Utc(1), Zoned = Zoned(1) });
        return db.SaveChangesAsync();
    });
    await Do("q05 insert with children", db =>
    {
        var a = new Article { Slug = "post-new", Author = null, CreatedAt = Utc(1), UpdatedAt = Utc(1) };
        var t = new Tag { TagId = "t" };
        db.Add(a);
        db.ArticleTags.Add(new ArticleTag { Article = a, Tag = t });
        return db.SaveChangesAsync();
    });
    await Do("q06 update changed columns", db =>
    {
        var p = new Person { PersonId = 2, Username = "Bob" };
        db.Attach(p);
        p.Bio = "edited";
        return db.SaveChangesAsync();
    });
    await Do("q07 delete", db =>
    {
        db.Remove(new Article { ArticleId = 1 });
        return db.SaveChangesAsync();
    });
    await Do("q08 transaction", async db =>
    {
        await using var tx = await db.Database.BeginTransactionAsync(IsolationLevel.ReadCommitted);
        db.Persons.Add(new Person { Username = "rolled" });
        await db.SaveChangesAsync();
        await tx.RollbackAsync();
    });
    string? nothing = null;
    var names = new[] { "alice", "Bob", "nobody" };
    var wild = "_%";
    await Do("q10 eq", db => db.Persons.Where(x => x.Username == "Bob").ToListAsync());
    await Do("q10 tolower", db => db.Persons.Where(x => x.Username!.ToLower() == "bob").ToListAsync());
    await Do("q10 null variable", db => db.Persons.Where(x => x.Bio == nothing).ToListAsync());
    await Do("q10 not equal", db => db.Persons.Where(x => x.Bio != "x").ToListAsync());
    await Do("q10 contains", db => db.Persons.Where(x => x.Username!.Contains(wild)).ToListAsync());
    await Do("q10 starts with", db => db.Persons.Where(x => x.Username!.StartsWith("B")).ToListAsync());
    await Do("q10 in list", db => db.Persons.Where(x => names.Contains(x.Username!)).ToListAsync());
    await Do("q10 order", db => db.Persons.OrderBy(x => x.Bio).ToListAsync());
    await using var script = F_();
    File.WriteAllText(args.Length > 3 ? args[3] : "schema.sql", script.Database.GenerateCreateScript());
}

var lines = new List<string>();
switch (mode)
{
    case "seed": await Seed(); break;
    case "run": await Run(lines.Add); break;
    case "dump": await Dump(lines.Add); break;
    case "kinds": await Kinds(lines.Add); break;
    case "sqltext": await SqlText(); lines = sql; break;
    default: throw new ArgumentException(mode);
}
if (args.Length > 2) File.WriteAllLines(args[2], lines);
if (mode == "run" && args.Length > 3) File.WriteAllLines(args[3], sql);
