// The judge of the specification classes (row 3028): the package and EF Core
// answer each action of the planted project. `probe` prints what the package does.
using Ardalis.Specification;
using Ardalis.Specification.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore;
using Store;

var engine = args[0];
var address = Explicit.Address(args[1]);
var services = new ServiceCollection();
Explicit.Entities = [];
services.AddDbContext<StoreContext>(o => { if (engine == "sqlite") o.UseSqlite(address); else if (engine == "postgres") o.UseNpgsql(address); else o.UseSqlServer(address); });
services.AddScoped(typeof(IRepository<>), typeof(EfRepository<>));
await using var provider = services.BuildServiceProvider(validateScopes: true);

using (var scope = provider.CreateScope())
{
    var db = scope.ServiceProvider.GetRequiredService<StoreContext>();
    db.Database.EnsureCreated();
    foreach (var name in new[] { "acme", "zenith" }) { db.Makers.Add(new Maker { Name = name }); db.SaveChanges(); }
    foreach (var name in new[] { "tools", "books", "empty" }) { db.Categories.Add(new Category { Name = name }); db.SaveChanges(); }
    string[] names = ["apple", "Apple", "banana", "éclair", "zebra", "_x", "10", "9"];
    int?[] grades = [1, null, 2, 1, null, 2, 1, null];
    for (var i = 0; i < names.Length; i++)
    {
        db.Products.Add(new Product { Name = names[i], Note = i % 3 == 0 ? null : $"n{i}", Stock = i % 4 * 5, Grade = grades[i], CategoryId = i % 2 + 1, MakerId = i % 3 == 0 ? 2 : 1 });
        db.SaveChanges();
    }
    foreach (var (product, stars) in new[] { (1, 5), (1, 1), (2, 5), (3, 3) }) { db.Reviews.Add(new Review { ProductId = product, Stars = stars }); db.SaveChanges(); }
}

static string Told(Review r) => $"{r.Id}:{r.ProductId}:{r.Stars}";
static string Bare(Product p) => $"{p.Id}|{p.Name}|{p.Note ?? "<null>"}|{p.Stock}|{p.CategoryId}|{p.Grade?.ToString() ?? "<null>"}";
static string Whole(Product? p) => p is null ? "<none>" : $"{Bare(p)} [{string.Join(";", p.Reviews.Select(Told))}]";
static string All(IEnumerable<Product> l) => string.Join(";", l.Select(Bare));
static string Kind(Category? c) => c is null ? "<none>" : $"{c.Id}:{c.Name}";

if (args.Length > 3 && args[3] == "probe")
{
    await Probe.Run(provider);
    return;
}

async Task Call(string label, Func<SpecsController, Task<string>> run)
{
    using var scope = provider.CreateScope();
    var controller = ActivatorUtilities.CreateInstance<SpecsController>(scope.ServiceProvider);
    Console.WriteLine($"{label}: {await run(controller)}");
}

foreach (var c in new[] { 1, 2, 9 }) await Call($"in {c}", async s => All(await s.InCategory(c, default)));
foreach (var (c, m) in new[] { (1, 0), (1, 10), (2, 100) }) await Call($"two {c} {m}", async s => All(await s.Two(c, m)));
foreach (var (c, g) in new (int?, int?)[] { (null, null), (1, null), (null, 1), (2, 2), (2, 1), (9, null) })
{
    await Call($"filter {c} {g}", async s => All(await s.Filter(c, g)));
}
foreach (var (skip, take, c) in new (int, int, int?)[] { (0, 0, null), (0, 3, null), (2, 2, 1), (3, 0, 2), (20, 5, null) })
{
    await Call($"paged {skip} {take} {c}", async s => All(await s.Page(skip, take, c)));
    await Call($"pagedCount {skip} {take} {c}", async s => (await s.PagedCount(skip, take, c)).ToString());
}
foreach (var (a, b) in new[] { (1, 3), (8, 8), (0, 99) }) await Call($"ids {a} {b}", async s => All(await s.Ids([a, b])));
foreach (var n in new[] { "apple", "APPLE", "éclair", "none" })
{
    await Call($"name {n}", async s => (await s.Named(n)).ToString().ToLowerInvariant());
    await Call($"one {n}", async s => (await s.One(n)) is { } p ? Bare(p) : "<none>");
    await Call($"fullByName {n}", async s => Whole(await s.FullByName(n)));
}
foreach (var id in new[] { 1, 2, 4, 99 }) await Call($"full {id}", async s => Whole(await s.Full(id)));
foreach (var id in new[] { 1, 2, 3, 9 })
{
    await Call($"tree {id}", async s => (await s.Tree(id)) is { } c ? $"{Kind(c)} [{string.Join(" / ", c.Products.OrderBy(p => p.Id).Select(p => $"{Bare(p)} {p.Maker?.Name ?? "-"}"))}]" : "<none>");
    await Call($"category {id}", async s => Kind(await s.ById(id, default)));
}
// No order: the rows are the engine's, the same statement on the same tables.
foreach (var (skip, take) in new[] { (0, 100), (2, 3), (0, 0), (20, 5) })
{
    await Call($"unordered {skip} {take}", async s => All(await s.Unordered(skip, take)));
}
await Call("look", async s => All(await s.Look()));
await Call("every", async s => string.Join(";", (await s.Every()).Select(Told)));
await Call("categories", async s => string.Join(";", (await s.Categories(default)).Select(Kind)));
await Call("count", async s => (await s.Count()).ToString());
