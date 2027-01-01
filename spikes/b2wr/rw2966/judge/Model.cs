// Synthetic model and handlers, written to do what RealWorld's do. Not RealWorld's own code.
using System.ComponentModel.DataAnnotations.Schema;
using System.Net;
using System.Text.RegularExpressions;
using System.Text.Json.Serialization;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;

public class RestException(HttpStatusCode code, string field, string message) : Exception
{
    public HttpStatusCode Code { get; } = code;
    public string Said { get; } = $"{field}={message}";
}

public class Person
{
    [JsonIgnore] public int PersonId { get; init; }
    public string? Username { get; set; }
    [JsonIgnore] public string? Email { get; set; }
    public string? Bio { get; set; }
    public string? Image { get; set; }
    [NotMapped, JsonPropertyName("following")] public bool IsFollowedByCurrentUser { get; set; }
    [JsonIgnore] public List<ArticleFavorite> ArticleFavorites { get; init; } = new();
    [JsonIgnore] public List<FollowedPeople> Following { get; init; } = new();
    [JsonIgnore] public List<FollowedPeople> Followers { get; init; } = new();
    [JsonIgnore] public byte[] Hash { get; set; } = [];
    [JsonIgnore] public byte[] Salt { get; set; } = [];
}
public class Article
{
    [JsonIgnore] public int ArticleId { get; init; }
    public string? Slug { get; set; }
    public string? Title { get; set; }
    public string? Description { get; set; }
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] public string? Body { get; set; }
    public Person? Author { get; init; }
    [JsonIgnore] public List<Comment> Comments { get; init; } = new();
    [NotMapped] public bool Favorited { get; set; }
    [NotMapped] public int FavoritesCount => ArticleFavorites?.Count ?? 0;
    [NotMapped] public List<string> TagList => [.. ArticleTags.Where(x => x.TagId is not null).Select(x => x.TagId!)];
    [JsonIgnore] public List<ArticleTag> ArticleTags { get; init; } = new();
    [JsonIgnore] public List<ArticleFavorite> ArticleFavorites { get; init; } = new();
    public DateTime CreatedAt { get; init; }
    public DateTime UpdatedAt { get; set; }
}
public class Tag
{
    public string? TagId { get; init; }
    public List<ArticleTag> ArticleTags { get; init; } = new();
}
public class ArticleTag
{
    public int ArticleId { get; init; }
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
    [JsonPropertyName("id")] public int CommentId { get; init; }
    public string? Body { get; init; }
    public Person? Author { get; init; }
    [JsonIgnore] public int AuthorId { get; init; }
    [JsonIgnore] public Article? Article { get; init; }
    [JsonIgnore] public int ArticleId { get; init; }
    public DateTime CreatedAt { get; init; }
    public DateTime UpdatedAt { get; init; }
}
public record Envelope(Article Article);
public record CommentEnvelope(Comment Comment);
public class Profile
{
    public string? Username { get; init; }
    public string? Bio { get; init; }
    public string? Image { get; init; }
    [JsonPropertyName("following")] public bool IsFollowed { get; set; }
}
public record ProfileEnvelope(Profile Profile);
// One request body of a create case, from ../payloads.json.
public record Payload(string? Slug, string? Title, string? Description, string? Body, string[]? Tags);

public class Db(DbContextOptions<Db> options) : DbContext(options)
{
    public DbSet<Article> Articles => Set<Article>();
    public DbSet<Comment> Comments => Set<Comment>();
    public DbSet<Person> Persons => Set<Person>();
    public DbSet<Tag> Tags => Set<Tag>();
    public DbSet<ArticleTag> ArticleTags => Set<ArticleTag>();
    public DbSet<ArticleFavorite> ArticleFavorites => Set<ArticleFavorite>();
    public DbSet<FollowedPeople> FollowedPeople => Set<FollowedPeople>();

    // As RealWorld's context: a unique error on a known column is a 409. Its SqlException arm
    // is left out (no SQL Server here); PostgreSQL has no arm there either. Row 2986.
    static readonly string[] UniqueFields = ["Username", "Email", "Slug"];
    int saves;

    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        var save = ++saves;
        var pending = string.Join(",", ChangeTracker.Entries().Where(x => x.State != EntityState.Unchanged)
            .Select(x => $"{x.State} {x.Metadata.ClrType.Name}"));
        try
        {
            return await base.SaveChangesAsync(cancellationToken);
        }
        catch (DbUpdateException exception)
            when (exception.InnerException is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 })
        {
            var detail = exception.InnerException.Message;
            var field = UniqueFields.FirstOrDefault(name =>
                detail.Contains($"Persons.{name}", StringComparison.Ordinal)
                || detail.Contains($"Articles.{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Persons_{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Articles_{name}", StringComparison.Ordinal));
            if (field == null) throw;
            Console.Error.WriteLine($"409 {field.ToLowerInvariant()} from save {save} of the request [{pending}]");
            throw new RestException(HttpStatusCode.Conflict, field.ToLowerInvariant(), "has already been taken");
        }
    }

    static DateTime Utc(DateTime v) => DateTime.SpecifyKind(v, DateTimeKind.Utc);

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
            b.Property(x => x.CreatedAt).HasConversion(v => v, v => Utc(v));
            b.Property(x => x.UpdatedAt).HasConversion(v => v, v => Utc(v));
        });
        m.Entity<Comment>(b =>
        {
            b.Property(x => x.CreatedAt).HasConversion(v => v, v => Utc(v));
            b.Property(x => x.UpdatedAt).HasConversion(v => v, v => Utc(v));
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
            b.HasOne(x => x.Observer).WithMany(x => x.Followers).HasForeignKey(x => x.ObserverId).OnDelete(DeleteBehavior.Restrict);
            b.HasOne(x => x.Target).WithMany(x => x.Following).HasForeignKey(x => x.TargetId).OnDelete(DeleteBehavior.Restrict);
        });
    }

    static string? Slugify(string? phrase)
    {
        if (phrase is null) return null;
        var s = Regex.Replace(phrase.ToLowerInvariant(), "[^a-z0-9\\s-]", "");
        s = Regex.Replace(s, "\\s+", " ").Trim();
        s = s[..Math.Min(s.Length, 45)].Trim();
        return Regex.Replace(s, "\\s", "-");
    }

    static RestException NotFound(string what) => new(HttpStatusCode.NotFound, what, "not found");

    async Task<ProfileEnvelope> ReadProfile(string username, int? me)
    {
        var person = await Persons.AsNoTracking().FirstOrDefaultAsync(x => x.Username == username) ?? throw NotFound("profile");
        var profile = new Profile { Username = person.Username, Bio = person.Bio, Image = person.Image };
        if (me != null)
        {
            var current = await Persons.Include(x => x.Following).Include(x => x.Followers).FirstOrDefaultAsync(x => x.PersonId == me) ?? throw NotFound("user");
            if (current.Followers.Any(x => x.TargetId == person.PersonId)) profile.IsFollowed = true;
        }
        return new ProfileEnvelope(profile);
    }

    public async Task<object?> Follow(string op, string username, int? me)
    {
        if (op != "prof")
        {
            var target = await Persons.FirstOrDefaultAsync(x => x.Username == username) ?? throw NotFound("profile");
            var observer = await Persons.FirstOrDefaultAsync(x => x.PersonId == me) ?? throw NotFound("user");
            var row = await FollowedPeople.FirstOrDefaultAsync(x => x.ObserverId == observer.PersonId && x.TargetId == target.PersonId);
            if (op == "folad" && row == null)
            {
                await FollowedPeople.AddAsync(new FollowedPeople { Observer = observer, ObserverId = observer.PersonId, Target = target, TargetId = target.PersonId });
                await SaveChangesAsync();
            }
            if (op == "foldel" && row != null)
            {
                FollowedPeople.Remove(row);
                await SaveChangesAsync();
            }
        }
        return await ReadProfile(username, me);
    }

    public async Task<object?> CommentCreate(Payload m, int? me)
    {
        var article = await Articles.Include(x => x.Comments).FirstOrDefaultAsync(x => x.Slug == m.Slug) ?? throw NotFound("article");
        var author = await Persons.FirstAsync(x => x.PersonId == me);
        var comment = new Comment { Author = author, Body = m.Body ?? string.Empty, CreatedAt = DateTime.UtcNow, UpdatedAt = DateTime.UtcNow };
        await Comments.AddAsync(comment);
        article.Comments.Add(comment);
        await SaveChangesAsync();
        return new CommentEnvelope(comment);
    }

    public async Task<object?> ArticleCreate(Payload m, int? me)
    {
        var author = await Persons.FirstAsync(x => x.PersonId == me);
        var tags = new List<Tag>();
        foreach (var tag in (m.Tags ?? []).Distinct(StringComparer.Ordinal))
        {
            var t = await Tags.FindAsync([tag]);
            if (t == null)
            {
                t = new Tag { TagId = tag };
                await Tags.AddAsync(t);
                await SaveChangesAsync();
            }
            tags.Add(t);
        }
        var slug = Slugify(m.Title);
        var unique = slug;
        for (var i = 1; await Articles.AnyAsync(x => x.Slug == unique); i++) unique = $"{slug}-{i}";
        var article = new Article
        {
            Author = author, Body = m.Body, CreatedAt = DateTime.UtcNow, UpdatedAt = DateTime.UtcNow,
            Description = m.Description, Title = m.Title, Slug = unique,
        };
        await Articles.AddAsync(article);
        await ArticleTags.AddRangeAsync(tags.Select(x => new ArticleTag { Article = article, Tag = x }));
        await SaveChangesAsync();
        return new Envelope(article);
    }

    public async Task<object?> ArticleEdit(string slug, System.Text.Json.JsonElement m, int? me)
    {
        string? Text(string name) => m.TryGetProperty(name, out var v) && v.ValueKind == System.Text.Json.JsonValueKind.String ? v.GetString() : null;
        var article = await Articles.Include(x => x.ArticleTags).Include(x => x.Author).Where(x => x.Slug == slug).FirstOrDefaultAsync()
            ?? throw NotFound("article");
        if (article.Author?.PersonId != me) throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        article.Description = Text("description") ?? article.Description;
        article.Body = Text("body") ?? article.Body;
        var title = Text("title");
        if (!string.IsNullOrEmpty(title) && title != article.Title)
        {
            article.Title = title;
            var made = Slugify(article.Title);
            var unique = made;
            for (var i = 1; await Articles.AnyAsync(x => x.Slug == unique && x.ArticleId != article.ArticleId); i++) unique = $"{made}-{i}";
            article.Slug = unique;
        }
        var wanted = (m.TryGetProperty("tagList", out var list)
                ? list.ValueKind == System.Text.Json.JsonValueKind.Array ? list.EnumerateArray().Select(x => x.GetString()!).ToArray() : []
                : article.ArticleTags.Where(x => x.TagId is not null).Select(x => x.TagId!))
            .Distinct(StringComparer.Ordinal).ToArray();
        var create = new List<ArticleTag>();
        foreach (var tag in wanted.Distinct())
            if (article.ArticleTags.FirstOrDefault(t => t.TagId == tag) == null)
                create.Add(new ArticleTag { Article = article, ArticleId = article.ArticleId, TagId = tag });
        var delete = article.ArticleTags.Where(tag => wanted.FirstOrDefault(t => t == tag.TagId) == null).ToList();
        if (ChangeTracker.Entries().First(x => x.Entity == article).State == EntityState.Modified || create.Count != 0 || delete.Count != 0)
            article.UpdatedAt = DateTime.UtcNow;
        var ids = create.Select(x => x.TagId).OfType<string>().Distinct().ToArray();
        var existing = await Tags.Where(x => x.TagId != null && ids.Contains(x.TagId)).Select(x => x.TagId!).ToHashSetAsync();
        await Tags.AddRangeAsync(ids.Where(x => !existing.Contains(x)).Select(x => new Tag { TagId = x }));
        await ArticleTags.AddRangeAsync(create);
        ArticleTags.RemoveRange(delete);
        await SaveChangesAsync();
        var all = await Articles.Include(x => x.Author).Include(x => x.ArticleFavorites).Include(x => x.ArticleTags).AsNoTracking()
            .Where(x => x.Slug == article.Slug).FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId) ?? throw NotFound("article");
        all.Favorited = me.HasValue && all.ArticleFavorites.Any(x => x.PersonId == me.Value);
        return new Envelope(all);
    }

    // As RealWorld's article details: one query, no order asked for the tags.
    public async Task<object?> ArticleGet(string slug, int? me)
    {
        var a = await Articles.Include(x => x.Author).Include(x => x.ArticleFavorites).Include(x => x.ArticleTags).AsNoTracking()
            .FirstOrDefaultAsync(x => x.Slug == slug) ?? throw NotFound("article");
        a.Favorited = me.HasValue && a.ArticleFavorites.Any(x => x.PersonId == me.Value);
        return new Envelope(a);
    }

    // person: 0 = nobody signed in.
    public async Task<object?> Handle(string op, string slug, int id, int person)
    {
        int? me = person > 0 ? person : null;
        if (op is "folad" or "foldel" or "prof") return await Follow(op, slug, me);
        if (op == "artdel")
        {
            var a = await Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == slug) ?? throw NotFound("article");
            if (a.Author?.PersonId != me) throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
            Articles.Remove(a);
            await SaveChangesAsync();
            return "done";
        }
        if (op == "comdel")
        {
            var a = await Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == slug) ?? throw NotFound("article");
            var c = a.Comments.FirstOrDefault(x => x.CommentId == id) ?? throw NotFound("comment");
            if (c.Author?.PersonId != me) throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
            Comments.Remove(c);
            await SaveChangesAsync();
            return "done";
        }
        var article = await Articles.FirstOrDefaultAsync(x => x.Slug == slug) ?? throw NotFound("article");
        var who = await Persons.FirstOrDefaultAsync(x => x.PersonId == me) ?? throw NotFound("article");
        var favorite = await ArticleFavorites.FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId && x.PersonId == who.PersonId);
        if (op == "favadd" && favorite == null)
        {
            await ArticleFavorites.AddAsync(new ArticleFavorite { Article = article, ArticleId = article.ArticleId, Person = who, PersonId = who.PersonId });
            await SaveChangesAsync();
        }
        if (op == "favdel" && favorite != null)
        {
            ArticleFavorites.Remove(favorite);
            await SaveChangesAsync();
        }
        var all = await Articles.Include(x => x.Author).Include(x => x.ArticleFavorites).Include(x => x.ArticleTags)
            .AsNoTracking().FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId) ?? throw NotFound("article");
        all.Favorited = me.HasValue && all.ArticleFavorites.Any(x => x.PersonId == me.Value);
        return new Envelope(all);
    }
}
