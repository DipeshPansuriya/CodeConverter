using System.Data;
using System.Data.Common;
using System.Globalization;
using Microsoft.Data.SqlClient;
using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Npgsql;

namespace B2s;

public class Summary
{
    public string? Slug, Title, Description, Username;
    public DateTime CreatedAt { get; set; }
    public List<string> TagList { get; set; } = new();
    public int FavoritesCount { get; set; }
    public bool Favorited { get; set; }
    public bool IsFollowed { get; set; }
}

// The LINQ of the sample (Features/Articles/List.cs, Details, Comments/List.cs).
public static class Queries
{
    public static IQueryable<Article> Filtered(Ctx db, string? tag, string? author, string? favorited)
    {
        var q = db.Articles.AsNoTracking();
        if (tag != null) q = q.Where(x => x.ArticleTags.Any(y => y.TagId == tag));
        if (author != null) q = q.Where(x => x.Author != null && x.Author.Username == author);
        if (favorited != null)
            q = q.Where(x => x.ArticleFavorites.Any(y => y.Person != null && y.Person.Username == favorited));
        return q;
    }

    public static IQueryable<Article> Feed(Ctx db, int? me) =>
        db.Articles.AsNoTracking().Where(x => x.Author != null &&
            db.FollowedPeople.Any(y => y.ObserverId == me && y.TargetId == x.Author.PersonId));

    public static IQueryable<Summary> Page(Ctx db, IQueryable<Article> q, int? me, int offset, int limit) =>
        q.OrderByDescending(x => x.CreatedAt).ThenByDescending(x => x.ArticleId).Skip(offset).Take(limit)
            .Select(x => new Summary
            {
                Slug = x.Slug, Title = x.Title, Description = x.Description, CreatedAt = x.CreatedAt,
                TagList = x.ArticleTags.Select(y => y.TagId!).ToList(),
                FavoritesCount = x.ArticleFavorites.Count,
                Favorited = me != null && x.ArticleFavorites.Any(y => y.PersonId == me),
                Username = x.Author == null ? null : x.Author.Username,
                IsFollowed = x.Author != null && me != null &&
                    db.FollowedPeople.Any(y => y.ObserverId == me && y.TargetId == x.Author.PersonId),
            });

    public static IQueryable<Article> WithComments(Ctx db) =>
        db.Articles.Include(x => x.Comments).ThenInclude(x => x.Author);

    public static IQueryable<Article> AllData(Ctx db) =>
        db.Articles.Include(x => x.Author).Include(x => x.ArticleFavorites).Include(x => x.ArticleTags).AsNoTracking();
}

public static class F
{
    public static string D(DateTime d) =>
        d.ToString("yyyy-MM-dd'T'HH:mm:ss.fffffff", CultureInfo.InvariantCulture) +
        (d.Kind == DateTimeKind.Utc ? "Z" : d.Kind == DateTimeKind.Local ? "L" : "");
    public static string O(DateTimeOffset d) => d.ToString("yyyy-MM-dd'T'HH:mm:ss.fffffffzzz", CultureInfo.InvariantCulture);
    public static string Short(string s) => s.Length <= 120 ? s : $"{s[..40]}...({s.EnumerateRunes().Count()} chars)...{s[^20..]}";
    public static string Article(Article a) =>
        $"article {a.ArticleId};{a.Slug};{a.Title};{a.Description ?? "NULL"};{Short(a.Body!)};{D(a.CreatedAt)};{D(a.UpdatedAt)}";
    public static string Sample(Sample s) =>
        $"sample {s.SampleId};{s.Code};{s.Amount};{s.Extra?.ToString() ?? "NULL"};{D(s.Legacy)};{D(s.Precise)};{O(s.Zoned)};{s.Ref};{s.Active};{(int)s.Kind};{Short(s.LongText)};{s.Title};{s.Note ?? "NULL"}";

    // The sample's mapping (ConduitContext.SaveChangesAsync), with PostgreSQL added.
    public static string Error(DbUpdateException e)
    {
        var unique = e.InnerException
            is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 }
            or SqlException { Number: 2601 or 2627 }
            or PostgresException { SqlState: "23505" };
        if (!unique) return "other error";
        var detail = e.InnerException!.Message;
        var field = new[] { "Username", "Email", "Slug" }.FirstOrDefault(n =>
            detail.Contains($"Persons.{n}") || detail.Contains($"Articles.{n}") ||
            detail.Contains($"IX_Persons_{n}") || detail.Contains($"IX_Articles_{n}"));
        return "unique " + (field?.ToLowerInvariant() ?? "unnamed");
    }
}

public sealed class Recorder(Action<string> add) : DbCommandInterceptor
{
    public override ValueTask<InterceptionResult<DbDataReader>> ReaderExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<DbDataReader> r, CancellationToken t = default)
    { add(c.CommandText); return new(r); }
    public override ValueTask<InterceptionResult<int>> NonQueryExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<int> r, CancellationToken t = default)
    { add(c.CommandText); return new(r); }
    public override ValueTask<InterceptionResult<object>> ScalarExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<object> r, CancellationToken t = default)
    { add(c.CommandText); return new(r); }
}

public sealed class Offline(Action<string> add) : DbCommandInterceptor
{
    private int _next = 100;
    public readonly IInterceptor Connections = new NoOpen();
    public readonly IInterceptor Transactions = new NoTx(add);

    private DbDataReader Rows()
    {
        var set = new DataSet();
        for (var i = 0; i < 8; i++)
        {
            var t = set.Tables.Add("t" + i);
            t.Columns.Add("c0", typeof(int));
            t.Rows.Add(_next++);
        }
        return set.CreateDataReader();
    }

    private void Note(DbCommand c) =>
        add(string.Join("", c.Parameters.Cast<SqlParameter>().Select(p =>
            $"-- {p.ParameterName} {p.SqlDbType} size={p.Size} precision={p.Precision} scale={p.Scale}\n")) + c.CommandText);

    public override ValueTask<InterceptionResult<DbDataReader>> ReaderExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<DbDataReader> r, CancellationToken t = default)
    { Note(c); return new(InterceptionResult<DbDataReader>.SuppressWithResult(Rows())); }
    public override ValueTask<InterceptionResult<int>> NonQueryExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<int> r, CancellationToken t = default)
    { Note(c); return new(InterceptionResult<int>.SuppressWithResult(1)); }

    private sealed class NoOpen : DbConnectionInterceptor
    {
        public override ValueTask<InterceptionResult> ConnectionOpeningAsync(DbConnection c, ConnectionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
        public override ValueTask<InterceptionResult> ConnectionClosingAsync(DbConnection c, ConnectionEventData e, InterceptionResult r) => new(InterceptionResult.Suppress());
    }

    private sealed class NoTx(Action<string> add) : DbTransactionInterceptor
    {
        public override ValueTask<InterceptionResult<DbTransaction>> TransactionStartingAsync(DbConnection c, TransactionStartingEventData e, InterceptionResult<DbTransaction> r, CancellationToken t = default)
        {
            add($"BEGIN TRANSACTION (isolation {e.IsolationLevel})");
            return new(InterceptionResult<DbTransaction>.SuppressWithResult(new FakeTx(c)));
        }
    }

    private sealed class FakeTx(DbConnection c) : DbTransaction
    {
        public override IsolationLevel IsolationLevel => IsolationLevel.ReadCommitted;
        protected override DbConnection DbConnection => c;
        public override void Commit() { }
        public override void Rollback() { }
    }
}
