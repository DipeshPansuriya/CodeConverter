using Microsoft.AspNetCore.Mvc;
using MiniShop.Dtos;
using MiniShop.Errors;
using MiniShop.Models;

namespace MiniShop.Controllers;

[ApiController]
[Route("api/[controller]")]
public class ProductsController : ControllerBase
{
    private static readonly List<Product> Products = new();

    [HttpGet("ping")]
    public string Ping() => "ok";

    [HttpGet]
    public List<ProductDto> Search([FromQuery] string? type, [FromQuery] string? term)
    {
        var result = new List<ProductDto>();
        foreach (var product in Products)
        {
            if (type != null && product.Type != type)
            {
                continue;
            }

            if (term == null || product.match(term))
            {
                result.Add(ProductDto.From(product));
            }
        }

        return result;
    }

    [HttpDelete("{id}")]
    public IActionResult Delete(Guid id)
    {
        var removed = Products.RemoveAll(p => p.Id == id);
        if (removed == 0)
        {
            throw new NotFoundException("product", id);
        }

        return NoContent();
    }
}
