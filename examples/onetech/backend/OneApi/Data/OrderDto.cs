namespace OneApi.Data;

public record OrderDto(int Id, string Code, decimal Total, DateTime CreatedAt);
