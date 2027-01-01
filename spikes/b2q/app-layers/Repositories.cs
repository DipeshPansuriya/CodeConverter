using System.Linq.Expressions;
using Microsoft.EntityFrameworkCore;

namespace Store;

public record ProductLine(int Id, string Name, decimal Price);

public interface IRepository<T> where T : class, IEntity
{
    Task<List<T>> ListAsync(CancellationToken token = default);
    Task<int> CountAsync();
    Task<T?> GetByIdAsync(int id);
    Task AddAsync(T entity);
    Task<T?> FindAsync(int id);
    Task<List<T>> ListAsync(Expression<Func<T, bool>> match, CancellationToken token = default);
    Task<T?> FirstOrDefaultAsync(Expression<Func<T, bool>> match);
    Task<bool> AnyAsync(Expression<Func<T, bool>> match);
    Task<int> CountAsync(Expression<Func<T, bool>> match);
}

public class Repository<T>(StoreContext context) : IRepository<T> where T : class, IEntity
{
    public async Task<List<T>> ListAsync(CancellationToken token = default) =>
        await context.Set<T>().AsNoTracking().ToListAsync(token);

    public Task<int> CountAsync() => context.Set<T>().CountAsync();

    public virtual async Task<T?> GetByIdAsync(int id) =>
        await context.Set<T>().AsNoTracking().FirstOrDefaultAsync(x => x.Id == id);

    public async Task AddAsync(T entity)
    {
        context.Set<T>().Add(entity);
        await context.SaveChangesAsync();
    }

    public async Task<T?> FindAsync(int id) => await context.Set<T>().FindAsync(id);

    public async Task<List<T>> ListAsync(Expression<Func<T, bool>> match, CancellationToken token = default) =>
        await context.Set<T>().AsNoTracking().Where(match).ToListAsync(token);

    public virtual async Task<T?> FirstOrDefaultAsync(Expression<Func<T, bool>> match) =>
        await context.Set<T>().AsNoTracking().FirstOrDefaultAsync(match);

    public Task<bool> AnyAsync(Expression<Func<T, bool>> match) => context.Set<T>().AnyAsync(match);

    public Task<int> CountAsync(Expression<Func<T, bool>> match) => context.Set<T>().CountAsync(match);
}

// Derived from the generic one, with a query of its own.
public interface IReviewList : IRepository<Review>
{
    Task<List<Review>> BestAsync(int least);
}

public class ReviewList(StoreContext context) : Repository<Review>(context), IReviewList
{
    public async Task<List<Review>> BestAsync(int least) =>
        await context.Reviews.Where(x => x.Stars >= least).OrderBy(x => x.Id).AsNoTracking().ToListAsync();
}

public interface IProductRepository
{
    Task<Product?> FindAsync(int id, CancellationToken token);
    Task<List<Product>> InCategoryAsync(int categoryId);
    Task<List<Product>> PageAsync(int skip, int take);
    Task<List<ProductLine>> LinesAsync(string? note);
    Task<bool> HasAsync(string name);
    Task<int> StockedAsync(int least);
    Task<Product?> FullAsync(int id);
    IQueryable<Product> Query();
    Task<Product?> ByKeyAsync(int id, CancellationToken token);
}

public class ProductRepository(StoreContext context) : IProductRepository
{
    public async Task<Product?> FindAsync(int id, CancellationToken token)
    {
        return await context.Products.AsNoTracking().FirstOrDefaultAsync(x => x.Id == id, token);
    }

    public async Task<List<Product>> InCategoryAsync(int categoryId) =>
        await context.Products.Where(x => x.CategoryId == categoryId).OrderBy(x => x.Name).ThenBy(x => x.Id).AsNoTracking().ToListAsync();

    public async Task<List<Product>> PageAsync(int skip, int take) =>
        await context.Products.OrderBy(x => x.Id).Skip(skip).Take(take).AsNoTracking().ToListAsync();

    public async Task<List<ProductLine>> LinesAsync(string? note) =>
        await context.Products.Where(x => x.Note == note).OrderBy(x => x.Id).Select(x => new ProductLine(x.Id, x.Name, x.Price)).ToListAsync();

    public Task<bool> HasAsync(string name) => context.Products.AnyAsync(x => x.Name == name);

    public async Task<int> StockedAsync(int least) => await context.Products.CountAsync(x => x.Stock >= least);

    public async Task<Product?> FullAsync(int id) =>
        await context.Products.Include(x => x.Category).Include(x => x.Reviews).AsNoTracking().FirstOrDefaultAsync(x => x.Id == id);

    public IQueryable<Product> Query() => context.Products.AsNoTracking();

    public async Task<Product?> ByKeyAsync(int id, CancellationToken token) =>
        await context.Products.FindAsync(new object[] { id }, token);
}

public interface ICategoryRepository
{
    Task<List<string>> NamesAsync();
    Task<Category?> ByNameAsync(string name);
}

public class CategoryRepository(IStoreContext context) : ICategoryRepository
{
    public async Task<List<string>> NamesAsync() =>
        await context.Categories.OrderBy(x => x.Id).Select(x => x.Name).ToListAsync();

    public async Task<Category?> ByNameAsync(string name) =>
        await context.Set<Category>().AsNoTracking().FirstOrDefaultAsync(x => x.Name == name);
}

public interface IReviewRepository
{
    Task<List<Review>> AllAsync();
    Task<int> CountAsync(int stars);
}

public class ReviewRepository(StoreContext context) : IReviewRepository
{
    public async Task<List<Review>> AllAsync() =>
        await context.Set<Review>().AsNoTracking().OrderBy(x => x.Id).ToListAsync();

    public Task<int> CountAsync(int stars) => context.Set<Review>().CountAsync(x => x.Stars == stars);
}

public interface IUnitOfWork
{
    IReviewRepository Reviews { get; }
    IProductRepository Products { get; }
}

public class UnitOfWork : IUnitOfWork
{
    private readonly IReviewRepository _reviews;
    private readonly IProductRepository _products;

    public UnitOfWork(IReviewRepository reviews, IProductRepository products)
    {
        _reviews = reviews;
        _products = products;
    }

    public IReviewRepository Reviews => _reviews;
    public IProductRepository Products => _products;
}
