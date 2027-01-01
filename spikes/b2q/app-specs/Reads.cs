using Microsoft.AspNetCore.Mvc;

namespace Store;

public class Wanted
{
    public int? Category { get; set; }
    public int? Grade { get; set; }
    public int Index { get; set; }
    public int Size { get; set; }
}

[ApiController]
[Route("specs")]
public class SpecsController : ControllerBase
{
    private readonly IRepository<Product> _products;
    private readonly IRepository<Category> _categories;
    private readonly IRepository<Review> _reviews;

    public SpecsController(IRepository<Product> products, IRepository<Category> categories, IRepository<Review> reviews)
    {
        _products = products;
        _categories = categories;
        _reviews = reviews;
    }

    [HttpGet("in")]
    public async Task<List<Product>> InCategory(int category, CancellationToken ct) =>
        await _products.ListAsync(new InCategorySpec(category), ct);

    [HttpGet("two")]
    public async Task<List<Product>> Two(int category, int most) =>
        await _products.ListAsync(new TwoWheresSpec(category, most));

    [HttpGet("filter")]
    public async Task<List<Product>> Filter(int? category, int? grade)
    {
        var spec = new FilterSpec(category, grade);
        return await _products.ListAsync(spec);
    }

    [HttpGet("paged")]
    public async Task<List<Product>> Page(int skip, int take, int? category) =>
        await _products.ListAsync(new PagedSpec(skip, take, category));

    [HttpGet("pagedCount")]
    public async Task<int> PagedCount(int skip, int take, int? category) =>
        await _products.CountAsync(new PagedSpec(skip, take, category));

    [HttpPost("listed")]
    public async Task<List<Product>> Listed(Wanted request, CancellationToken ct)
    {
        var filterSpec = new FilterSpec(request.Category, request.Grade);
        int total = await _products.CountAsync(filterSpec, ct);
        var pagedSpec = new PagedSpec(skip: request.Index * request.Size, take: request.Size, category: request.Category);
        var items = await _products.ListAsync(pagedSpec, ct);
        if (total == 0)
        {
            return new List<Product>();
        }
        return items;
    }

    [HttpGet("ids")]
    public async Task<List<Product>> Ids(int[] ids) =>
        await _products.ListAsync(new IdsSpec(ids));

    [HttpGet("name")]
    public async Task<bool> Named(string name) => await _products.AnyAsync(new NameSpec(name));

    [HttpGet("one")]
    public async Task<Product?> One(string name) => await _products.FirstOrDefaultAsync(new NameSpec(name));

    [HttpGet("full")]
    public async Task<Product?> Full(int id) => await _products.FirstOrDefaultAsync(new WithReviewsSpec(id));

    [HttpGet("fullByName")]
    public async Task<Product?> FullByName(string name) => await _products.FirstOrDefaultAsync(new WithReviewsSpec(name));

    [HttpGet("tree")]
    public async Task<Category?> Tree(int id) => await _categories.FirstOrDefaultAsync(new TreeSpec(id));

    [HttpGet("look")]
    public async Task<List<Product>> Look() => await _products.ListAsync(new LookSpec());

    [HttpGet("every")]
    public async Task<List<Review>> Every() => await _reviews.ListAsync(new EverySpec());

    [HttpGet("categories")]
    public async Task<List<Category>> Categories(CancellationToken ct) => await _categories.ListAsync(ct);

    [HttpGet("category")]
    public async Task<Category?> ById(int id, CancellationToken ct) => await _categories.GetByIdAsync(id, ct);

    [HttpGet("count")]
    public async Task<int> Count() => await _products.CountAsync();

    [HttpGet("unordered")]
    public async Task<List<Product>> Unordered(int skip, int take) =>
        await _products.ListAsync(new UnorderedPageSpec(skip, take));

    // Refused: each stays with the old app.
    [HttpGet("search")]
    public async Task<List<Product>> Search(string term) => await _products.ListAsync(new SearchSpec(term));

    [HttpGet("names")]
    public async Task<List<string>> Names() => await _products.ListAsync(new NamesOnlySpec());

    [HttpGet("changed")]
    public async Task<List<Product>> Changed(int category)
    {
        var spec = new InCategorySpec(category);
        var all = await _products.ListAsync(spec);
        return spec.Evaluate(all).ToList();
    }
}
