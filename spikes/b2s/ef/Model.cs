using Microsoft.EntityFrameworkCore;

namespace B2s;

// The RealWorld entities, same names and shapes (own copy), plus Samples for the column types.
public class Person
{
    public int PersonId { get; set; }
    public string? Username { get; set; }
    public string? Email { get; set; }
    public string? Bio { get; set; }
    public string? Image { get; set; }
    public List<ArticleFavorite> ArticleFavorites { get; set; } = new();
    public List<FollowedPeople> Following { get; set; } = new();
    public List<FollowedPeople> Followers { get; set; } = new();
    public byte[] Hash { get; set; } = [];
    public byte[] Salt { get; set; } = [];
}

public class Article
{
    public int ArticleId { get; set; }
    public string? Slug { get; set; }
    public string? Title { get; set; }
    public string? Description { get; set; }
    public string? Body { get; set; }
    public Person? Author { get; set; }
    public List<Comment> Comments { get; set; } = new();
    public List<ArticleTag> ArticleTags { get; set; } = new();
    public List<ArticleFavorite> ArticleFavorites { get; set; } = new();
    public DateTime CreatedAt { get; set; }
    public DateTime UpdatedAt { get; set; }
}

public class Comment
{
    public int CommentId { get; set; }
    public string? Body { get; set; }
    public Person? Author { get; set; }
    public int AuthorId { get; set; }
    public Article? Article { get; set; }
    public int ArticleId { get; set; }
    public DateTime CreatedAt { get; set; }
    public DateTime UpdatedAt { get; set; }
}

public class Tag
{
    public string? TagId { get; set; }
    public List<ArticleTag> ArticleTags { get; set; } = new();
}

public class ArticleTag
{
    public int ArticleId { get; set; }
    public Article? Article { get; set; }
    public string? TagId { get; set; }
    public Tag? Tag { get; set; }
}

public class ArticleFavorite
{
    public int ArticleId { get; set; }
    public Article? Article { get; set; }
    public int PersonId { get; set; }
    public Person? Person { get; set; }
}

public class FollowedPeople
{
    public int ObserverId { get; set; }
    public Person? Observer { get; set; }
    public int TargetId { get; set; }
    public Person? Target { get; set; }
}

public enum Kind { Plain = 0, Gold = 1, Black = 2 }

public class Sample
{
    public int SampleId { get; set; }
    public string Code { get; set; } = "";
    public decimal Amount { get; set; }
    public decimal? Extra { get; set; }
    public DateTime Legacy { get; set; }   // SQL Server datetime; PostgreSQL timestamp without time zone
    public DateTime Precise { get; set; }  // datetime2; PostgreSQL timestamp with time zone (Npgsql default)
    public DateTimeOffset Zoned { get; set; }
    public Guid Ref { get; set; }
    public bool Active { get; set; }
    public Kind Kind { get; set; }
    public string LongText { get; set; } = "";
    public string Title { get; set; } = "";
    public string? Note { get; set; }
}

public class Ctx(DbContextOptions<Ctx> options) : DbContext(options)
{
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Comment> Comments => Set<Comment>();
    public DbSet<Person> Persons => Set<Person>();
    public DbSet<Tag> Tags => Set<Tag>();
    public DbSet<ArticleTag> ArticleTags => Set<ArticleTag>();
    public DbSet<ArticleFavorite> ArticleFavorites => Set<ArticleFavorite>();
    public DbSet<FollowedPeople> FollowedPeople => Set<FollowedPeople>();
    public DbSet<Sample> Samples => Set<Sample>();

    protected override void OnModelCreating(ModelBuilder m)
    {
        m.Entity<Person>(b =>
        {
            b.Property(x => x.Username).HasMaxLength(256);
            b.Property(x => x.Email).HasMaxLength(320);
            b.HasIndex(x => x.Username).IsUnique();
            b.HasIndex(x => x.Email).IsUnique();
        });
        m.Entity<Article>(b =>
        {
            b.Property(x => x.Slug).HasMaxLength(450);
            b.HasIndex(x => x.Slug).IsUnique();
            b.Property(x => x.CreatedAt).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
            b.Property(x => x.UpdatedAt).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
        });
        m.Entity<Comment>(b =>
        {
            b.Property(x => x.CreatedAt).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
            b.Property(x => x.UpdatedAt).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc));
        });
        m.Entity<ArticleTag>(b =>
        {
            b.HasKey(t => new { t.ArticleId, t.TagId });
            b.HasOne(x => x.Article).WithMany(x => x.ArticleTags).HasForeignKey(x => x.ArticleId);
            b.HasOne(x => x.Tag).WithMany(x => x.ArticleTags).HasForeignKey(x => x.TagId);
        });
        m.Entity<ArticleFavorite>(b =>
        {
            b.HasKey(t => new { t.ArticleId, t.PersonId });
            b.HasOne(x => x.Article).WithMany(x => x.ArticleFavorites).HasForeignKey(x => x.ArticleId);
            b.HasOne(x => x.Person).WithMany(x => x.ArticleFavorites).HasForeignKey(x => x.PersonId);
        });
        m.Entity<FollowedPeople>(b =>
        {
            b.HasKey(t => new { t.ObserverId, t.TargetId });
            b.HasOne(x => x.Observer).WithMany(x => x.Followers).HasForeignKey(x => x.ObserverId)
                .OnDelete(DeleteBehavior.Restrict);
            b.HasOne(x => x.Target).WithMany(x => x.Following).HasForeignKey(x => x.TargetId)
                .OnDelete(DeleteBehavior.Restrict);
        });
        m.Entity<Sample>(b =>
        {
            b.HasIndex(x => x.Code).IsUnique();
            b.Property(x => x.Code).HasMaxLength(64);
            b.Property(x => x.Amount).HasPrecision(18, 2);
            b.Property(x => x.Extra).HasPrecision(18, 2);
            if (Database.IsSqlServer()) b.Property(x => x.Legacy).HasColumnType("datetime");
            if (Database.IsNpgsql()) b.Property(x => x.Legacy).HasColumnType("timestamp without time zone");
        });
    }
}
