namespace OneApi.Data;

/// Money sums for an order, rounded the way invoices are.
public static class OrderTotals
{
    public static decimal Line(int quantity, decimal price) => quantity * price;

    public static decimal Sum(IEnumerable<(int Quantity, decimal Price)> lines) =>
        Math.Round(lines.Sum(l => Line(l.Quantity, l.Price)), 2, MidpointRounding.AwayFromZero);

    public static decimal WithVat(decimal total, decimal rate = 0.1m) =>
        Math.Round(total * (1 + rate), 0, MidpointRounding.AwayFromZero);
}
