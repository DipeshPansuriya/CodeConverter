using Microsoft.EntityFrameworkCore;

namespace Store;

public class Category
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public List<Product> Products { get; set; } = new();
}

public class Product
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string? Note { get; set; }
    public int Stock { get; set; }
    public int CategoryId { get; set; }
    public int? Grade { get; set; }
    public List<Review> Reviews { get; set; } = new();
    public int MakerId { get; set; }
    public Maker? Maker { get; set; }
}

public class Maker
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public class Review
{
    public int Id { get; set; }
    public int ProductId { get; set; }
    public int Stars { get; set; }
}

public class StoreContext : DbContext
{
    public StoreContext(DbContextOptions<StoreContext> options) : base(options) { }
    public DbSet<Category> Categories => Set<Category>();
    public DbSet<Product> Products => Set<Product>();
    public DbSet<Review> Reviews => Set<Review>();
    public DbSet<Maker> Makers => Set<Maker>();
}
