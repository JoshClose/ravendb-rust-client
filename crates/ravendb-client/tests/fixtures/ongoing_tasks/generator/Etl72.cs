using Raven.Client.Documents.Operations.ConnectionStrings;
using Raven.Client.Documents.Operations.ETL;
using Raven.Client.Documents.Operations.ETL.Queue;
using Raven.Client.Documents.Operations.ETL.Snowflake;

// The 7.2-only cases of the connection_strings and etl areas (Program.cs runs them after the
// shared ones): Snowflake, Amazon SQS and Azure Service Bus, and ETL updates that reset scripts.
public static class Etl72
{
    public static SnowflakeConnectionString Snowflake() => new()
    {
        Name = "snowflake-cs",
        ConnectionString = "account=acc;user=etl;password=secret;db=Orders;schema=public;warehouse=wh",
    };

    public static QueueConnectionString AmazonSqsBasic() => new()
    {
        Name = "sqs-cs",
        BrokerType = QueueBrokerType.AmazonSqs,
        AmazonSqsConnectionSettings = new AmazonSqsConnectionSettings
        {
            Basic = new AmazonSqsCredentials { AccessKey = "access", SecretKey = "secret", RegionName = "us-east-1" },
        },
    };

    public static QueueConnectionString AmazonSqsPasswordless() => new()
    {
        Name = "sqs-passwordless",
        BrokerType = QueueBrokerType.AmazonSqs,
        AmazonSqsConnectionSettings = new AmazonSqsConnectionSettings { Passwordless = true },
    };

    public static QueueConnectionString ServiceBus() => new()
    {
        Name = "asb-cs",
        BrokerType = QueueBrokerType.AzureServiceBus,
        AzureServiceBusConnectionSettings = new AzureServiceBusConnectionSettings
        {
            ConnectionString = "Endpoint=sb://ns.servicebus.windows.net/;SharedAccessKeyName=root;SharedAccessKey=key",
        },
    };

    public static QueueConnectionString ServiceBusEntraId() => new()
    {
        Name = "asb-entra",
        BrokerType = QueueBrokerType.AzureServiceBus,
        AzureServiceBusConnectionSettings = new AzureServiceBusConnectionSettings
        {
            EntraId = new AzureServiceBusEntraId { Namespace = "ns.servicebus.windows.net", TenantId = "tenant", ClientId = "client", ClientSecret = "secret" },
        },
    };

    public static QueueConnectionString ServiceBusPasswordless() => new()
    {
        Name = "asb-passwordless",
        BrokerType = QueueBrokerType.AzureServiceBus,
        AzureServiceBusConnectionSettings = new AzureServiceBusConnectionSettings
        {
            Passwordless = new AzureServiceBusPasswordless { Namespace = "ns.servicebus.windows.net" },
        },
    };

    public static SnowflakeEtlConfiguration SnowflakeEtl() => new()
    {
        Name = "snowflake-etl",
        ConnectionStringName = "snowflake-cs",
        CommandTimeout = 30,
        SnowflakeTables =
        {
            new SnowflakeEtlTable { TableName = "Orders", DocumentIdColumn = "Id" },
            new SnowflakeEtlTable { TableName = "OrderLines", DocumentIdColumn = "OrderId", InsertOnlyMode = true },
        },
        Transforms = { new Transformation { Name = "orders", Script = "loadToOrders({ Id: id(this) });", Collections = { "Orders" } } },
    };

    public static async Task RunConnectionStrings(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;
        foreach (var (name, value) in new (string, ConnectionString)[]
        {
            ("snowflake", Snowflake()),
            ("amazon_sqs", AmazonSqsBasic()),
            ("amazon_sqs_passwordless", AmazonSqsPasswordless()),
            ("azure_service_bus", ServiceBus()),
            ("azure_service_bus_entra_id", ServiceBusEntraId()),
            ("azure_service_bus_passwordless", ServiceBusPasswordless()),
        })
        {
            fx.Serialized($"{name}_serialized", value);
            fx.Dynamic($"{name}_to_json", value.ToJson());
        }

        await fx.Case("put_snowflake", () => new PutConnectionStringOperation<SnowflakeConnectionString>(Snowflake()).GetCommand(c, ctx));
        await fx.Case("put_amazon_sqs", () => new PutConnectionStringOperation<QueueConnectionString>(AmazonSqsBasic()).GetCommand(c, ctx));
        await fx.Case("put_azure_service_bus", () => new PutConnectionStringOperation<QueueConnectionString>(ServiceBusEntraId()).GetCommand(c, ctx));
        await fx.Case("get_snowflake", () => new GetConnectionStringsOperation("snowflake-cs", ConnectionStringType.Snowflake).GetCommand(c, ctx));
        await fx.Case("get_ai", () => new GetConnectionStringsOperation("ai-cs", ConnectionStringType.Ai).GetCommand(c, ctx));
        await fx.Case("remove_snowflake", () => new RemoveConnectionStringOperation<SnowflakeConnectionString>(Snowflake()).GetCommand(c, ctx));
    }

    public static async Task RunEtl(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;
        fx.Serialized("snowflake_serialized", SnowflakeEtl());
        fx.Dynamic("snowflake_to_json", SnowflakeEtl().ToJson());
        await fx.Case("add_snowflake", () => new AddEtlOperation<SnowflakeConnectionString>(SnowflakeEtl()).GetCommand(c, ctx));
        await fx.Case("update_raven_reset", () => new UpdateEtlOperation<RavenConnectionString>(7, Etl.Raven(), new List<string> { "users", "all" }).GetCommand(c, ctx));
        await fx.Case("update_raven_reset_none", () => new UpdateEtlOperation<RavenConnectionString>(7, Etl.Raven(), new List<string>()).GetCommand(c, ctx));
    }
}
