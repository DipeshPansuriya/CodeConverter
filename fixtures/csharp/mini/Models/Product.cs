namespace MiniShop.Models;

public class Product
{
    public Guid Id { get; set; }
    public string Name { get; set; } = "";
    public string Type { get; set; } = "";
    public decimal Price { get; set; }
    public Dictionary<string, string> Tags { get; set; } = new();

    // "match" is a keyword in Rust, not in C#.
    public bool match(string term)
    {
        return Name.Contains(term, StringComparison.OrdinalIgnoreCase)
            || Tags.ContainsKey(term);
    }
}
