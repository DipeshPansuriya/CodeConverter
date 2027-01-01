using MiniShop.Dtos;
using MiniShop.Errors;
using MiniShop.Models;

namespace MiniShop.Services;

public class OrderService : IOrderService
{
    private readonly Dictionary<Guid, Order> _store = new();

    public List<OrderDto> List(OrderStatus? status)
    {
        return _store.Values
            .Where(o => status == null || o.Status == status)
            .OrderByDescending(o => o.CreatedAt)
            .Select(OrderDto.From)
            .ToList();
    }

    public OrderDto Get(Guid id) => OrderDto.From(Find(id));

    public OrderDto Add(Order order)
    {
        _store[order.Id] = order;
        return OrderDto.From(order);
    }

    public OrderDto Add(string customerName, List<OrderLineDto> lines)
    {
        var order = new Order(customerName) { Status = OrderStatus.Placed };
        foreach (var line in lines)
        {
            order.Lines.Add(new Order.Line { Sku = line.Sku, Quantity = line.Quantity, UnitPrice = line.UnitPrice });
        }

        return Add(order);
    }

    public OrderDto Cancel(Guid id, string? reason)
    {
        var order = Find(id);
        if (order.Status == OrderStatus.Cancelled)
        {
            throw new ConflictException("order is already cancelled");
        }

        order.Status = OrderStatus.Cancelled;
        order.Note = reason ?? order.Note;
        return OrderDto.From(order);
    }

    // Grouping, a local function and tiered rounding: meant to need the LLM.
    public Dictionary<string, decimal> TotalsByCustomer()
    {
        static decimal Discounted(decimal total) => total switch
        {
            >= 1000m => Math.Round(total * 0.90m, 2, MidpointRounding.AwayFromZero),
            >= 500m => Math.Round(total * 0.95m, 2, MidpointRounding.AwayFromZero),
            _ => total
        };

        return _store.Values
            .Where(o => o.Status == OrderStatus.Placed)
            .GroupBy(o => o.CustomerName.Trim(), StringComparer.OrdinalIgnoreCase)
            .OrderBy(g => g.Key)
            .ToDictionary(g => g.Key, g => Discounted(g.Sum(o => o.Total)));
    }

    private Order Find(Guid id)
    {
        if (!_store.TryGetValue(id, out var order))
        {
            throw new NotFoundException("order", id);
        }

        return order;
    }
}
