using System.Text.Json.Serialization;
using MiniShop.Models;

namespace MiniShop.Dtos;

public record OrderLineDto(string Sku, int Quantity, decimal UnitPrice);

public record OrderDto(
    Guid Id,
    string CustomerName,
    [property: JsonPropertyName("note")] string? Note,
    DateTime CreatedAt,
    OrderStatus Status,
    List<OrderLineDto> Lines,
    decimal Total)
{
    public static OrderDto From(Order order)
    {
        var lines = order.Lines
            .Select(l => new OrderLineDto(l.Sku, l.Quantity, l.UnitPrice))
            .ToList();
        return new OrderDto(order.Id, order.CustomerName, order.Note, order.CreatedAt, order.Status, lines, order.Total);
    }
}
