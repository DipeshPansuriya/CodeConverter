using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Store;

[Route("layers")]
public class LayersController(ICatalogService catalog) : ControllerBase
{
    [HttpGet("1")]
    public async Task<Product?> Product(int id, CancellationToken token) => await catalog.Product(id, token);

    [HttpGet("2")]
    public async Task<List<Product>> InCategory(int categoryId) => await catalog.InCategory(categoryId);

    [HttpGet("3")]
    public async Task<List<Product>> Page(int skip, int take) => await catalog.Page(skip, take);

    [HttpGet("4")]
    public async Task<List<ProductLine>> Lines(string? note) => await catalog.Lines(note);

    [HttpGet("5")]
    public async Task<bool> Has(string name) => await catalog.Has(name);

    [HttpGet("6")]
    public async Task<int> Stocked(int least) => await catalog.Stocked(least);

    [HttpGet("7")]
    public async Task<Product?> Full(int id) => await catalog.Full(id);

    [HttpGet("8")]
    public async Task<List<Review>> Stars() => await catalog.Stars();

    [HttpGet("9")]
    public async Task<int> StarCount(int stars) => await catalog.StarCount(stars);

    [HttpGet("10")]
    public async Task<List<int>> Cheap(int most) => await catalog.Cheap(most);

    [HttpGet("30")]
    public async Task<Product?> Keyed(int id, CancellationToken token) => await catalog.Keyed(id, token);
}

[Route("categories")]
public class CategoriesController(ICategoryService categories) : ControllerBase
{
    [HttpGet("1")]
    public async Task<List<string>> CategoryNames() => await categories.CategoryNames();

    [HttpGet("2")]
    public async Task<Category?> Category(string name) => await categories.Category(name);

    [HttpGet("3")]
    public async Task<List<Category>> Categories() => await categories.Categories();

    [HttpGet("4")]
    public async Task<int> ReviewCount() => await categories.ReviewCount();

    [HttpGet("5")]
    public async Task<Category?> ById(int id) => await categories.ById(id);

    [HttpGet("6")]
    public async Task<int> ProductCount() => await categories.ProductCount();

    [HttpGet("7")]
    public async Task<List<Review>> Best(int least) => await categories.Best(least);

    [HttpGet("8")]
    public async Task<List<Review>> EveryReview() => await categories.EveryReview();

    [HttpGet("20")]
    public async Task<Category?> Found(int id) => await categories.Found(id);

    [HttpGet("21")]
    public async Task<List<Review>> Matching(int least, string? text) => await categories.Matching(least, text);

    [HttpGet("22")]
    public async Task<Category?> Named(string name) => await categories.Named(name);

    [HttpGet("23")]
    public async Task<bool> AnyNamed(string name) => await categories.AnyNamed(name);

    [HttpGet("24")]
    public async Task<int> CountStars(int stars) => await categories.CountStars(stars);
}

// Straight over the two interfaces of the context.
[Route("faces")]
public class FacesController(ICategoryRepository repository, IShopContext shop) : ControllerBase
{
    [HttpGet("1")]
    public async Task<List<string>> Names() => await repository.NamesAsync();

    [HttpGet("2")]
    public async Task<Category?> ByName(string name) => await repository.ByNameAsync(name);

    [HttpGet("3")]
    public async Task<List<Review>> Given(int stars) => await shop.Reviews.Where(x => x.Stars >= stars).OrderBy(x => x.Id).AsNoTracking().ToListAsync();
}
