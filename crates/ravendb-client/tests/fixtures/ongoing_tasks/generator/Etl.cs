using Raven.Client.Documents.Operations.ETL;
using Raven.Client.Documents.Operations.ETL.ElasticSearch;
using Raven.Client.Documents.Operations.ETL.OLAP;
using Raven.Client.Documents.Operations.ETL.Queue;
using Raven.Client.Documents.Operations.ETL.SQL;

public static class Etl
{
    static Transformation Script(string name, string script, params string[] collections) => new()
    {
        Name = name,
        Script = script,
        Collections = collections.ToList(),
    };

    public static RavenEtlConfiguration Raven() => new()
    {
        Name = "raven-etl",
        ConnectionStringName = "raven-cs",
        LoadRequestTimeoutInSec = 30,
        Transforms = { Script("users", "loadToUsers(this);", "Users") },
    };

    public static RavenEtlConfiguration RavenAllDocuments() => new()
    {
        Name = "raven-all",
        ConnectionStringName = "raven-cs",
        MentorNode = "A",
        PinToMentorNode = true,
        AllowEtlOnNonEncryptedChannel = true,
        Disabled = true,
        Transforms =
        {
            new Transformation { Name = "all", ApplyToAllDocuments = true, Script = null, DocumentIdPostfix = "-etl", Disabled = true },
        },
    };

    public static SqlEtlConfiguration Sql() => new()
    {
        Name = "sql-etl",
        ConnectionStringName = "sql-cs",
        ParameterizeDeletes = false,
        ForceQueryRecompile = true,
        QuoteTables = false,
        CommandTimeout = 10,
        SqlTables =
        {
            new SqlEtlTable { TableName = "Orders", DocumentIdColumn = "Id", InsertOnlyMode = false },
            new SqlEtlTable { TableName = "OrderLines", DocumentIdColumn = "OrderId", InsertOnlyMode = true },
        },
        Transforms = { Script("orders", "loadToOrders({ Id: id(this) });", "Orders") },
    };

    public static OlapEtlConfiguration Olap() => new()
    {
        Name = "olap-etl",
        ConnectionStringName = "olap-cs",
        RunFrequency = "* * * * *",
        CustomPartitionValue = "2024",
        OlapTables = new List<OlapEtlTable> { new() { TableName = "Orders", DocumentIdColumn = "Id" } },
        Transforms = { Script("orders", "loadToOrders(partitionBy(['year', 2024]), { Company: this.Company });", "Orders") },
    };

    public static ElasticSearchEtlConfiguration Elastic() => new()
    {
        Name = "elastic-etl",
        ConnectionStringName = "elastic-cs",
        ElasticIndexes =
        {
            new ElasticSearchIndex { IndexName = "orders", DocumentIdProperty = "Id", InsertOnlyMode = true },
        },
        Transforms = { Script("orders", "loadToOrders({ Id: id(this) });", "Orders") },
    };

    public static QueueEtlConfiguration Queue() => new()
    {
        Name = "kafka-etl",
        ConnectionStringName = "kafka-cs",
        BrokerType = QueueBrokerType.Kafka,
        SkipAutomaticQueueDeclaration = true,
        Queues = { new EtlQueue { Name = "orders", DeleteProcessedDocuments = true } },
        Transforms = { Script("orders", "loadToOrders(this);", "Orders") },
    };

    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

        // ---------------------------------------------------------------- configurations
        fx.Serialized("raven_serialized", Raven());
        fx.Dynamic("raven_to_json", Raven().ToJson());
        fx.Serialized("raven_all_documents_serialized", RavenAllDocuments());
        fx.Dynamic("raven_all_documents_to_json", RavenAllDocuments().ToJson());
        fx.Serialized("sql_serialized", Sql());
        fx.Dynamic("sql_to_json", Sql().ToJson());
        fx.Serialized("olap_serialized", Olap());
        fx.Dynamic("olap_to_json", Olap().ToJson());
        fx.Serialized("elastic_serialized", Elastic());
        fx.Dynamic("elastic_to_json", Elastic().ToJson());
        fx.Serialized("queue_serialized", Queue());
        fx.Dynamic("queue_to_json", Queue().ToJson());
        fx.Dynamic("transformation_to_json", Script("users", "loadToUsers(this);", "Users").ToJson());
        fx.Dynamic("process_state_to_json", new EtlProcessState
        {
            ConfigurationName = "raven-etl",
            TransformationName = "users",
            LastProcessedEtagPerDbId = { ["db-id"] = 12 },
            ChangeVector = "A:12-db-id",
            NodeTag = "A",
            SkippedTimeSeriesDocs = new HashSet<string> { "users/1" },
            LastBatchTime = new DateTime(2024, 1, 2, 3, 4, 5, DateTimeKind.Utc),
        }.ToJson());
        fx.Dynamic("process_state_default_to_json", new EtlProcessState().ToJson());

        // ---------------------------------------------------------------- operations
        await fx.Case("add_raven", () => new AddEtlOperation<RavenConnectionString>(Raven()).GetCommand(c, ctx));
        await fx.Case("add_raven_all_documents", () => new AddEtlOperation<RavenConnectionString>(RavenAllDocuments()).GetCommand(c, ctx));
        await fx.Case("add_sql", () => new AddEtlOperation<SqlConnectionString>(Sql()).GetCommand(c, ctx));
        await fx.Case("add_olap", () => new AddEtlOperation<OlapConnectionString>(Olap()).GetCommand(c, ctx));
        await fx.Case("add_elastic", () => new AddEtlOperation<ElasticSearchConnectionString>(Elastic()).GetCommand(c, ctx));
        await fx.Case("add_queue", () => new AddEtlOperation<QueueConnectionString>(Queue()).GetCommand(c, ctx));
        await fx.Case("update_raven", () => new UpdateEtlOperation<RavenConnectionString>(7, Raven()).GetCommand(c, ctx));
        await fx.Case("update_sql", () => new UpdateEtlOperation<SqlConnectionString>(7, Sql()).GetCommand(c, ctx));
        await fx.Case("update_olap", () => new UpdateEtlOperation<OlapConnectionString>(7, Olap()).GetCommand(c, ctx));
        await fx.Case("update_elastic", () => new UpdateEtlOperation<ElasticSearchConnectionString>(7, Elastic()).GetCommand(c, ctx));
        await fx.Case("update_queue", () => new UpdateEtlOperation<QueueConnectionString>(7, Queue()).GetCommand(c, ctx));
        await fx.Case("reset", () => new ResetEtlOperation("raven etl/ü", "users & orders").GetCommand(c, ctx));
    }
}
