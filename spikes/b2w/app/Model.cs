using Microsoft.EntityFrameworkCore;

namespace Shop;

public class Author
{
    public int Id { get; set; }
    public string Email { get; set; } = "";
    public string Name { get; set; } = "";
    public string? Nick { get; set; }
    public List<Article> Articles { get; set; } = new();
    public List<Comment> Comments { get; set; } = new();
}

public class Article
{
    public int Id { get; set; }
    public string Slug { get; set; } = "";
    public string Title { get; set; } = "";
    public int AuthorId { get; set; }
    public Author? Author { get; set; }
    public List<Comment> Comments { get; set; } = new();
    public List<ArticleTag> Tags { get; set; } = new();
}

public class Comment
{
    public int Id { get; set; }
    public string Body { get; set; } = "";
    public int ArticleId { get; set; }
    public Article? Article { get; set; }
    public int? AuthorId { get; set; }
    public Author? Author { get; set; }
}

public class Tag
{
    public string TagId { get; set; } = "";
}

public class ArticleTag
{
    public int ArticleId { get; set; }
    public string TagId { get; set; } = "";
    public Article? Article { get; set; }
    public Tag? Tag { get; set; }
}

public class Folder
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public List<Entry> Entries { get; set; } = new();
}

public class Entry
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public int FolderId { get; set; }
    public Folder? Folder { get; set; }
}

public class Ticket
{
    public int Id { get; set; }
    public string Title { get; set; } = "";
    public int Priority { get; set; }
    public int Version { get; set; }
}

public class Sample
{
    public int Id { get; set; }
    public string Text { get; set; } = "";
    public string? Note { get; set; }
    public string? Code { get; set; }
    public int Count { get; set; }
    public decimal Amount { get; set; }
    public DateTime At { get; set; }
    public DateTime? Loose { get; set; }
}

public class Gadget
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string Status { get; set; } = null!;
    public int Qty { get; set; }
    public DateTime Made { get; set; }
    public int Total { get; set; }
}

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Author> Authors { get; set; } = null!;
    public DbSet<Article> Articles { get; set; } = null!;
    public DbSet<Comment> Comments { get; set; } = null!;
    public DbSet<Tag> Tags { get; set; } = null!;
    public DbSet<ArticleTag> ArticleTags { get; set; } = null!;
    public DbSet<Folder> Folders { get; set; } = null!;
    public DbSet<Entry> Entries { get; set; } = null!;
    public DbSet<Ticket> Tickets { get; set; } = null!;
    public DbSet<Sample> Samples { get; set; } = null!;
    public DbSet<Gadget> Gadgets { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<Author>(b => b.HasIndex(x => x.Email).IsUnique());
        modelBuilder.Entity<Article>(b =>
        {
            b.HasIndex(x => x.Slug).IsUnique();
            b.Property(x => x.Title).HasMaxLength(40);
            b.HasOne(x => x.Author).WithMany(x => x.Articles).HasForeignKey(x => x.AuthorId).OnDelete(DeleteBehavior.Restrict);
        });
        modelBuilder.Entity<ArticleTag>(b => b.HasKey(x => new { x.ArticleId, x.TagId }));
        modelBuilder.Entity<Entry>(b =>
            b.HasOne(x => x.Folder).WithMany(x => x.Entries).HasForeignKey(x => x.FolderId).OnDelete(DeleteBehavior.ClientCascade));
        modelBuilder.Entity<Ticket>(b => b.Property(x => x.Version).IsConcurrencyToken());
        modelBuilder.Entity<Sample>(b =>
        {
            b.Property(x => x.Code).HasMaxLength(5);
            b.Property(x => x.Amount).HasPrecision(18, 2);
            b.Property(x => x.At).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
        });
        modelBuilder.Entity<Gadget>(b =>
        {
            b.Property(x => x.Status).HasDefaultValue("new");
            b.Property(x => x.Qty).HasDefaultValue(5);
            b.Property(x => x.Made).HasDefaultValueSql("CURRENT_TIMESTAMP");
            b.Property(x => x.Total).HasComputedColumnSql("\"Qty\" * 10", stored: true);
        });
    }
}
