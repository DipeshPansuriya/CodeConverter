using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Shop;

[Route("reads")]
public class ReadsController(ShopContext context) : ControllerBase
{
    [HttpGet("1")]
    public async Task<List<string>> Names()
    {
        var items = await context.Items.OrderBy(x => x.Id).AsNoTracking().ToListAsync();
        return items.Select(x => x.Name).ToList();
    }

    [HttpGet("2")]
    public async Task<List<Item>> All() => await context.Items.OrderBy(x => x.Id).ToListAsync();

    [HttpGet("3")]
    public async Task<int> ByNote(string? note) => await context.Items.CountAsync(x => x.Note == note);

    [HttpGet("4")]
    public async Task<List<int>> NotNote(string? note)
    {
        return await context.Items.Where(x => x.Note != note).OrderBy(x => x.Id).Select(x => x.Id).ToListAsync();
    }

    [HttpGet("5")]
    public async Task<List<int>> Range(int least, int most)
    {
        return await context.Items.Where(x => x.Stock > least && x.Stock <= most || x.Hidden).OrderByDescending(x => x.Stock).ThenBy(x => x.Id).Select(x => x.Id).ToListAsync();
    }

    [HttpGet("6")]
    public async Task<List<string>> Page(int skip, int take)
    {
        return await context.Items.OrderBy(x => x.Name).ThenBy(x => x.Id).Skip(skip).Take(take).Select(x => x.Name).ToListAsync();
    }

    [HttpGet("7")]
    public async Task<List<int>> From(int skip)
    {
        return await context.Items.OrderBy(x => x.Id).Skip(skip).Select(x => x.Id).ToListAsync();
    }

    [HttpGet("8")]
    public async Task<bool> Has(string name) => await context.Items.AnyAsync(x => x.Name == name);

    [HttpGet("9")]
    public async Task<Item?> Named(string name) => await context.Items.FirstOrDefaultAsync(x => x.Name == name);

    [HttpGet("10")]
    public async Task<Item?> WithStock(int stock) => await context.Items.SingleOrDefaultAsync(x => x.Stock == stock);

    [HttpGet("11")]
    public async Task<List<int>> ByDate()
    {
        return await context.Items.OrderBy(x => x.Created).ThenByDescending(x => x.Id).Select(x => x.Id).ToListAsync();
    }

    [HttpGet("12")]
    public async Task<int> Shown() => await context.Items.Where(x => !x.Hidden && x.Note != null).CountAsync();

    [HttpGet("13")]
    public async Task<List<string>> Labels()
    {
        return await context.Labels.OrderBy(x => x.LabelId).Select(x => x.LabelId).ToListAsync();
    }

    [HttpGet("14")]
    public async Task<List<int>> ByBig(long big)
    {
        return await context.Items.Where(x => x.Big == big).OrderByDescending(x => x.Id).Select(x => x.Id).ToListAsync();
    }

    [HttpGet("15")]
    public async Task<List<string?>> Notes()
    {
        return await context.Items.OrderBy(x => x.Id).Select(x => x.Note).ToListAsync();
    }

    [HttpGet("16")]
    public async Task<List<string?>> NotesSorted()
    {
        return await context.Items.OrderBy(x => x.Note).ThenBy(x => x.Id).Select(x => x.Note).ToListAsync();
    }

    [HttpGet("17")]
    public async Task<Item> Only(int stock) => await context.Items.SingleAsync(x => x.Stock == stock);

    [HttpGet("30")]
    public async Task<Post?> Thread(string slug) =>
        await context.Posts.Include(x => x.Remarks).ThenInclude(x => x.Author).AsNoTracking().FirstOrDefaultAsync(x => x.Slug == slug);

    [HttpGet("31")]
    public async Task<Post?> Whole(string slug) =>
        await context.Posts.Include(x => x.Writer).Include(x => x.Remarks).Include(x => x.Tags).AsNoTracking().FirstOrDefaultAsync(x => x.Slug == slug);

    [HttpGet("32")]
    public async Task<List<Post>> Every() =>
        await context.Posts.Include(x => x.Writer).Include(x => x.Tags).OrderByDescending(x => x.PostId).AsNoTracking().ToListAsync();

    // Tracked, and only the included list leaves the body.
    [HttpGet("33")]
    public async Task<List<Remark>> RemarksOf(string slug)
    {
        var post = await context.Posts.Include(x => x.Remarks).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == slug);
        if (post == null)
        {
            return new List<Remark>();
        }
        return post.Remarks;
    }

    [HttpGet("34")]
    public async Task<List<Post>> Paged(int skip, int take) =>
        await context.Posts.Include(x => x.Remarks).OrderBy(x => x.Slug).Skip(skip).Take(take).AsNoTracking().ToListAsync();

    // The same joins through an extension method of the project.
    [HttpGet("35")]
    public async Task<Post?> Chained(string slug) => await context.Posts.AllData().FirstOrDefaultAsync(x => x.Slug == slug);

    [HttpGet("36")]
    public async Task<List<Post>> ChainedPaged(int skip, int take) =>
        await context.Posts.AllData().OrderByDescending(x => x.PostId).Skip(skip).Take(take).ToListAsync();

    // Row 3014: a list of the body asked of a column.
    [HttpGet("37")]
    public async Task<List<int>> ByNotes(string[] notes) =>
        await context.Items.Where(x => x.Note != null && notes.Contains(x.Note)).OrderBy(x => x.Id).Select(x => x.Id).ToListAsync();

    [HttpGet("38")]
    public async Task<List<int>> ByNotesAsIs(string[] notes) =>
        await context.Items.Where(x => notes.Contains(x.Note!)).OrderBy(x => x.Id).Select(x => x.Id).ToListAsync();

    [HttpGet("39")]
    public async Task<List<string>> ByLabels(string[] ids) =>
        await context.Labels.Where(x => x.LabelId != null && ids.Contains(x.LabelId)).OrderBy(x => x.LabelId).Select(x => x.LabelId).ToListAsync();

    [HttpGet("40")]
    public async Task<List<string>> ByIds(List<int> ids, int least) =>
        await context.Items.Where(x => ids.Contains(x.Id) && x.Stock >= least).OrderBy(x => x.Id).Select(x => x.Name).ToListAsync();

    [HttpGet("41")]
    public async Task<int> ByBigs(long[] bigs) => await context.Items.CountAsync(x => bigs.Contains(x.Big));

    [HttpGet("42")]
    public async Task<List<int>> ByCodes(Guid[] codes) =>
        await context.Codes.Where(x => codes.Contains(x.Value)).OrderBy(x => x.Id).Select(x => x.Id).ToListAsync();
}
