using MiniShop.Models;

namespace MiniShop.Dtos;

public class ProductDto
{
    public Guid Id { get; set; }
    public string Name { get; set; } = "";
    public string Type { get; set; } = "";
    public decimal Price { get; set; }

    public static ProductDto From(Product product)
    {
        return new ProductDto
        {
            Id = product.Id,
            Name = product.Name,
            Type = product.Type,
            Price = product.Price
        };
    }
}
