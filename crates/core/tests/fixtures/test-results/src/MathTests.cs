using Xunit;

namespace Fx.Tests;

public class MathTests
{
    [Fact]
    public void Adds() => Assert.Equal(3, 1 + 2);

    [Fact]
    public void Fails_on_purpose()
    {
        Assert.Equal(4, 1 + 2);
    }

    [Theory]
    [InlineData(1, 1, 2)]
    [InlineData(2, 2, 5)]
    public void Sums(int a, int b, int sum)
    {
        Assert.Equal(sum, a + b);
    }

    [Fact(Skip = "not today")]
    public void Skipped() { }

    [Fact(DisplayName = "Throws with a message")]
    public void Throws() => throw new InvalidOperationException("boom");

    public class Nested
    {
        [Fact]
        public void Inner() { }
    }
}
