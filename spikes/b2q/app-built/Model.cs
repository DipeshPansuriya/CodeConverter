using System.Text.Json.Serialization;
using Microsoft.EntityFrameworkCore;

namespace Shop;

public class Person
{
    public int PersonId { get; set; }
    public string? Name { get; set; }
    public string? Bio { get; set; }
}

public class Entry
{
    public int EntryId { get; set; }
    public string Title { get; set; } = "";
    public string? Note { get; set; }
    public int Rank { get; set; }
    public bool Hidden { get; set; }
    public Person? Owner { get; set; }
    public int? OwnerId { get; set; }
    public List<Mark> Marks { get; set; } = new();
    public List<Like> Likes { get; set; } = new();
}

public class Mark
{
    public int EntryId { get; set; }
    public string Word { get; set; } = "";
}

public class Like
{
    public int EntryId { get; set; }
    public int PersonId { get; set; }
    [JsonIgnore]
    public Person? Person { get; set; }
}

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Person> People { get; set; } = null!;
    public DbSet<Entry> Entries { get; set; } = null!;
    public DbSet<Mark> Marks { get; set; } = null!;
    public DbSet<Like> Likes { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<Mark>(b => b.HasKey(x => new { x.EntryId, x.Word }));
        modelBuilder.Entity<Like>(b => b.HasKey(x => new { x.EntryId, x.PersonId }));
    }
}

public class Owned
{
    public string? Name { get; set; }
    public string? Bio { get; set; }
}

public class FullRow
{
    public int Id { get; set; }
    public string Title { get; set; } = "";
    public string? Note { get; set; }
    public int Rank { get; set; }
    public Owned? Owner { get; set; }
    public List<string> Words { get; set; } = new();
    public int Likes { get; set; }
    public bool Liked { get; set; }
}

public class Row
{
    public int Id { get; set; }
    public string Title { get; set; } = "";
}

public class Full
{
    public List<FullRow> Rows { get; set; } = new();
    public int Count { get; set; }
}

public class Found
{
    public List<Row> Rows { get; set; } = new();
    public int Count { get; set; }
}

public class Both
{
    public List<Row> First { get; set; } = new();
    public List<Row> Second { get; set; } = new();
    public int FirstCount { get; set; }
    public int SecondCount { get; set; }
}
