namespace MiniShop.Services;

public static class PricingRules
{
    public static decimal Apply(decimal price) => Apply(price, 0m);

    public static decimal Apply(decimal price, decimal percent)
    {
        return price - (price * percent / 100m);
    }

    public static string Label(string type, decimal price)
    {
        var loop = type.Length == 0 ? "general" : type;
        return $"{loop}: {price:0.00}";
    }
}
