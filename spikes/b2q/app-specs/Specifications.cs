using Ardalis.Specification;

namespace Store;

public class InCategorySpec : Specification<Product>
{
    public InCategorySpec(int category)
    {
        Query.Where(x => x.CategoryId == category);
    }
}

public class TwoWheresSpec : Specification<Product>
{
    public TwoWheresSpec(int category, int most)
    {
        Query.Where(x => x.CategoryId == category);
        Query.Where(x => x.Stock <= most).OrderByDescending(x => x.Stock).ThenBy(x => x.Id);
    }
}

public class FilterSpec : Specification<Product>
{
    public FilterSpec(int? category, int? grade)
    {
        Query.Where(i => (!category.HasValue || i.CategoryId == category) &&
            (!grade.HasValue || i.Grade == grade));
    }
}

public class PagedSpec : Specification<Product>
{
    public PagedSpec(int skip, int take, int? category)
        : base()
    {
        if (take == 0)
        {
            take = int.MaxValue;
        }
        Query
            .Where(i => !category.HasValue || i.CategoryId == category)
            .OrderBy(i => i.Id)
            .Skip(skip).Take(take);
    }
}

public class UnorderedPageSpec : Specification<Product>
{
    public UnorderedPageSpec(int skip, int take)
    {
        Query.Skip(skip).Take(take);
    }
}

public class IdsSpec : Specification<Product>
{
    public IdsSpec(params int[] ids)
    {
        Query.Where(c => ids.Contains(c.Id));
    }
}

public class NameSpec : Specification<Product>
{
    public NameSpec(string name)
    {
        Query.Where(item => name == item.Name);
    }
}

public class WithReviewsSpec : Specification<Product>
{
    public WithReviewsSpec(int id)
    {
        Query.Where(x => x.Id == id).Include(x => x.Reviews);
    }

    public WithReviewsSpec(string name)
    {
        Query.Where(x => x.Name == name).Include(x => x.Reviews);
    }
}

public class TreeSpec : Specification<Category>
{
    public TreeSpec(int id)
    {
        Query
            .Where(x => x.Id == id)
            .Include(x => x.Products)
            .ThenInclude(p => p.Maker);
    }
}

public class LookSpec : Specification<Product>
{
    public LookSpec()
    {
        Query.AsNoTracking().OrderBy(x => x.Name).ThenByDescending(x => x.Id);
    }
}

public class EverySpec : Specification<Review>
{
}

public class SearchSpec : Specification<Product>
{
    public SearchSpec(string term)
    {
        Query.Search(x => x.Name, term);
    }
}

public class NamesOnlySpec : Specification<Product, string>
{
    public NamesOnlySpec()
    {
        Query.OrderBy(x => x.Id);
        Query.Select(x => x.Name);
    }
}
