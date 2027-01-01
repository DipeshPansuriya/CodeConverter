// RealWorld's entities, context and SaveChangesAsync override, cut to what the cases need.
using System.Net;
using Microsoft.Data.SqlClient;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;

namespace Shop;

public static class Constants
{
    public const string IN_USE = "has already been taken";
    public const string NOT_FOUND = "not found";
}

public class RestException(HttpStatusCode code, object? errors = null) : Exception
{
    public RestException(HttpStatusCode code, string field, string message)
        : this(code, new Dictionary<string, string[]> { [field] = [message] }) { }

    public object? Errors { get; } = errors;

    public HttpStatusCode Code { get; } = code;
}

public class Person
{
    public int PersonId { get; init; }
    public string? Username { get; set; }
    public string? Email { get; set; }
    public string? Bio { get; set; }
    public string? Phone { get; set; }
    public List<ArticleFavorite> ArticleFavorites { get; init; } = new();
    public List<FollowedPeople> Following { get; init; } = new();
    public List<FollowedPeople> Followers { get; init; } = new();
}

public class Article
{
    public int ArticleId { get; init; }
    public string? Slug { get; set; }
    public string? Title { get; set; }
    // No AuthorId property: the column is EF's own, as in RealWorld.
    public Person? Author { get; init; }
    [System.Text.Json.Serialization.JsonIgnore]
    public List<Comment> Comments { get; init; } = new();
    [System.Text.Json.Serialization.JsonIgnore]
    public List<ArticleTag> ArticleTags { get; init; } = new();
    public List<ArticleFavorite> ArticleFavorites { get; init; } = new();
}

public class Tag
{
    public string? TagId { get; init; }
    public List<ArticleTag> ArticleTags { get; init; } = new();
}

public class ArticleTag
{
    public int ArticleId { get; init; }
    [System.Text.Json.Serialization.JsonIgnore]
    public Article? Article { get; init; }
    public string? TagId { get; init; }
    public Tag? Tag { get; init; }
}

public class ArticleFavorite
{
    public int ArticleId { get; init; }
    public Article? Article { get; init; }
    public int PersonId { get; init; }
    public Person? Person { get; init; }
}

public class FollowedPeople
{
    public int ObserverId { get; init; }
    public Person? Observer { get; init; }
    public int TargetId { get; init; }
    public Person? Target { get; init; }
}

public class Comment
{
    public int CommentId { get; init; }
    public string? Body { get; init; }
    public Person? Author { get; init; }
    public int AuthorId { get; init; }
    [System.Text.Json.Serialization.JsonIgnore]
    public Article? Article { get; init; }
    public int ArticleId { get; init; }
    public DateTime CreatedAt { get; init; }
}

public class ConduitContext(DbContextOptions<ConduitContext> options) : DbContext(options)
{
    private static readonly string[] UniqueFields = ["Username", "Email", "Slug"];

    public DbSet<Article> Articles { get; init; } = null!;
    public DbSet<Comment> Comments { get; init; } = null!;
    public DbSet<Person> Persons { get; init; } = null!;
    public DbSet<Tag> Tags { get; init; } = null!;
    public DbSet<ArticleTag> ArticleTags { get; init; } = null!;
    public DbSet<ArticleFavorite> ArticleFavorites { get; init; } = null!;
    public DbSet<FollowedPeople> FollowedPeople { get; init; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<Person>(b =>
        {
            b.Property(x => x.Username).HasMaxLength(256);
            b.Property(x => x.Email).HasMaxLength(320);
            b.HasIndex(x => x.Username).IsUnique();
            b.HasIndex(x => x.Email).IsUnique();
            b.HasIndex(x => x.Phone).IsUnique();
        });
        modelBuilder.Entity<Article>(b =>
        {
            b.Property(x => x.Slug).HasMaxLength(450);
            b.HasIndex(x => x.Slug).IsUnique();
        });
        modelBuilder.Entity<Comment>(b =>
            b.Property(x => x.CreatedAt).HasConversion(v => v, v => DateTime.SpecifyKind(v, DateTimeKind.Utc)));
        modelBuilder.Entity<ArticleTag>(b =>
        {
            b.HasKey(t => new { t.ArticleId, t.TagId });
            b.HasOne(pt => pt.Article).WithMany(p => p.ArticleTags).HasForeignKey(pt => pt.ArticleId);
            b.HasOne(pt => pt.Tag).WithMany(t => t.ArticleTags).HasForeignKey(pt => pt.TagId);
        });
        modelBuilder.Entity<ArticleFavorite>(b =>
        {
            b.HasKey(t => new { t.ArticleId, t.PersonId });
            b.HasOne(pt => pt.Article).WithMany(p => p.ArticleFavorites).HasForeignKey(pt => pt.ArticleId);
            b.HasOne(pt => pt.Person).WithMany(t => t.ArticleFavorites).HasForeignKey(pt => pt.PersonId);
        });
        modelBuilder.Entity<FollowedPeople>(b =>
        {
            b.HasKey(t => new { t.ObserverId, t.TargetId });
            b.HasOne(pt => pt.Observer).WithMany(p => p.Followers).HasForeignKey(pt => pt.ObserverId).OnDelete(DeleteBehavior.Restrict);
            b.HasOne(pt => pt.Target).WithMany(t => t.Following).HasForeignKey(pt => pt.TargetId).OnDelete(DeleteBehavior.Restrict);
        });
    }

    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        try
        {
            return await base.SaveChangesAsync(cancellationToken);
        }
        catch (DbUpdateException exception)
            when (exception.InnerException
                    is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 }
                        or SqlException { Number: 2601 or 2627 }
            )
        {
            // Match only known identity indexes; unrelated constraint failures remain server errors.
            var detail = exception.InnerException.Message;
            var field = UniqueFields.FirstOrDefault(name =>
                detail.Contains($"Persons.{name}", StringComparison.Ordinal)
                || detail.Contains($"Articles.{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Persons_{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Articles_{name}", StringComparison.Ordinal)
            );
            if (field == null)
            {
                throw;
            }
            throw new RestException(
                HttpStatusCode.Conflict,
                field.ToLowerInvariant(),
                Constants.IN_USE
            );
        }
    }
}
