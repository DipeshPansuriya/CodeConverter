// The judge: EF Core makes and seeds a throwaway database, then runs the same C#.
using System.Globalization;
using Microsoft.EntityFrameworkCore;
using Microsoft.Extensions.Logging;
using Shop;

var engine = args[0];
var address = Explicit.Address(args[1]);
if (engine == "sqlserver-text")
{
    // No server: the text EF would send for the list queries.
    var server = new DbContextOptionsBuilder<ShopContext>().UseSqlServer("Server=.;Database=none").Options;
    using var c = new ShopContext(server);
    var (least, most, skip, take) = (0, 10, 2, 4);
    string? note = "a";
    Console.WriteLine(c.Items.Where(x => x.Note != note).OrderBy(x => x.Id).Select(x => x.Id).ToQueryString());
    Console.WriteLine(c.Items.Where(x => x.Stock > least && x.Stock <= most || x.Hidden).OrderByDescending(x => x.Stock).ThenBy(x => x.Id).Select(x => x.Id).ToQueryString());
    Console.WriteLine(c.Items.OrderBy(x => x.Name).ThenBy(x => x.Id).Skip(skip).Take(take).Select(x => x.Name).ToQueryString());
    Console.WriteLine(c.Items.OrderBy(x => x.Id).Skip(skip).Select(x => x.Id).ToQueryString());
    Console.WriteLine(c.Items.OrderBy(x => x.Id).ToQueryString());
    return;
}
var sql = new List<string>();
var options = new DbContextOptionsBuilder<ShopContext>();
if (engine == "sqlite") options.UseSqlite(address);
else if (engine == "postgres") options.UseNpgsql(address);
else
{
    Explicit.Entities = ["Writer", "Post", "Remark"];
    options.UseSqlServer(address).ReplaceService<Microsoft.EntityFrameworkCore.Infrastructure.IModelCustomizer, Explicit>();
}
options.LogTo(sql.Add, [DbLoggerCategory.Database.Command.Name], LogLevel.Information);

using (var db = new ShopContext(options.Options))
{
    db.Database.EnsureCreated();
    string[] names = ["apple", "Apple", "banana", "Éclair", "éclair", "zebra", "_x", "10", "9", "हिन्दी"];
    string?[] notes = ["a", null, "", "a", "B", null, "b", "it's", "a", null];
    for (var i = 0; i < names.Length; i++)
        db.Items.Add(new Item
        {
            Name = names[i],
            Note = notes[i],
            Stock = i % 4 * 5,
            Hidden = i % 3 == 0,
            Big = i % 2 == 0 ? 5_000_000_000L : -1,
            Created = new DateTime(2024, 1, 1, 0, 0, 0, DateTimeKind.Utc).AddTicks((9 - i) / 2 * 1234560L),
        });
    db.Items.Add(new Item { Name = "only", Stock = 99, Created = new DateTime(2023, 5, 6, 7, 8, 9, DateTimeKind.Utc) });
    // The server's collation ignores case: the two spellings are one key there.
    foreach (var l in new[] { "rust", "Rust", "dotnet", "हिन्दी", "a-b", "ab" }.Where(l => engine != "sqlserver" || l != "Rust")) db.Labels.Add(new Label { LabelId = l });
    var writers = new[] { "zoe", null, "amit" }.Select((n, i) => new Writer { WriterId = 30 - i * 10, Name = n, Secret = [1, (byte)i] }).ToList();
    db.Writers.AddRange(writers);
    foreach (var (n, code) in new[] { "0f8fad5b-d9cb-469f-a165-70867728950e", "7c9e6679-7425-40de-944b-e07fc1f90ae7", "00000000-0000-0000-0000-000000000000" }.Select((c, n) => (n, c)))
    {
        // SQL Server takes no value for an identity column: it gives 1, 2, 3
        // itself, saved one at a time.
        db.Codes.Add(new Code { Id = engine == "sqlserver" ? 0 : n + 1, Value = Guid.Parse(code) });
        if (engine == "sqlserver") db.SaveChanges();
    }
    db.SaveChanges();
    db.Posts.Add(new Post { PostId = 2, Slug = "two", Writer = writers[2] });
    db.Posts.Add(new Post { PostId = 1, Slug = "one", Writer = writers[0], Tags = [new PostTag { TagId = "z" }, new PostTag { TagId = "a" }] });
    db.Posts.Add(new Post { PostId = 3, Slug = "bare", Tags = [new PostTag { TagId = "m" }] });
    db.SaveChanges();
    // Ids against the order of insertion: the order of a child list is the database's.
    foreach (var (id, post, who) in new (int, int, int?)[] { (9, 1, 10), (4, 1, null), (7, 1, 10), (2, 2, 30), (5, 1, 30) })
    {
        db.Remarks.Add(new Remark { RemarkId = id, PostId = post, AuthorId = who, Body = id == 4 ? null : $"r{id}" });
        db.SaveChanges();
    }
}
sql.Clear();

static string One(Item? x) => x is null
    ? "<none>"
    : $"{x.Id}|{x.Name}|{x.Note ?? "<null>"}|{x.Stock}|{(x.Hidden ? 1 : 0)}|{x.Big}|{x.Created.ToString("yyyy-MM-dd HH:mm:ss.ffffff", CultureInfo.InvariantCulture)}";
static string Many<T>(IEnumerable<T> list) => string.Join(",", list.Select(x => x?.ToString() ?? "<null>"));

async Task Call(string label, Func<ReadsController, Task<string>> run)
{
    using var db = new ShopContext(options.Options);
    string result;
    try { result = await run(new ReadsController(db)); }
    catch (InvalidOperationException) { result = "InvalidOperationException"; }
    catch (Npgsql.PostgresException) { result = "DbError"; }
    Console.WriteLine($"{label}: {result}");
}

await Call("names", async c => Many(await c.Names()));
await Call("all", async c => string.Join(";", (await c.All()).Select(One)));
foreach (var n in new string?[] { "a", null, "", "B", "b", "it's" })
{
    await Call($"byNote {n ?? "<null>"}", async c => (await c.ByNote(n)).ToString());
    await Call($"notNote {n ?? "<null>"}", async c => Many(await c.NotNote(n)));
}
await Call("range", async c => Many(await c.Range(0, 10)));
foreach (var (s, t) in new[] { (0, 3), (2, 4), (9, 5), (20, 1), (0, 0) })
    await Call($"page {s} {t}", async c => Many(await c.Page(s, t)));
await Call("from", async c => Many(await c.From(7)));
foreach (var n in new[] { "apple", "APPLE", "éclair", "none" })
{
    await Call($"has {n}", async c => (await c.Has(n)) ? "true" : "false");
    await Call($"named {n}", async c => One(await c.Named(n)));
}
foreach (var s in new[] { 99, 5, 1234 })
{
    await Call($"withStock {s}", async c => One(await c.WithStock(s)));
    await Call($"only {s}", async c => One(await c.Only(s)));
}
await Call("byDate", async c => Many(await c.ByDate()));
await Call("shown", async c => (await c.Shown()).ToString());
await Call("labels", async c => Many(await c.Labels()));
await Call("byBig", async c => Many(await c.ByBig(5_000_000_000L)));
await Call("notes", async c => Many(await c.Notes()));
await Call("notesSorted", async c => Many(await c.NotesSorted()));
static string Who(Writer? w) => w is null ? "-" : $"{w.WriterId}:{w.Name ?? "<null>"}:{Convert.ToHexString(w.Secret)}";
static string Graph(Post? p) => p is null
    ? "<none>"
    : $"{p.PostId} {p.Slug} {Who(p.Writer)} [{string.Join(";", p.Remarks.Select(r => $"{r.RemarkId} {r.Body ?? "<null>"} {Who(r.Author)}"))}] [{string.Join(",", p.Tags.Select(t => t.TagId))}]";
foreach (var slug in new[] { "one", "two", "bare", "none" })
{
    await Call($"thread {slug}", async c => Graph(await c.Thread(slug)));
    await Call($"whole {slug}", async c => Graph(await c.Whole(slug)));
    await Call($"chained {slug}", async c => Graph(await c.Chained(slug)));
}
await Call("every", async c => string.Join(" / ", (await c.Every()).Select(Graph)));
foreach (var slug in new[] { "one", "two", "bare", "none" })
    await Call($"remarks {slug}", async c => string.Join(";", (await c.RemarksOf(slug)).Select(r => $"{r.RemarkId} {r.Body ?? "<null>"} {Who(r.Author)}")));
foreach (var (s, t) in new[] { (0, 1), (1, 5), (3, 1) })
    await Call($"paged {s} {t}", async c => string.Join(" / ", (await c.Paged(s, t)).Select(Graph)));
foreach (var (s, t) in new[] { (0, 2), (2, 5), (3, 1) })
    // EF orders the last included list by part of its key only: the database may
    // give the tags of one post in any order, so they are compared sorted.
    await Call($"chainedPaged {s} {t}", async c => string.Join(" / ", (await c.ChainedPaged(s, t)).Select(p => { p.Tags = p.Tags.OrderBy(x => x.TagId, StringComparer.Ordinal).ToList(); return Graph(p); })));
string[][] texts = [[], ["a"], ["a", "a", "b"], ["B"], [""], ["it's"], ["a\"b\\c"], ["A", "nothing"], ["a\0b"], Enumerable.Range(0, 30000).Select(i => $"n{i}").Append("a").ToArray()];
for (var i = 0; i < texts.Length; i++)
{
    await Call($"byNotes {i}", async c => Many(await c.ByNotes(texts[i])));
    await Call($"byNotesAsIs {i}", async c => Many(await c.ByNotesAsIs(texts[i])));
}
string[][] labels = [[], ["rust"], ["RUST"], ["Rust", "rust", "rust"], ["हिन्दी", "a-b"], ["ab\0"], ["ab "], Enumerable.Range(0, 30000).Select(i => $"n{i}").Append("dotnet").ToArray()];
for (var i = 0; i < labels.Length; i++)
    await Call($"byLabels {i}", async c => Many(await c.ByLabels(labels[i])));
int[][] ids = [[], [1], [3, 3, 1], [-1, 0, 2147483647], Enumerable.Range(0, 30000).ToArray()];
for (var i = 0; i < ids.Length; i++)
    await Call($"byIds {i}", async c => Many(await c.ByIds([.. ids[i]], 5)));
long[][] bigs = [[], [-1], [5_000_000_000L], [-1, 5_000_000_000L, -1]];
for (var i = 0; i < bigs.Length; i++)
    await Call($"byBigs {i}", async c => (await c.ByBigs(bigs[i])).ToString());
Guid[][] codes = [[], [Guid.Parse("0f8fad5b-d9cb-469f-a165-70867728950e")], [Guid.Empty, Guid.Parse("7C9E6679-7425-40DE-944B-E07FC1F90AE7"), Guid.Empty], [Guid.Parse("11111111-1111-1111-1111-111111111111")]];
for (var i = 0; i < codes.Length; i++)
    await Call($"byCodes {i}", async c => Many(await c.ByCodes(codes[i])));
File.WriteAllLines(args[2], sql);
