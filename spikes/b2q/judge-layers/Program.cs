// The judge of the layered project (row 2996): EF Core makes and seeds a
// throwaway database, the registrations of the project build the objects.
using System.Globalization;
using Microsoft.EntityFrameworkCore;
using Store;

var engine = args[0];
var address = Explicit.Address(args[1]);
if (engine == "sqlserver-text")
{
    // No server: the text EF would send for the list queries.
    var server = new DbContextOptionsBuilder<StoreContext>().UseSqlServer("Server=.;Database=none").Options;
    using var c = new StoreContext(server);
    var (category, skip, take, most) = (1, 2, 4, 5);
    string? note = "a";
    Console.WriteLine(c.Products.Where(x => x.CategoryId == category).OrderBy(x => x.Name).ThenBy(x => x.Id).ToQueryString());
    Console.WriteLine(c.Products.OrderBy(x => x.Id).Skip(skip).Take(take).ToQueryString());
    Console.WriteLine(c.Products.Where(x => x.Note == note).OrderBy(x => x.Id).Select(x => new ProductLine(x.Id, x.Name, x.Price)).ToQueryString());
    Console.WriteLine(c.Set<Review>().OrderBy(x => x.Id).ToQueryString());
    Console.WriteLine(c.Products.Where(x => x.Stock <= most).OrderBy(x => x.Id).Select(x => x.Id).ToQueryString());
    return;
}

var services = new ServiceCollection();
Explicit.Entities = engine == "sqlserver" ? ["Review"] : [];
services.AddDbContext<StoreContext>(o => { if (engine == "sqlite") o.UseSqlite(address); else if (engine == "postgres") o.UseNpgsql(address); else o.UseSqlServer(address).ReplaceService<Microsoft.EntityFrameworkCore.Infrastructure.IModelCustomizer, Explicit>(); });
services.AddScoped<IStoreContext>(provider => provider.GetRequiredService<StoreContext>());
services.AddStore();
services.AddTransient<ICatalogService, CatalogService>();
await using var provider = services.BuildServiceProvider(validateScopes: true);

using (var scope = provider.CreateScope())
{
    var db = scope.ServiceProvider.GetRequiredService<StoreContext>();
    db.Database.EnsureCreated();
    foreach (var name in new[] { "tools", "books", "empty" }) { db.Set<Category>().Add(new Category { Name = name }); db.SaveChanges(); }
    string[] names = ["apple", "Apple", "banana", "éclair", "zebra", "_x", "10", "9"];
    string?[] notes = ["a", null, "", "a", "B", null, "b", "it's"];
    for (var i = 0; i < names.Length; i++)
    {
        db.Set<Product>().Add(new Product { Name = names[i], Note = notes[i], Stock = i % 4 * 5, Price = 1.25m * i, CategoryId = i % 2 + 1 });
        db.SaveChanges();
    }
    foreach (var (id, product, stars) in new[] { (9, 1, 5), (4, 1, 1), (7, 2, 5), (2, 3, 3) })
    {
        db.Set<Review>().Add(new Review { Id = id, ProductId = product, Stars = stars, Text = id == 4 ? null : $"r{id}" });
        db.SaveChanges();
    }
}

static string Money(decimal x) => x.ToString("F4", CultureInfo.InvariantCulture);
static string Bare(Product p) => $"{p.Id}|{p.Name}|{p.Note ?? "<null>"}|{p.Stock}|{Money(p.Price)}|{p.CategoryId}";
static string Told(Review r) => $"{r.Id}:{r.ProductId}:{r.Stars}:{r.Text ?? "<null>"}";
static string Whole(Product? p) => p is null
    ? "<none>"
    : $"{Bare(p)} {(p.Category is null ? "-" : $"{p.Category.Id}:{p.Category.Name}")} [{string.Join(";", p.Reviews.Select(Told))}]";

async Task Call(string label, Func<LayersController, Task<string>> run)
{
    using var scope = provider.CreateScope();
    var controller = ActivatorUtilities.CreateInstance<LayersController>(scope.ServiceProvider);
    Console.WriteLine($"{label}: {await run(controller)}");
}

foreach (var id in new[] { 1, 2, 4, 99 }) await Call($"product {id}", async c => Whole(await c.Product(id, default)));
foreach (var id in new[] { 1, 2, 3, 9 }) await Call($"inCategory {id}", async c => string.Join(";", (await c.InCategory(id)).Select(Bare)));
foreach (var (s, t) in new[] { (0, 3), (2, 4), (7, 5), (20, 1), (0, 0) }) await Call($"page {s} {t}", async c => string.Join(";", (await c.Page(s, t)).Select(Bare)));
foreach (var n in new string?[] { "a", null, "", "B", "b", "it's" }) await Call($"lines {n ?? "<null>"}", async c => string.Join(";", (await c.Lines(n)).Select(x => $"{x.Id}|{x.Name}|{Money(x.Price)}")));
foreach (var n in new[] { "apple", "APPLE", "éclair", "none" }) await Call($"has {n}", async c => (await c.Has(n)).ToString().ToLowerInvariant());
foreach (var n in new[] { 0, 5, 15, 100 }) await Call($"stocked {n}", async c => (await c.Stocked(n)).ToString());
foreach (var id in new[] { 1, 2, 3, 4, 99 }) await Call($"full {id}", async c => Whole(await c.Full(id)));
foreach (var id in new[] { -1, 1, 4, 99 }) await Call($"keyed {id}", async c => Whole(await c.Keyed(id, default)));
await Call("stars", async c => string.Join(";", (await c.Stars()).Select(Told)));
foreach (var n in new[] { 1, 5, 9 }) await Call($"starCount {n}", async c => (await c.StarCount(n)).ToString());
foreach (var n in new[] { -1, 0, 5, 100 }) await Call($"cheap {n}", async c => string.Join(",", await c.Cheap(n)));

async Task Face(string label, Func<FacesController, Task<string>> run)
{
    using var scope = provider.CreateScope();
    var controller = ActivatorUtilities.CreateInstance<FacesController>(scope.ServiceProvider);
    Console.WriteLine($"{label}: {await run(controller)}");
}

await Face("names", async c => string.Join(",", await c.Names()));
foreach (var n in new[] { "tools", "TOOLS", "empty", "none" }) await Face($"byName {n}", async c => (await c.ByName(n)) is { } x ? $"{x.Id}:{x.Name}" : "<none>");
foreach (var n in new[] { 0, 3, 5, 6 }) await Face($"given {n}", async c => string.Join(";", (await c.Given(n)).Select(Told)));

async Task Shelf(string label, Func<CategoriesController, Task<string>> run)
{
    using var scope = provider.CreateScope();
    var controller = ActivatorUtilities.CreateInstance<CategoriesController>(scope.ServiceProvider);
    Console.WriteLine($"{label}: {await run(controller)}");
}
static string Kind(Category? c) => c is null ? "<none>" : $"{c.Id}:{c.Name}";

await Shelf("category names", async c => string.Join(",", await c.CategoryNames()));
foreach (var n in new[] { "tools", "TOOLS", "none" }) await Shelf($"category {n}", async c => Kind(await c.Category(n)));
await Shelf("categories", async c => string.Join(";", (await c.Categories()).Select(x => $"{x.Id}:{x.Name}")));
await Shelf("review count", async c => (await c.ReviewCount()).ToString());
foreach (var id in new[] { -1, 1, 3, 9 }) await Shelf($"by id {id}", async c => Kind(await c.ById(id)));
await Shelf("product count", async c => (await c.ProductCount()).ToString());
foreach (var n in new[] { 0, 3, 6 }) await Shelf($"best {n}", async c => string.Join(";", (await c.Best(n)).Select(Told)));
await Shelf("every review", async c => string.Join(";", (await c.EveryReview()).Select(Told)));
foreach (var id in new[] { -1, 1, 3, 9 }) await Shelf($"found {id}", async c => Kind(await c.Found(id)));
foreach (var (n, t) in new (int, string?)[] { (0, null), (3, "r9"), (5, ""), (6, null) }) await Shelf($"matching {n} {t ?? "<null>"}", async c => string.Join(";", (await c.Matching(n, t)).Select(Told)));
foreach (var n in new[] { "tools", "TOOLS", "none" })
{
    await Shelf($"named {n}", async c => Kind(await c.Named(n)));
    await Shelf($"anyNamed {n}", async c => (await c.AnyNamed(n)).ToString().ToLowerInvariant());
}
foreach (var n in new[] { 1, 5, 9 }) await Shelf($"countStars {n}", async c => (await c.CountStars(n)).ToString());
