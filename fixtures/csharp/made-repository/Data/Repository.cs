using Microsoft.EntityFrameworkCore;

namespace Shop.Data;

public interface IRepository<T> where T : class
{
    Task<List<T>> ListAsync();
    Task<int> CountAsync();
}

// One class is made for each `T` the program uses.
public class Repository<T>(ShopContext context) : IRepository<T> where T : class
{
    public Task<List<T>> ListAsync() => context.Set<T>().ToListAsync();
    public Task<int> CountAsync() => context.Set<T>().CountAsync();
}
