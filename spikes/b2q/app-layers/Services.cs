using Microsoft.EntityFrameworkCore;

namespace Store;

public static class StoreSetup
{
    public static IServiceCollection AddStore(this IServiceCollection services)
    {
        services.AddScoped<IProductRepository, ProductRepository>();
        services.AddScoped<IReviewRepository, ReviewRepository>();
        services.AddScoped<IShopContext>(provider => provider.GetRequiredService<StoreContext>());
        services.AddScoped<ICategoryRepository, CategoryRepository>();
        services.AddScoped(typeof(IRepository<>), typeof(Repository<>));
        services.AddScoped<IRepository<Product>, Repository<Product>>();
        services.AddScoped<IReviewList, ReviewList>();
        services.AddScoped<IUnitOfWork, UnitOfWork>();
        services.AddScoped<ICategoryService, CategoryService>();
        return services;
    }
}

public interface ICatalogService
{
    Task<Product?> Product(int id, CancellationToken token);
    Task<List<Product>> InCategory(int categoryId);
    Task<List<Product>> Page(int skip, int take);
    Task<List<ProductLine>> Lines(string? note);
    Task<bool> Has(string name);
    Task<int> Stocked(int least);
    Task<Product?> Full(int id);
    Task<List<Review>> Stars();
    Task<int> StarCount(int stars);
    Task<List<int>> Cheap(int most);
    Task<Product?> Keyed(int id, CancellationToken token);
}

public class CatalogService(IUnitOfWork work) : ICatalogService
{
    public async Task<Product?> Keyed(int id, CancellationToken token) => await work.Products.ByKeyAsync(id, token);

    public async Task<Product?> Product(int id, CancellationToken token) => await work.Products.FindAsync(id, token);

    public async Task<List<Product>> InCategory(int categoryId) => await work.Products.InCategoryAsync(categoryId);

    public async Task<List<Product>> Page(int skip, int take) => await work.Products.PageAsync(skip, take);

    public async Task<List<ProductLine>> Lines(string? note) => await work.Products.LinesAsync(note);

    public Task<bool> Has(string name) => work.Products.HasAsync(name);

    public async Task<int> Stocked(int least) => await work.Products.StockedAsync(least);

    public async Task<Product?> Full(int id) => await work.Products.FullAsync(id);

    public async Task<List<Review>> Stars() => await work.Reviews.AllAsync();

    public async Task<int> StarCount(int stars) => await work.Reviews.CountAsync(stars);

    public async Task<List<int>> Cheap(int most) =>
        await work.Products.Query().Where(x => x.Stock <= most).OrderBy(x => x.Id).Select(x => x.Id).ToListAsync();
}

public interface ICategoryService
{
    Task<List<string>> CategoryNames();
    Task<Category?> Category(string name);
    Task<List<Category>> Categories();
    Task<int> ReviewCount();
    Task<Category?> ById(int id);
    Task<int> ProductCount();
    Task<List<Review>> Best(int least);
    Task<List<Review>> EveryReview();
    Task<Category?> Found(int id);
    Task<List<Review>> Matching(int least, string? text);
    Task<Category?> Named(string name);
    Task<bool> AnyNamed(string name);
    Task<int> CountStars(int stars);
}

// Over a generic repository and an interface of the context.
public class CategoryService(ICategoryRepository repository, IRepository<Category> categories, IRepository<Review> reviews, IRepository<Product> products, IReviewList list) : ICategoryService
{
    public async Task<List<string>> CategoryNames() => await repository.NamesAsync();

    public async Task<Category?> Category(string name) => await repository.ByNameAsync(name);

    public async Task<List<Category>> Categories() => await categories.ListAsync();

    public async Task<int> ReviewCount() => await reviews.CountAsync();

    public async Task<Category?> ById(int id) => await categories.GetByIdAsync(id);

    public async Task<int> ProductCount() => await products.CountAsync();

    public async Task<List<Review>> Best(int least) => await list.BestAsync(least);

    public async Task<List<Review>> EveryReview() => await list.ListAsync();

    public async Task<Category?> Found(int id) => await categories.FindAsync(id);

    public async Task<List<Review>> Matching(int least, string? text) => await reviews.ListAsync(x => x.Stars >= least && x.Text != text);

    public async Task<Category?> Named(string name) => await categories.FirstOrDefaultAsync(c => c.Name == name);

    public async Task<bool> AnyNamed(string name) => await categories.AnyAsync(x => x.Name == name);

    public async Task<int> CountStars(int stars) => await reviews.CountAsync(x => x.Stars == stars);
}
