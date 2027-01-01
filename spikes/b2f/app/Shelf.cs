namespace Judge;

public class Book
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string? Note { get; set; }
    public decimal Price { get; set; }
}

public interface IShelf
{
    List<Book> All();
    Book? Find(int id);
}

public class Shelf : IShelf
{
    public List<Book> All()
    {
        return new List<Book>();
    }

    public Book? Find(int id)
    {
        if (id != 1) return null;
        return new Book { Id = id, Name = "a<>&'é", Note = null, Price = 8.50m };
    }
}
