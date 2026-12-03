using Dapper;
using Microsoft.AspNetCore.Mvc;
using OneApi.Data;

namespace OneApi.Controllers;

[ApiController]
[Route("api/[controller]")]
public class OrdersController : ControllerBase
{
    private readonly IDbConnectionFactory _db;

    public OrdersController(IDbConnectionFactory db) => _db = db;

    [HttpGet("{distributorId:int}")]
    public async Task<IActionResult> GetOrders(int distributorId, int pageSize = 50)
    {
        using var conn = _db.Create();
        const string sql = @"SELECT TOP (@pageSize) Id, Code, Total, CreatedAt
                             FROM dbo.SalesOrder
                             WHERE DistributorId = @distributorId
                             ORDER BY CreatedAt DESC";

        var orders = await conn.QueryAsync<OrderDto>(sql, new { distributorId, pageSize });
        var total = orders.Sum(o => o.Total);

        return Ok(new { count = orders.Count(), total, orders });
    }

    [HttpGet("{distributorId:int}/latest")]
    public Task<IActionResult> Latest(int distributorId) => GetOrders(distributorId, 5);
}
