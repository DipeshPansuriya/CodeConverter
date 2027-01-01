using MiniShop.Dtos;
using MiniShop.Models;

namespace MiniShop.Services;

public interface IOrderService
{
    List<OrderDto> List(OrderStatus? status);
    OrderDto Get(Guid id);
    OrderDto Add(Order order);
    OrderDto Add(string customerName, List<OrderLineDto> lines);
    OrderDto Cancel(Guid id, string? reason);
    Dictionary<string, decimal> TotalsByCustomer();
}
