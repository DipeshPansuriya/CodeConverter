using MiniShop.Dtos;
using MiniShop.Errors;
using MiniShop.Services;

namespace MiniShop.Features.Orders;

public class Create
{
    public record Command(string CustomerName, List<OrderLineDto> Lines);

    public class Handler
    {
        private readonly IOrderService _orders;

        public Handler(IOrderService orders)
        {
            _orders = orders;
        }

        public OrderDto Handle(Command command)
        {
            Validator.Check(command);
            return _orders.Add(command.CustomerName, command.Lines);
        }

        private static class Validator
        {
            public static void Check(Command command)
            {
                if (string.IsNullOrWhiteSpace(command.CustomerName))
                {
                    throw new ApiException(400, "customerName is required");
                }

                if (command.Lines.Count == 0)
                {
                    throw new ApiException(400, "at least one line is required");
                }
            }
        }
    }
}
