using Microsoft.EntityFrameworkCore;

namespace Shop;

public interface IProductRepository
{
    Task<List<Product>> AllAsync();
    Task<Product?> FindAsync(int id);
    Task<int> CountAsync(int least);
}

public class ProductRepository(ShopContext context) : IProductRepository
{
    public async Task<List<Product>> AllAsync() => await context.Products.OrderBy(x => x.Id).AsNoTracking().ToListAsync();

    public async Task<Product?> FindAsync(int id) => await context.Products.AsNoTracking().FirstOrDefaultAsync(x => x.Id == id);

    public async Task<int> CountAsync(int least) => await context.Products.CountAsync(x => x.Stock >= least);
}

public interface IProductService
{
    Task<List<Product>> All();
    Task<Product?> Find(int id);
    Task<int> Count(int least);
}

public class ProductService(IProductRepository repository) : IProductService
{
    public async Task<List<Product>> All() => await repository.AllAsync();

    public async Task<Product?> Find(int id) => await repository.FindAsync(id);

    public async Task<int> Count(int least) => await repository.CountAsync(least);
}

public interface IOrderService
{
    Task<List<Order>> All();
    Task Add(Order order);
}

public class OrderService(ShopContext context) : IOrderService
{
    public async Task<List<Order>> All() => await context.Orders.OrderBy(x => x.Id).AsNoTracking().ToListAsync();

    public async Task Add(Order order)
    {
        context.Orders.Add(order);
        await context.SaveChangesAsync();
    }
}

public static class ShopSetup
{
    public static IServiceCollection AddShop(this IServiceCollection services)
    {
        services.AddScoped<IProductRepository, ProductRepository>();
        services.AddScoped<IProductService, ProductService>();
        return services;
    }
}
