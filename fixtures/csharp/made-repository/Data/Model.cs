using Microsoft.EntityFrameworkCore;

namespace Shop.Data;

public class Brand
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public class Kind
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Brand> Brands => Set<Brand>();
    public DbSet<Kind> Kinds => Set<Kind>();
}
