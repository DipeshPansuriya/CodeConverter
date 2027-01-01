using System.ComponentModel.DataAnnotations.Schema;
using System.Text.Json.Serialization;
using Microsoft.EntityFrameworkCore;

namespace Shop;

public class Item
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string? Note { get; set; }
    public int Stock { get; set; }
    public bool Hidden { get; set; }
    public long Big { get; set; }
    public DateTime Created { get; set; }
}

public class Code
{
    public int Id { get; set; }
    public Guid Value { get; set; }
}

public class Label
{
    public string LabelId { get; set; } = "";
}

public class Writer
{
    public int WriterId { get; set; }
    public string? Name { get; set; }
    [JsonIgnore]
    public byte[] Secret { get; set; } = [];
    [NotMapped]
    [JsonPropertyName("following")]
    public bool Followed { get; set; }
    [JsonIgnore]
    public List<Post> Posts { get; set; } = new();
}

public class Post
{
    [JsonIgnore]
    public int PostId { get; set; }
    public string Slug { get; set; } = "";
    public Writer? Writer { get; set; }
    public List<Remark> Remarks { get; set; } = new();
    public List<PostTag> Tags { get; set; } = new();
}

public class Remark
{
    [JsonPropertyName("id")]
    public int RemarkId { get; set; }
    public string? Body { get; set; }
    public Writer? Author { get; set; }
    [JsonIgnore]
    public int? AuthorId { get; set; }
    [JsonIgnore]
    public Post? Post { get; set; }
    [JsonIgnore]
    public int PostId { get; set; }
}

public class PostTag
{
    public int PostId { get; set; }
    public string TagId { get; set; } = "";
}

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Item> Items { get; set; } = null!;
    public DbSet<Code> Codes { get; set; } = null!;
    public DbSet<Label> Labels { get; set; } = null!;
    public DbSet<Writer> Writers { get; set; } = null!;
    public DbSet<Post> Posts { get; set; } = null!;
    public DbSet<Remark> Remarks { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<PostTag>(b => b.HasKey(x => new { x.PostId, x.TagId }));
        modelBuilder.Entity<Item>(b =>
        {
            b.Property(x => x.Created)
                .HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
        });
    }
}

public static class PostQueries
{
    public static IQueryable<Post> AllData(this DbSet<Post> posts) =>
        posts
            .Include(x => x.Writer)
            .Include(x => x.Remarks)
            .Include(x => x.Tags)
            .AsNoTracking();
}
