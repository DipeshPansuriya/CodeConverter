using Ardalis.Specification;
using Ardalis.Specification.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore;
using Store;

public class AnySpec : Specification<Product>
{
    public AnySpec(Action<ISpecificationBuilder<Product>> build) => build(Query);
}

public class OneSpec : Specification<Product>, ISingleResultSpecification<Product>
{
    public OneSpec(int id) => Query.Where(x => x.Id == id);
}

public static class Probe
{
    public static async Task Run(IServiceProvider provider)
    {
        using var scope = provider.CreateScope();
        var db = scope.ServiceProvider.GetRequiredService<StoreContext>();
        var repo = new EfRepository<Product>(db);
        void Text(string label, Action<ISpecificationBuilder<Product>> build)
        {
            try { Console.WriteLine($"-- {label}\n{SpecificationEvaluator.Default.GetQuery(db.Products.AsQueryable(), new AnySpec(build)).ToQueryString()}"); }
            catch (Exception e) { Console.WriteLine($"-- {label}: throws {e.GetType().Name}"); }
        }
        Text("two where", q => q.Where(x => x.Id > 1).Where(x => x.Stock < 9));
        Text("paging written before where and order", q => q.Skip(1).Take(2).Where(x => x.Id > 1).OrderBy(x => x.Name));
        Text("order then by", q => q.OrderBy(x => x.Name).ThenByDescending(x => x.Id));
        Text("second OrderBy", q => { q.OrderBy(x => x.Name); q.OrderBy(x => x.Id); });
        Text("include string", q => q.Include("Reviews"));
        Text("skip 0", q => q.OrderBy(x => x.Id).Skip(0));
        Text("take 0", q => q.OrderBy(x => x.Id).Take(0));
        Text("take -1", q => q.OrderBy(x => x.Id).Take(-1));
        Text("empty", q => { });
        var paged = new AnySpec(q => q.Where(x => x.Id > 2).OrderBy(x => x.Id).Skip(1).Take(2));
        Console.WriteLine($"-- ListAsync paged: {(await repo.ListAsync(paged)).Count}; CountAsync same: {await repo.CountAsync(paged)}; AnyAsync skip 100: {await repo.AnyAsync(new AnySpec(q => q.OrderBy(x => x.Id).Skip(100)))}");
        Console.WriteLine($"-- Take(0) rows: {(await repo.ListAsync(new AnySpec(q => q.OrderBy(x => x.Id).Take(0)))).Count}");
        db.ChangeTracker.Clear();
        await repo.ListAsync(new AnySpec(q => q.Where(x => x.Id == 1)));
        Console.WriteLine($"-- tracked by default: {db.ChangeTracker.Entries().Count()}");
        db.ChangeTracker.Clear();
        await repo.ListAsync(new AnySpec(q => q.Where(x => x.Id == 1).AsNoTracking()));
        Console.WriteLine($"-- tracked with AsNoTracking: {db.ChangeTracker.Entries().Count()}");
        Console.WriteLine($"-- FirstOrDefaultAsync: {(await repo.FirstOrDefaultAsync(new AnySpec(q => q.OrderByDescending(x => x.Id))))?.Id}");
        Console.WriteLine($"-- SingleOrDefaultAsync: {(await repo.SingleOrDefaultAsync(new OneSpec(3)))?.Id}");
        try { await repo.FirstOrDefaultAsync(new AnySpec(q => q.Where(x => x.Id == 99))); Console.WriteLine("-- FirstOrDefaultAsync none: null"); }
        catch (Exception e) { Console.WriteLine($"-- {e.GetType().Name}"); }
    }
}
