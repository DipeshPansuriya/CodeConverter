using Microsoft.EntityFrameworkCore;

namespace Shop;

// eShopOnWeb's keys: taken from a sequence in blocks, known before the save.
public class CatalogItem
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public class CatalogContext(DbContextOptions<CatalogContext> options) : DbContext(options)
{
    public DbSet<CatalogItem> CatalogItems { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<CatalogItem>().Property(x => x.Id).UseHiLo("catalog_hilo");
    }
}
