using OneApi.Data;
using Xunit;

namespace OneApi.Tests;

public class OrderTotalsTests
{
    [Fact]
    public void Empty_order_costs_nothing()
    {
        Assert.Equal(0m, OrderTotals.Sum([]));
    }

    [Theory]
    [InlineData(2, 3.5, 7)]
    [InlineData(0, 10, 0)]
    public void Line_is_quantity_times_price(int quantity, decimal price, decimal expected)
    {
        Assert.Equal(expected, OrderTotals.Line(quantity, price));
    }

    [Fact(DisplayName = "Sum rounds half away from zero")]
    public void Sum_rounds()
    {
        Assert.Equal(0.13m, OrderTotals.Sum([(1, 0.125m)]));
    }

    [Fact(Skip = "VAT rate comes from settings soon")]
    public void Vat_rate_from_settings()
    {
    }

    public class WithVat
    {
        [Fact]
        public void Adds_ten_percent() => Assert.Equal(110m, OrderTotals.WithVat(100m));

        [Fact]
        public void Rounds_to_whole_dong() => Assert.Equal(1m, OrderTotals.WithVat(0.5m));
    }
}
