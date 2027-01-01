using Ardalis.Specification;
using Ardalis.Specification.EntityFrameworkCore;

namespace Store;

public interface IRepository<T> : IRepositoryBase<T> where T : class
{
}

public class EfRepository<T> : RepositoryBase<T>, IRepository<T> where T : class
{
    public EfRepository(StoreContext dbContext) : base(dbContext)
    {
    }
}
