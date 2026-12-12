using Raven.Client.Documents.Operations.Backups;
using Raven.Client.Documents.Operations.ConnectionStrings;
using Raven.Client.Documents.Operations.ETL;
using Raven.Client.Documents.Operations.ETL.ElasticSearch;
using Raven.Client.Documents.Operations.ETL.OLAP;
using Raven.Client.Documents.Operations.ETL.Queue;
using Raven.Client.Documents.Operations.ETL.SQL;

public static class ConnectionStrings
{
    public static RavenConnectionString Raven() => new()
    {
        Name = "raven-cs",
        Database = "Northwind",
        TopologyDiscoveryUrls = new[] { "http://127.0.0.1:8080", "http://127.0.0.1:8081" },
    };

    public static SqlConnectionString Sql() => new()
    {
        Name = "sql-cs",
        ConnectionString = "Server=localhost;Database=Orders;User Id=sa;Password=secret",
        FactoryName = "Microsoft.Data.SqlClient",
    };

    public static OlapConnectionString OlapLocal() => new()
    {
        Name = "olap-cs",
        LocalSettings = new LocalSettings { FolderPath = "/tmp/olap" },
    };

    public static OlapConnectionString OlapS3() => new()
    {
        Name = "olap-s3",
        S3Settings = new S3Settings { BucketName = "bucket", AwsRegionName = "eu-west-1", AwsAccessKey = "access", AwsSecretKey = "secret", RemoteFolderName = "etl" },
        FtpSettings = new FtpSettings { Url = "ftp://host/olap", UserName = "user", Password = "password" },
    };

    public static OlapConnectionString OlapAll() => new()
    {
        Name = "olap-all",
        LocalSettings = new LocalSettings { FolderPath = "/tmp/olap", Disabled = true, GetBackupConfigurationScript = new GetBackupConfigurationScript { Exec = "bash", Arguments = "get-path.sh", TimeoutInMs = 5000 } },
        S3Settings = new S3Settings { BucketName = "bucket", CustomServerUrl = "http://minio:9000", ForcePathStyle = true, StorageClass = S3StorageClass.StandardInfrequentAccess, AwsAccessKey = "access", AwsSecretKey = "secret", AwsSessionToken = "token", AwsRegionName = "eu-west-1", RemoteFolderName = "etl" },
        AzureSettings = new AzureSettings { StorageContainer = "container", RemoteFolderName = "etl", AccountName = "account", AccountKey = "key", SasToken = "sas" },
        GlacierSettings = new GlacierSettings { VaultName = "vault", AwsAccessKey = "access", AwsSecretKey = "secret", AwsSessionToken = "token", AwsRegionName = "us-east-1", RemoteFolderName = "etl" },
        GoogleCloudSettings = new GoogleCloudSettings { BucketName = "bucket", RemoteFolderName = "etl", GoogleCredentialsJson = "{\"type\":\"service_account\"}" },
        FtpSettings = new FtpSettings { Url = "ftps://host/olap", UserName = "user", Password = "password", CertificateAsBase64 = "MIIB" },
    };

    public static ElasticSearchConnectionString Elastic() => new()
    {
        Name = "elastic-cs",
        Nodes = new[] { "http://localhost:9200" },
    };

    public static ElasticSearchConnectionString ElasticWithAuthentication() => new()
    {
        Name = "elastic-auth",
        Nodes = new[] { "https://localhost:9200", "https://localhost:9201" },
        Authentication = new Authentication
        {
            Basic = new BasicAuthentication { Username = "elastic", Password = "password" },
            ApiKey = new ApiKeyAuthentication { ApiKeyId = "id", ApiKey = "key", EncodedApiKey = "encoded" },
            Certificate = new CertificateAuthentication { CertificatesBase64 = new[] { "MIIB" } },
        },
    };

    public static QueueConnectionString Kafka() => new()
    {
        Name = "kafka-cs",
        BrokerType = QueueBrokerType.Kafka,
        KafkaConnectionSettings = new KafkaConnectionSettings
        {
            BootstrapServers = "localhost:9092",
            ConnectionOptions = new Dictionary<string, string> { ["security.protocol"] = "SASL_SSL", ["sasl.password"] = "secret" },
        },
    };

    // One option, so that the Rust port (a HashMap) writes the same bytes.
    public static QueueConnectionString KafkaSsl() => new()
    {
        Name = "kafka-ssl",
        BrokerType = QueueBrokerType.Kafka,
        KafkaConnectionSettings = new KafkaConnectionSettings
        {
            BootstrapServers = "localhost:9093",
            ConnectionOptions = new Dictionary<string, string> { ["security.protocol"] = "SSL" },
        },
    };

    public static QueueConnectionString KafkaNoOptions() => new()
    {
        Name = "kafka-plain",
        BrokerType = QueueBrokerType.Kafka,
        KafkaConnectionSettings = new KafkaConnectionSettings { BootstrapServers = "localhost:9092", UseRavenCertificate = true },
    };

    public static QueueConnectionString RabbitMq() => new()
    {
        Name = "rabbit-cs",
        BrokerType = QueueBrokerType.RabbitMq,
        RabbitMqConnectionSettings = new RabbitMqConnectionSettings { ConnectionString = "amqp://guest:guest@localhost:5672/" },
    };

    public static QueueConnectionString AzureQueueStorage() => new()
    {
        Name = "azure-cs",
        BrokerType = QueueBrokerType.AzureQueueStorage,
        AzureQueueStorageConnectionSettings = new AzureQueueStorageConnectionSettings
        {
            ConnectionString = "DefaultEndpointsProtocol=https;AccountName=acc;AccountKey=key;EndpointSuffix=core.windows.net",
        },
    };

    public static QueueConnectionString AzureQueueStorageEntraId() => new()
    {
        Name = "azure-entra",
        BrokerType = QueueBrokerType.AzureQueueStorage,
        AzureQueueStorageConnectionSettings = new AzureQueueStorageConnectionSettings
        {
            EntraId = new EntraId { StorageAccountName = "acc", TenantId = "tenant", ClientId = "client", ClientSecret = "secret" },
        },
    };

    public static QueueConnectionString AzureQueueStoragePasswordless() => new()
    {
        Name = "azure-passwordless",
        BrokerType = QueueBrokerType.AzureQueueStorage,
        AzureQueueStorageConnectionSettings = new AzureQueueStorageConnectionSettings
        {
            Passwordless = new Passwordless { StorageAccountName = "acc" },
        },
    };

    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

        var all = new (string Name, ConnectionString Value)[]
        {
            ("raven", Raven()),
            ("sql", Sql()),
            ("olap_local", OlapLocal()),
            ("olap_s3", OlapS3()),
            ("olap_all", OlapAll()),
            ("elastic", Elastic()),
            ("elastic_authentication", ElasticWithAuthentication()),
            ("kafka", Kafka()),
            ("kafka_no_options", KafkaNoOptions()),
            ("rabbitmq", RabbitMq()),
            ("azure_queue_storage", AzureQueueStorage()),
            ("azure_queue_storage_entra_id", AzureQueueStorageEntraId()),
            ("azure_queue_storage_passwordless", AzureQueueStoragePasswordless()),
        };

        foreach (var (name, value) in all)
        {
            fx.Serialized($"{name}_serialized", value);
            fx.Dynamic($"{name}_to_json", value.ToJson());
        }

        // ---------------------------------------------------------------- operations
        await fx.Case("put_raven", () => new PutConnectionStringOperation<RavenConnectionString>(Raven()).GetCommand(c, ctx));
        await fx.Case("put_sql", () => new PutConnectionStringOperation<SqlConnectionString>(Sql()).GetCommand(c, ctx));
        await fx.Case("put_olap", () => new PutConnectionStringOperation<OlapConnectionString>(OlapS3()).GetCommand(c, ctx));
        await fx.Case("put_elastic", () => new PutConnectionStringOperation<ElasticSearchConnectionString>(ElasticWithAuthentication()).GetCommand(c, ctx));
        await fx.Case("put_queue", () => new PutConnectionStringOperation<QueueConnectionString>(KafkaSsl()).GetCommand(c, ctx));

        await fx.Case("get_all", () => new GetConnectionStringsOperation().GetCommand(c, ctx));
        await fx.Case("get_raven", () => new GetConnectionStringsOperation("raven cs/ü", ConnectionStringType.Raven).GetCommand(c, ctx));
        await fx.Case("get_sql", () => new GetConnectionStringsOperation("sql-cs", ConnectionStringType.Sql).GetCommand(c, ctx));
        await fx.Case("get_olap", () => new GetConnectionStringsOperation("olap-cs", ConnectionStringType.Olap).GetCommand(c, ctx));
        await fx.Case("get_elastic", () => new GetConnectionStringsOperation("elastic-cs", ConnectionStringType.ElasticSearch).GetCommand(c, ctx));
        await fx.Case("get_queue", () => new GetConnectionStringsOperation("kafka-cs", ConnectionStringType.Queue).GetCommand(c, ctx));

        await fx.Case("remove_raven", () => new RemoveConnectionStringOperation<RavenConnectionString>(new RavenConnectionString { Name = "raven cs/ü" }).GetCommand(c, ctx));
        await fx.Case("remove_sql", () => new RemoveConnectionStringOperation<SqlConnectionString>(Sql()).GetCommand(c, ctx));
        await fx.Case("remove_olap", () => new RemoveConnectionStringOperation<OlapConnectionString>(OlapLocal()).GetCommand(c, ctx));
        await fx.Case("remove_elastic", () => new RemoveConnectionStringOperation<ElasticSearchConnectionString>(Elastic()).GetCommand(c, ctx));
        await fx.Case("remove_without_name", () => new RemoveConnectionStringOperation<RavenConnectionString>(new RavenConnectionString()).GetCommand(c, ctx));
        await fx.Case("remove_queue", () => new RemoveConnectionStringOperation<QueueConnectionString>(RabbitMq()).GetCommand(c, ctx));
    }
}
