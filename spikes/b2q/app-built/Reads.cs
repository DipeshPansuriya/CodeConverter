using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Shop;

[Route("reads")]
public class ReadsController(ShopContext context) : ControllerBase
{
    [HttpGet("1")]
    public async Task<Full> Search(string? title, string? note, string? word, string? owner, string? liker, int? limit, int? offset, int? me)
    {
        var queryable = context.Entries.AsNoTracking();
        if (!string.IsNullOrWhiteSpace(title))
        {
            queryable = queryable.Where(x => x.Title == title);
        }
        if (!string.IsNullOrWhiteSpace(note))
        {
            queryable = queryable.Where(x => x.Note == note);
        }
        if (!string.IsNullOrWhiteSpace(word))
        {
            queryable = queryable.Where(x => x.Marks.Any(y => y.Word == word));
        }
        if (!string.IsNullOrWhiteSpace(owner))
        {
            queryable = queryable.Where(x => x.Owner.Name == owner);
        }
        if (!string.IsNullOrWhiteSpace(liker))
        {
            queryable = queryable.Where(x => x.Likes.Any(l => l.Person.Name == liker));
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderByDescending(x => x.Rank).ThenBy(x => x.EntryId).Skip(offset ?? 0).Take(limit ?? 20).Select(x => new FullRow
        {
            Id = x.EntryId,
            Title = x.Title,
            Note = x.Note,
            Rank = x.Rank,
            Owner = x.Owner == null ? null : new Owned { Name = x.Owner.Name, Bio = x.Owner.Bio },
            Words = x.Marks.Select(y => y.Word!).ToList(),
            Likes = x.Likes.Count,
            Liked = me != null && x.Likes.Any(l => l.PersonId == me),
        }).ToListAsync();
        return new Full { Rows = rows, Count = count };
    }

    [HttpGet("2")]
    public async Task<Found> ByTitle(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Title == value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("3")]
    public async Task<Found> NotTitle(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Title != value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("4")]
    public async Task<Found> ByNote(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Note == value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("5")]
    public async Task<Found> NotNote(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Note != value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("6")]
    public async Task<Found> ByWord(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Marks.Any(y => y.Word == value));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("7")]
    public async Task<Found> WithoutWord(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => !x.Marks.Any(y => y.Word == value));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("8")]
    public async Task<Found> ByOwner(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Owner.Name == value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("9")]
    public async Task<Found> AnyWordAnywhere(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => context.Marks.Any(y => y.Word == value));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("10")]
    public async Task<Found> Mixed(string? value, int least)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Note == value || x.Rank > least && !x.Hidden);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("11")]
    public async Task<Found> OwnerLikes(int least)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => context.Likes.Any(l => l.PersonId == x.Owner.PersonId));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("12")]
    public async Task<Found> Shape(bool marked, bool unmarked, bool owned, bool ownerless)
    {
        var queryable = context.Entries.AsNoTracking();
        if (marked)
        {
            queryable = queryable.Where(x => x.Marks.Any());
        }
        if (unmarked)
        {
            queryable = queryable.Where(x => !x.Marks.Any());
        }
        if (owned)
        {
            queryable = queryable.Where(x => x.Owner != null);
        }
        if (ownerless)
        {
            queryable = queryable.Where(x => x.Owner == null);
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("13")]
    public async Task<Found> BothWords(string? first, string? second)
    {
        var queryable = context.Entries.AsNoTracking();
        if (first != null)
        {
            queryable = queryable.Where(x => x.Marks.Any(y => y.Word == first));
        }
        if (second != null)
        {
            queryable = queryable.Where(x => x.Marks.Any(y => y.Word == second));
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("14")]
    public async Task<Found> EitherWord(string? first, string? second)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Marks.Any(y => y.Word == first || y.Word == second));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("15")]
    public async Task<Found> LookupOwner(string? name, int? rank)
    {
        var queryable = context.Entries.AsNoTracking();
        if (rank != null)
        {
            queryable = queryable.Where(x => x.Rank == rank);
        }
        if (!string.IsNullOrWhiteSpace(name))
        {
            var found = await context.People.AsNoTracking().FirstOrDefaultAsync(p => p.Name == name);
            if (found == null)
            {
                return new Found { Rows = new List<Row>(), Count = 0 };
            }
            queryable = queryable.Where(x => x.OwnerId == found.PersonId);
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("16")]
    public async Task<Found> LookupTracked(string? name, int? rank)
    {
        var queryable = context.Entries.AsNoTracking();
        if (rank != null)
        {
            queryable = queryable.Where(x => x.Rank == rank);
        }
        if (!string.IsNullOrWhiteSpace(name))
        {
            var found = await context.People.FirstOrDefaultAsync(p => p.Name == name);
            if (found == null)
            {
                return new Found { Rows = new List<Row>(), Count = 0 };
            }
            queryable = queryable.Where(x => x.Likes.Any(l => l.PersonId == found.PersonId));
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("17")]
    public async Task<Found> LookupWord(string? name, int? rank)
    {
        var queryable = context.Entries.AsNoTracking();
        if (rank != null)
        {
            queryable = queryable.Where(x => x.Rank == rank);
        }
        if (!string.IsNullOrWhiteSpace(name))
        {
            var found = await context.Marks.AsNoTracking().FirstOrDefaultAsync(y => y.Word == name);
            if (found == null)
            {
                return new Found { Rows = new List<Row>(), Count = 0 };
            }
            queryable = queryable.Where(x => x.Marks.Any(y => y.Word == found.Word));
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("18")]
    public async Task<Found> Paged(int? skip, int? take)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Skip(skip ?? 0).Take(take ?? 20).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("19")]
    public async Task<Found> SkipOnly(int skip)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Skip(skip).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("20")]
    public async Task<Found> TakeOnly(int take)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Take(take).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("21")]
    public async Task<Full> FullPaged(int skip, int take, int? me)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderByDescending(x => x.Rank).ThenBy(x => x.EntryId).Skip(skip).Take(take).Select(x => new FullRow
        {
            Id = x.EntryId,
            Title = x.Title,
            Note = x.Note,
            Rank = x.Rank,
            Owner = x.Owner == null ? null : new Owned { Name = x.Owner.Name, Bio = x.Owner.Bio },
            Words = x.Marks.Select(y => y.Word!).ToList(),
            Likes = x.Likes.Count,
            Liked = me != null && x.Likes.Any(l => l.PersonId == me),
        }).ToListAsync();
        return new Full { Rows = rows, Count = count };
    }

    [HttpGet("22")]
    public async Task<Found> Ties(int skip, int take)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderByDescending(x => x.Rank).ThenByDescending(x => x.Title).ThenBy(x => x.EntryId).Skip(skip).Take(take).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("23")]
    public async Task<Found> NoteOrder(int skip, int take)
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderByDescending(x => x.Note).ThenBy(x => x.EntryId).Skip(skip).Take(take).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("24")]
    public async Task<Found> TitleOrder()
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.Title).ThenBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("25")]
    public async Task<Found> RankOnly()
    {
        var queryable = context.Entries.AsNoTracking();
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderByDescending(x => x.Rank).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("26")]
    public async Task<Both> Two(string? first, string? second)
    {
        var one = context.Entries.AsNoTracking();
        var other = context.Entries.AsNoTracking();
        if (first != null)
        {
            one = one.Where(x => x.Marks.Any(y => y.Word == first));
        }
        if (second != null)
        {
            other = other.Where(x => x.Owner.Name == second);
        }
        var oneCount = await one.CountAsync();
        var otherCount = await other.CountAsync();
        var oneRows = await one.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        var otherRows = await other.OrderByDescending(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Both { First = oneRows, Second = otherRows, FirstCount = oneCount, SecondCount = otherCount };
    }

    [HttpGet("27")]
    public async Task<Found> BangOwner(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Owner!.Name == value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("28")]
    public async Task<Found> EmptyByDefault(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        if (value == null)
        {
            return new Found();
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("29")]
    public async Task<Found> Unordered(int skip, int take)
    {
        var queryable = context.Entries.AsNoTracking();
        if (skip >= 0)
        {
            queryable = queryable.Where(x => x.Rank >= 0);
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.Skip(skip).Take(take).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("30")]
    public async Task<Found> Holds(string value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Title.Contains(value));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("31")]
    public async Task<Found> Starts(string value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Title.StartsWith(value));
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("32")]
    public async Task<Found> OwnerNot(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Owner.Name != value);
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("33")]
    public async Task<List<Entry>> Entities(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        if (value != null)
        {
            queryable = queryable.Where(x => x.Title == value);
        }
        return await queryable.OrderBy(x => x.EntryId).ToListAsync();
    }

    [HttpGet("34")]
    public async Task<Found> Looped(List<string> words)
    {
        var queryable = context.Entries.AsNoTracking();
        foreach (var word in words)
        {
            queryable = queryable.Where(x => x.Marks.Any(y => y.Word == word));
        }
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("35")]
    public async Task<Found> Reassigned(int least)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Rank > least);
        least = least + 1;
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("36")]
    public async Task<Found> Bumped(int least)
    {
        var queryable = context.Entries.AsNoTracking();
        queryable = queryable.Where(x => x.Rank > least);
        least++;
        var count = await queryable.CountAsync();
        var rows = await queryable.OrderBy(x => x.EntryId).Select(x => new Row { Id = x.EntryId, Title = x.Title }).ToListAsync();
        return new Found { Rows = rows, Count = count };
    }

    [HttpGet("37")]
    public async Task<bool> AnyBuilt(string? value)
    {
        var queryable = context.Entries.AsNoTracking();
        if (value != null)
        {
            queryable = queryable.Where(x => x.Title == value);
        }
        return await queryable.AnyAsync();
    }

    [HttpGet("38")]
    public async Task<int> CountPaged(int take)
    {
        var queryable = context.Entries.AsNoTracking();
        if (take >= 0)
        {
            queryable = queryable.Where(x => x.Rank >= 0);
        }
        return await queryable.OrderBy(x => x.EntryId).Take(take).CountAsync();
    }
}
