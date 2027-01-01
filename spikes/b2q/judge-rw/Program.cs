// RealWorld's `GET /tags` as EF runs it, on the trial's copy of its model.
using B2s;
using Microsoft.EntityFrameworkCore;

var options = new DbContextOptionsBuilder<Ctx>();
options.UseSqlite(args[0]);
using var context = new Ctx(options.Options);
context.Database.EnsureCreated();
foreach (var t in new[] { "rust", "dotnet", "हिन्दी", "Rust", "angular", "a b", "_", "10", "9", "z", "a", "mid" })
    context.Tags.Add(new Tag { TagId = t });
context.SaveChanges();
context.ChangeTracker.Clear();
var tags = await context.Tags.OrderBy(x => x.TagId).AsNoTracking().ToListAsync();
Console.WriteLine("tags: " + string.Join(",", tags.Select(x => x.TagId ?? string.Empty)));

// `GET /articles/{slug}/comments`: the body of the handler, on rows of its own.
var people = new[] { "amit", "Zoë" }.Select((n, i) => new Person { Username = n, Email = $"{i}@x.test", Bio = i == 0 ? null : "b'io", Image = i == 0 ? "i.png" : null }).ToList();
context.Persons.AddRange(people);
context.SaveChanges();
var at = new DateTime(2024, 5, 6, 7, 8, 9, DateTimeKind.Utc).AddTicks(1234560L);
foreach (var (slug, comments) in new[] { ("one", 3), ("bare", 0) })
{
    var article = new Article { Slug = slug, Title = slug, Author = people[0], CreatedAt = at, UpdatedAt = at };
    context.Articles.Add(article);
    context.SaveChanges();
    for (var i = 0; i < comments; i++)
    {
        context.Comments.Add(new Comment { Body = i == 1 ? null : $"c{i} é", Author = people[i % 2], Article = article, CreatedAt = at.AddSeconds(i), UpdatedAt = at.AddSeconds(i) });
        context.SaveChanges();
    }
}
context.ChangeTracker.Clear();
foreach (var slug in new[] { "one", "bare", "none" })
{
    var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == slug);
    Console.WriteLine(article is null
        ? $"comments {slug}: 404"
        : $"comments {slug}: " + string.Join(";", article.Comments.Select(c => $"{c.CommentId}|{c.Body ?? "<null>"}|{c.CreatedAt:yyyy-MM-dd HH:mm:ss.ffffff}|{(c.Author is null ? "-" : $"{c.Author.Username}|{c.Author.Bio ?? "<null>"}|{c.Author.Image ?? "<null>"}")}")));
    context.ChangeTracker.Clear();
}

// `GET /profiles/{username}`: the body of `ProfileReader.ReadProfile` with the mapper's members,
// written with the options MVC itself makes (nulls kept, as the project sets).
var create = typeof(Microsoft.AspNetCore.Mvc.Formatters.SystemTextJsonOutputFormatter)
    .GetMethod("CreateFormatter", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Static)!;
var web = ((Microsoft.AspNetCore.Mvc.Formatters.SystemTextJsonOutputFormatter)create.Invoke(null, [new Microsoft.AspNetCore.Mvc.JsonOptions()])!).SerializerOptions;
var everyone = context.Persons.OrderBy(x => x.PersonId).ToList();
context.FollowedPeople.Add(new FollowedPeople { ObserverId = everyone[0].PersonId, TargetId = everyone[1].PersonId });
context.SaveChanges();
context.ChangeTracker.Clear();
// The person signed in: nobody, each of the two, and one who is not there.
foreach (var current in new int?[] { null, everyone[0].PersonId, everyone[1].PersonId, 99 })
foreach (var username in new[] { "amit", "Zoë", "none" })
{
    var line = $"profile {username} as {current?.ToString() ?? "nobody"}: ";
    var person = await context.Persons.AsNoTracking().FirstOrDefaultAsync(x => x.Username == username);
    if (person is null) { Console.WriteLine(line + "404"); continue; }
    var following = false;
    if (current != null)
    {
        var me = await context.Persons.Include(x => x.Following).Include(x => x.Followers).FirstOrDefaultAsync(x => x.PersonId == current);
        if (me is null) { Console.WriteLine(line + "404"); continue; }
        following = me.Followers.Any(x => x.TargetId == person.PersonId);
    }
    Console.WriteLine(line + System.Text.Json.JsonSerializer.Serialize(new { profile = new { username = person.Username, bio = person.Bio, image = person.Image, following } }, web));
    context.ChangeTracker.Clear();
}

// Rows for the article handlers: two tags out of order, favorites, two articles
// of one time, one with no author, one with no body.
context.ChangeTracker.Clear();
everyone = context.Persons.OrderBy(x => x.PersonId).ToList();
foreach (var (slug, title, body, author, hours, labels, fans) in new (string, string, string?, int?, int, string[], int[])[]
{
    ("tags", "T <é> 😀 & 'q' \"x\"", "line\u2028two", 1, 1, ["z", "a", "mid"], [1, 0]),
    ("tie1", "tie", null, 0, 2, ["a"], [1]),
    ("tie2", "tie", "b", 1, 2, [], []),
    ("orphan", "no author", "b", null, 3, ["z"], [0]),
})
{
    var time = at.AddHours(hours).AddTicks(hours == 1 ? 3765440L : 0);
    var article = new Article { Slug = slug, Title = title, Description = hours == 2 ? null : "d\t/", Body = body, Author = author is int a ? everyone[a] : null, CreatedAt = time, UpdatedAt = time.AddDays(1) };
    context.Articles.Add(article);
    context.SaveChanges();
    foreach (var tag in labels) { context.ArticleTags.Add(new ArticleTag { ArticleId = article.ArticleId, TagId = tag }); context.SaveChanges(); }
    foreach (var fan in fans) { context.ArticleFavorites.Add(new ArticleFavorite { ArticleId = article.ArticleId, PersonId = everyone[fan].PersonId }); context.SaveChanges(); }
}
context.ChangeTracker.Clear();
int?[] signed = [null, everyone[0].PersonId, everyone[1].PersonId, 99];

// `GET /articles/{slug}`: `GetAllData`, then `PopulateFavorited`.
foreach (var current in signed)
foreach (var slug in new[] { "one", "bare", "tags", "tie1", "orphan", "none" })
{
    var line = $"article {slug} as {current?.ToString() ?? "nobody"}: ";
    var x = await context.Articles.Include(x => x.Author).Include(x => x.ArticleFavorites).Include(x => x.ArticleTags).AsNoTracking().FirstOrDefaultAsync(x => x.Slug == slug);
    if (x is null) { Console.WriteLine(line + "404"); continue; }
    var shown = new ArticleJson(x.Slug, x.Title, x.Description, x.Body,
        x.Author is null ? null : new PersonJson(x.Author.Username, x.Author.Bio, x.Author.Image, false),
        current.HasValue && x.ArticleFavorites.Any(f => f.PersonId == current.Value),
        x.ArticleFavorites?.Count ?? 0,
        [.. x.ArticleTags.Where(t => t.TagId is not null).Select(t => t.TagId!)],
        x.CreatedAt, x.UpdatedAt);
    Console.WriteLine(line + System.Text.Json.JsonSerializer.Serialize(new { article = shown }, web));
}

// `GET /articles` and `/articles/feed`: the body of `List.QueryHandler.Handle`.
// One article more, older than all, so that paging passes a tie and an end.
var lists = new (string Name, string? Tag, string? Author, string? Fan, int? Limit, int? Offset)[]
{
    ("all", null, null, null, null, null),
    ("tag", "a", null, null, null, null),
    ("tag z", "z", null, null, null, null),
    ("no tag", "nothing", null, null, null, null),
    ("blank", "  ", "", " ", null, null),
    ("author", null, "amit", null, null, null),
    ("author 2", null, "Zoë", null, null, null),
    ("no author", null, "nobody", null, null, null),
    ("fan", null, null, "amit", null, null),
    ("fan 2", null, null, "Zoë", null, null),
    ("no fan", null, null, "nobody", null, null),
    ("all three", "a", "amit", "Zoë", null, null),
    ("tag author", "mid", "Zoë", null, null, null),
    ("tag fan", "a", null, "amit", null, null),
    ("author fan", null, "Zoë", "Zoë", null, null),
    ("limit 0", null, null, null, 0, null),
    ("limit 2", null, null, null, 2, null),
    ("page 2", null, null, null, 2, 2),
    ("offset", null, null, null, null, 3),
    ("far", null, null, null, 5, 1000),
    ("tag page", "a", null, null, 1, 1),
};
async Task Lists(string label)
{
    foreach (var current in signed)
    foreach (var feed in new[] { false, true })
    foreach (var message in lists)
    {
        var line = $"{label}{(feed ? "feed" : "list")} {message.Name} as {current?.ToString() ?? "nobody"}: ";
        var currentPersonId = current;
        var queryable = context.Articles.AsNoTracking();
        if (feed)
        {
            if (currentPersonId == null) { Console.WriteLine(line + "401"); continue; }
            queryable = queryable.Where(x => x.Author != null && context.FollowedPeople.Any(y => y.ObserverId == currentPersonId && y.TargetId == x.Author.PersonId));
        }
        if (!string.IsNullOrWhiteSpace(message.Tag))
            queryable = queryable.Where(x => x.ArticleTags.Any(y => y.TagId == message.Tag));
        if (!string.IsNullOrWhiteSpace(message.Author))
            queryable = queryable.Where(x => x.Author != null && x.Author.Username == message.Author);
        if (!string.IsNullOrWhiteSpace(message.Fan))
            queryable = queryable.Where(x => x.ArticleFavorites.Any(y => y.Person != null && y.Person.Username == message.Fan));
        var count = await queryable.CountAsync();
        var articles = await queryable.OrderByDescending(x => x.CreatedAt).ThenByDescending(x => x.ArticleId)
            .Skip(message.Offset ?? 0).Take(message.Limit ?? 20)
            .Select(x => new SummaryJson
            {
                Slug = x.Slug, Title = x.Title, Description = x.Description, CreatedAt = x.CreatedAt, UpdatedAt = x.UpdatedAt,
                TagList = x.ArticleTags.Select(y => y.TagId!).ToList(),
                FavoritesCount = x.ArticleFavorites.Count,
                Favorited = currentPersonId != null && x.ArticleFavorites.Any(y => y.PersonId == currentPersonId),
                Author = x.Author == null ? null : new ProfileJson
                {
                    Username = x.Author.Username, Bio = x.Author.Bio, Image = x.Author.Image,
                    IsFollowed = currentPersonId != null && context.FollowedPeople.Any(y => y.ObserverId == currentPersonId && y.TargetId == x.Author.PersonId),
                },
            }).ToListAsync();
        Console.WriteLine(line + System.Text.Json.JsonSerializer.Serialize(new { articles, articlesCount = count }, web));
    }
}
await Lists("");
// Rolled back: the converted handlers read the same rows afterwards.
using var undone = context.Database.BeginTransaction();
context.ArticleTags.RemoveRange(context.ArticleTags.ToList());
context.ArticleFavorites.RemoveRange(context.ArticleFavorites.ToList());
context.Comments.RemoveRange(context.Comments.ToList());
context.Articles.RemoveRange(context.Articles.ToList());
context.SaveChanges();
context.ChangeTracker.Clear();
await Lists("empty ");
undone.Rollback();
// What the error handler of the original writes for a missing article.
Console.WriteLine("body none: 404 " + System.Text.Json.JsonSerializer.Serialize(new { errors = new Dictionary<string, string[]> { ["article"] = ["not found"] } }));

class SummaryJson
{
    public string? Slug { get; init; }
    public string? Title { get; init; }
    public string? Description { get; init; }
    public List<string> TagList { get; init; } = [];
    public DateTime CreatedAt { get; init; }
    public DateTime UpdatedAt { get; init; }
    public bool Favorited { get; init; }
    public int FavoritesCount { get; init; }
    public ProfileJson? Author { get; init; }
}
class ProfileJson
{
    public string? Username { get; init; }
    public string? Bio { get; init; }
    public string? Image { get; init; }
    [System.Text.Json.Serialization.JsonPropertyName("following")]
    public bool IsFollowed { get; set; }
}

// The members of the classes in the sample, in their order and with their JSON attributes.
record PersonJson(string? Username, string? Bio, string? Image, [property: System.Text.Json.Serialization.JsonPropertyName("following")] bool IsFollowedByCurrentUser);
record ArticleJson(string? Slug, string? Title, string? Description,
    [property: System.Text.Json.Serialization.JsonIgnore(Condition = System.Text.Json.Serialization.JsonIgnoreCondition.WhenWritingNull)] string? Body,
    PersonJson? Author, bool Favorited, int FavoritesCount, List<string> TagList, DateTime CreatedAt, DateTime UpdatedAt);
