namespace MiniShop.Models;

public class Order
{
    public Guid Id { get; set; }
    public string CustomerName { get; set; } = "";
    public string? Note { get; set; }
    public DateTime CreatedAt { get; set; }
    public OrderStatus Status { get; set; }
    public List<Line> Lines { get; set; } = new();

    public decimal Total => Lines.Sum(l => l.Subtotal());

    public Order()
    {
        Id = Guid.NewGuid();
        CreatedAt = DateTime.UtcNow;
    }

    public Order(string customerName) : this()
    {
        CustomerName = customerName;
    }

    public class Line
    {
        public string Sku { get; set; } = "";
        public int Quantity { get; set; }
        public decimal UnitPrice { get; set; }

        public decimal Subtotal() => Quantity * UnitPrice;
    }
}
