using System.Text.Json.Serialization;
using Microsoft.EntityFrameworkCore;

namespace Store;

public interface IEntity
{
    int Id { get; }
}

public class Category : IEntity
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    [JsonIgnore]
    public List<Product> Products { get; set; } = new();
}

public class Product : IEntity
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string? Note { get; set; }
    public int Stock { get; set; }
    public decimal Price { get; set; }
    public int CategoryId { get; set; }
    public Category? Category { get; set; }
    public List<Review> Reviews { get; set; } = new();
}

public class Review : IEntity
{
    public int Id { get; set; }
    public int ProductId { get; set; }
    public int Stars { get; set; }
    public string? Text { get; set; }
}

public interface IStoreContext
{
    DbSet<Product> Products { get; }
    DbSet<Category> Categories { get; }
    DbSet<T> Set<T>() where T : class;
}

// The same context behind a second interface, registered by its class.
public interface IShopContext
{
    DbSet<Review> Reviews { get; }
}

public class StoreContext(DbContextOptions<StoreContext> options) : DbContext(options), IStoreContext, IShopContext
{
    public DbSet<Category> Categories => Set<Category>();
    public DbSet<Product> Products => Set<Product>();
    public DbSet<Review> Reviews => Set<Review>();
}
