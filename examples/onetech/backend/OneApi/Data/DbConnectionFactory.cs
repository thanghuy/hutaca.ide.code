using System.Data;
using Microsoft.Data.SqlClient;

namespace OneApi.Data;

public interface IDbConnectionFactory
{
    IDbConnection Create();
}

public class SqlConnectionFactory(IConfiguration config) : IDbConnectionFactory
{
    public IDbConnection Create() => new SqlConnection(config.GetConnectionString("Main"));
}
