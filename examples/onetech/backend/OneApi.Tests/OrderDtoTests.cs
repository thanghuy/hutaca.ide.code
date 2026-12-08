using OneApi.Data;
using Xunit;

namespace OneApi.Tests;

public class OrderDtoTests
{
    [Fact]
    public void Orders_with_the_same_values_are_equal()
    {
        var at = new DateTime(2026, 1, 2);
        Assert.Equal(new OrderDto(1, "A-1", 10m, at), new OrderDto(1, "A-1", 10m, at));
    }
}
