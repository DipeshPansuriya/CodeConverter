using Microsoft.AspNetCore.Mvc;
using MiniShop.Dtos;
using MiniShop.Features.Orders;
using MiniShop.Models;
using MiniShop.Services;

namespace MiniShop.Controllers;

[ApiController]
[Route("api/orders")]
public class OrdersController : ControllerBase
{
    private readonly IOrderService _orders;
    private readonly Create.Handler _create;

    public OrdersController(IOrderService orders, Create.Handler create)
    {
        _orders = orders;
        _create = create;
    }

    [HttpGet]
    public List<OrderDto> List([FromQuery] OrderStatus? status) => _orders.List(status);

    [HttpGet("{id:guid}")]
    public OrderDto Get(Guid id)
    {
        return _orders.Get(id);
    }

    [HttpPost]
    public ActionResult<OrderDto> Create([FromBody] Create.Command command)
    {
        var order = _create.Handle(command);
        return CreatedAtAction(nameof(Get), new { id = order.Id }, order);
    }

    [HttpPost("{id:guid}/cancel")]
    public OrderDto Cancel(Guid id, [FromQuery] string? reason)
    {
        return _orders.Cancel(id, reason);
    }

    [HttpGet("summary")]
    public Dictionary<string, decimal> Summary() => _orders.TotalsByCustomer();
}
