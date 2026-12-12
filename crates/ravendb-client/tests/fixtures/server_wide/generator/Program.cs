// Generates requests.json and the record files in this directory's parent from RavenDB.Client
// (the version in ServerWideFixtureGen.csproj), for the server-wide, cluster and sharding
// commands of Phase 5: each case builds the C# command and records its method, URL, headers,
// body and properties. Run `dotnet run -- <output directory>` (.NET 8 SDK or later), from a
// copy of this directory if you don't want bin/ and obj/ next to it. The files in
// ../responses/ were captured with curl from a server of the same version. Regenerate both
// when the upstream pin moves.

using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Raven.Client.Documents.Conventions;
using Raven.Client.Documents.Operations;
using Raven.Client.Documents.Operations.Backups;
using Raven.Client.Documents.Operations.Configuration;
using Raven.Client.Documents.Operations.ConnectionStrings;
using Raven.Client.Documents.Operations.AI;
using Raven.Client.Documents.Operations.ETL;
using Raven.Client.Documents.Operations.ETL.SQL;
using Raven.Client.Documents.Operations.ETL.Snowflake;
using Raven.Client.Documents.Operations.OngoingTasks;
using Raven.Client.Documents.Operations.Revisions;
using Raven.Client.Documents.Indexes.Analysis;
using Raven.Client.Documents.Queries.Sorting;
using Raven.Client.Http;
using Raven.Client.ServerWide;
using Raven.Client.ServerWide.Commands;
using Raven.Client.ServerWide.Operations;
using Raven.Client.ServerWide.Operations.Analyzers;
using Raven.Client.ServerWide.Operations.Certificates;
using Raven.Client.ServerWide.Operations.Configuration;
using Raven.Client.ServerWide.Operations.ConnectionStrings;
using Raven.Client.ServerWide.Operations.DocumentsCompression;
using Raven.Client.ServerWide.Operations.Integrations;
using Raven.Client.ServerWide.Operations.Integrations.PostgreSQL;
using Raven.Client.ServerWide.Operations.Logs;
using Raven.Client.ServerWide.Operations.Migration;
using Raven.Client.ServerWide.Operations.OngoingTasks;
using Raven.Client.ServerWide.Operations.Sorters;
using Raven.Client.ServerWide.Operations.TrafficWatch;
using Raven.Client.ServerWide.Sharding;
using Raven.Client.Documents.Changes;
using Sparrow;
using Sparrow.Json;
using Sparrow.Logging;

var outDir = args.Length > 0 ? args[0] : "out";
Directory.CreateDirectory(outDir);

var conventions = new DocumentConventions { UseHttpCompression = false };
using var ctx = JsonOperationContext.ShortTermSingleUse();
var node = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };

var clientAsm = typeof(DocumentConventions).Assembly;
const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

var results = new JsonObject();

object? GetProp(object obj, string name)
{
    for (var t = obj.GetType(); t != null; t = t.BaseType)
    {
        var p = t.GetProperty(name, All | BindingFlags.DeclaredOnly);
        if (p != null)
            return p.GetValue(obj);
    }
    throw new MissingMemberException(obj.GetType().FullName, name);
}

object Construct(string typeName, params object?[] ctorArgs)
{
    var type = clientAsm.GetType(typeName, throwOnError: true)!;
    return Activator.CreateInstance(type, All, binder: null, args: ctorArgs, culture: null)!;
}

async Task Case(string name, Func<object> make)
{
    var entry = new JsonObject();
    try
    {
        var command = make();
        var createRequest = command.GetType().GetMethod("CreateRequest", All,
            new[] { typeof(JsonOperationContext), typeof(ServerNode), typeof(string).MakeByRefType() })!;
        var invokeArgs = new object?[] { ctx, node, null };
        HttpRequestMessage request;
        try
        {
            request = (HttpRequestMessage)createRequest.Invoke(command, invokeArgs)!;
        }
        catch (TargetInvocationException e) when (e.InnerException != null)
        {
            throw e.InnerException;
        }
        var url = (string)invokeArgs[2]!;

        string? body = null;
        if (request.Content != null)
            body = await request.Content.ReadAsStringAsync();

        var headers = new JsonObject();
        foreach (var h in request.Headers)
            headers[h.Key] = string.Join(", ", h.Value);
        if (request.Content != null)
            foreach (var h in request.Content.Headers)
                headers[h.Key] = string.Join(", ", h.Value);

        entry["method"] = request.Method.Method;
        entry["url"] = url;
        entry["headers"] = headers;
        entry["body"] = body;
        entry["is_read_request"] = (bool)GetProp(command, "IsReadRequest")!;
        entry["response_type"] = GetProp(command, "ResponseType")!.ToString();
        entry["selected_node_tag"] = (string?)GetProp(command, "SelectedNodeTag");
        var timeout = (TimeSpan?)GetProp(command, "Timeout");
        entry["timeout"] = timeout?.ToString("c");
        entry["raft"] = command.GetType().GetInterfaces().Any(i => i.FullName == "Raven.Client.Http.IRaftCommand");
    }
    catch (Exception e)
    {
        entry = new JsonObject { ["error"] = $"{e.GetType().Name}: {e.Message}" };
        Console.Error.WriteLine($"{name}: {e}");
    }
    results[name] = entry;
}

object Server<T>(IServerOperation<T> op) => op.GetCommand(conventions, ctx);
object ServerVoid(IServerOperation op) => op.GetCommand(conventions, ctx);
object Maintenance<T>(IMaintenanceOperation<T> op) => op.GetCommand(conventions, ctx);
object MaintenanceVoid(IMaintenanceOperation op) => op.GetCommand(conventions, ctx);

var utc = DateTimeKind.Utc;
var fixedTime = new DateTime(2024, 1, 2, 3, 4, 5, utc);

ScriptResolver Resolver(string script)
{
    var resolver = new ScriptResolver { Script = script };
    typeof(ScriptResolver).GetProperty(nameof(ScriptResolver.LastModifiedTime))!.SetValue(resolver, fixedTime);
    return resolver;
}

// ---------------------------------------------------------------- database lifecycle
await Case("add_database_node", () => Server(new AddDatabaseNodeOperation("db")));
await Case("add_database_node_with_node", () => Server(new AddDatabaseNodeOperation("db", "B")));
await Case("add_database_node_shard", () => Server(new AddDatabaseNodeOperation("db", 1, "B")));
await Case("promote_database_node", () => Server(new PromoteDatabaseNodeOperation("db", "B")));
await Case("promote_database_node_shard", () => Server(new PromoteDatabaseNodeOperation("db", 2, "C")));
await Case("reorder_database_members", () => ServerVoid(new ReorderDatabaseMembersOperation("db", new List<string> { "B", "A", "C" })));
await Case("reorder_database_members_fixed", () => ServerVoid(new ReorderDatabaseMembersOperation("db", new List<string> { "B", "A" }, true)));
await Case("modify_database_topology", () => Server(new ModifyDatabaseTopologyOperation("db",
    new DatabaseTopology { Members = { "A", "B" }, Promotables = { "C" }, ReplicationFactor = 3, DynamicNodesDistribution = true, PriorityOrder = new List<string> { "B", "A" } })));
await Case("modify_database_topology_shard", () => Server(new ModifyDatabaseTopologyOperation("db", 1, new DatabaseTopology { Members = { "A" } })));
await Case("toggle_databases_state_disable", () => Server(new ToggleDatabasesStateOperation("db", true)));
await Case("toggle_databases_state_enable_many", () => Server(new ToggleDatabasesStateOperation(new[] { "a", "b" }, false)));
await Case("set_database_dynamic_distribution", () => ServerVoid(new SetDatabaseDynamicDistributionOperation("db", true)));
await Case("set_database_dynamic_distribution_off", () => ServerVoid(new SetDatabaseDynamicDistributionOperation("db", false)));
await Case("set_databases_lock", () => ServerVoid(new SetDatabasesLockOperation("db", DatabaseLockMode.PreventDeletesError)));
await Case("set_databases_lock_parameters", () => ServerVoid(new SetDatabasesLockOperation(new SetDatabasesLockOperation.Parameters
{
    DatabaseNames = new[] { "a", "b" },
    Mode = DatabaseLockMode.PreventDeletesIgnore,
})));
await Case("update_database", () => Server(new UpdateDatabaseOperation(new DatabaseRecord("db")
{
    Topology = new DatabaseTopology { Members = { "A" }, ReplicationFactor = 1 },
}, 7)));
await Case("update_database_replication_factor", () => Server(new UpdateDatabaseOperation(new DatabaseRecord("db"), 2, 7)));
await Case("update_unused_databases", () => ServerVoid(new UpdateUnusedDatabasesOperation("db", new HashSet<string> { "aaaaaaaaaaaaaaaaaaaaaa" })));
await Case("update_unused_databases_validate", () => ServerVoid(new UpdateUnusedDatabasesOperation("db", new HashSet<string> { "aaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbb" }, true)));
await Case("modify_conflict_solver", () => Server(new ModifyConflictSolverOperation("db",
    new Dictionary<string, ScriptResolver> { ["Users"] = Resolver("return docs[0];") }, true)));
await Case("modify_conflict_solver_latest", () => Server(new ModifyConflictSolverOperation("db", null, true)));
await Case("configure_revisions_for_conflicts", () => Server(new ConfigureRevisionsForConflictsOperation("db",
    new RevisionsCollectionConfiguration { MinimumRevisionsToKeep = 5, MinimumRevisionAgeToKeep = TimeSpan.FromDays(1), PurgeOnDelete = true })));
await Case("restore_backup", () => Server(new RestoreBackupOperation(new RestoreBackupConfiguration { DatabaseName = "db", BackupLocation = "/backups/db" })));
await Case("restore_backup_node", () => Server(new RestoreBackupOperation(new RestoreBackupConfiguration { DatabaseName = "db", BackupLocation = "/backups/db" }, "B")));
await Case("update_documents_compression", () => Maintenance(new UpdateDocumentsCompressionConfigurationOperation(new DocumentsCompressionConfiguration(true, "Users", "Orders"))));
await Case("configure_postgresql", () => Maintenance(new Raven.Client.Documents.Operations.Integrations.PostgreSQL.ConfigurePostgreSqlOperation(new PostgreSqlConfiguration
{
    Authentication = new PostgreSqlAuthenticationConfiguration { Users = { new PostgreSqlUser { Username = "user", Password = "pass" } } }
})));

// ---------------------------------------------------------------- settings and server-wide configuration
await Case("get_database_settings", () => Maintenance(new GetDatabaseSettingsOperation("db")));
await Case("put_database_settings", () => MaintenanceVoid(new PutDatabaseSettingsOperation("db",
    new Dictionary<string, string> { ["Storage.PrefetchResetThresholdInGb"] = "10", ["Indexing.MapBatchSize"] = "128" })));
await Case("get_server_wide_client_configuration", () => Server(new GetServerWideClientConfigurationOperation()));
await Case("put_server_wide_client_configuration", () => ServerVoid(new PutServerWideClientConfigurationOperation(new ClientConfiguration
{
    MaxNumberOfRequestsPerSession = 50,
    ReadBalanceBehavior = ReadBalanceBehavior.RoundRobin,
    LoadBalanceBehavior = LoadBalanceBehavior.UseSessionContext,
    LoadBalancerContextSeed = 5,
    IdentityPartsSeparator = '-',
})));
await Case("get_server_wide_backup_configurations", () => Server(new GetServerWideBackupConfigurationsOperation()));
await Case("get_server_wide_backup_configuration", () => Server(new GetServerWideBackupConfigurationOperation("Backup w/ name")));
await Case("put_server_wide_backup_configuration", () => Server(new PutServerWideBackupConfigurationOperation(new ServerWideBackupConfiguration
{
    Disabled = false,
    FullBackupFrequency = "0 2 * * 0",
    IncrementalBackupFrequency = "0 2 * * 1",
    LocalSettings = new LocalSettings { FolderPath = "/backups" },
    ExcludedDatabases = new[] { "excluded" },
})));
await Case("get_server_wide_external_replications", () => Server(new GetServerWideExternalReplicationsOperation()));
await Case("get_server_wide_external_replication", () => Server(new GetServerWideExternalReplicationOperation("Replication w/ name")));
await Case("put_server_wide_external_replication", () => Server(new PutServerWideExternalReplicationOperation(new ServerWideExternalReplication
{
    Name = "to backup site",
    MentorNode = "A",
    PinToMentorNode = true,
    DelayReplicationFor = TimeSpan.FromMinutes(5),
    TopologyDiscoveryUrls = new[] { "http://b:8080", "http://c:8080" },
    ExcludedDatabases = new[] { "excluded" },
})));
await Case("delete_server_wide_task", () => ServerVoid(new DeleteServerWideTaskOperation("Backup w/ name", OngoingTaskType.Backup)));
await Case("toggle_server_wide_task_state", () => ServerVoid(new ToggleServerWideTaskStateOperation("Replication w/ name", OngoingTaskType.Replication, true)));
await Case("put_server_wide_analyzers", () => ServerVoid(new PutServerWideAnalyzersOperation(
    new AnalyzerDefinition { Name = "MyAnalyzer", Code = "code 1" },
    new AnalyzerDefinition { Name = "Other", Code = "code 2" })));
await Case("delete_server_wide_analyzer", () => ServerVoid(new DeleteServerWideAnalyzerOperation("My Analyzer")));
await Case("put_server_wide_sorters", () => ServerVoid(new PutServerWideSortersOperation(new SorterDefinition { Name = "MySorter", Code = "code" })));
await Case("delete_server_wide_sorter", () => ServerVoid(new DeleteServerWideSorterOperation("My Sorter")));

// ---------------------------------------------------------------- logs and traffic watch
await Case("get_logs_configuration", () => Server(new GetLogsConfigurationOperation()));
await Case("set_logs_configuration", () => ServerVoid(new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.LogsConfiguration(LogLevel.Info)
{
    Filters = { new LogFilter(LogLevel.Debug, LogLevel.Error, "logger == 'Raven.Server'", LogFilterAction.Ignore) },
    LogFilterDefaultAction = LogFilterAction.Log,
})));
await Case("set_logs_configuration_defaults", () => ServerVoid(new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.LogsConfiguration())));
await Case("set_logs_configuration_persist", () => ServerVoid(new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.LogsConfiguration(LogLevel.Warn), persist: true)));
await Case("set_microsoft_logs_configuration", () => ServerVoid(new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.MicrosoftLogsConfiguration(LogLevel.Error), persist: true)));
await Case("set_admin_logs_configuration", () => ServerVoid(new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.AdminLogsConfiguration(LogLevel.Trace)
{
    Filters = { new LogFilter(LogLevel.Trace, LogLevel.Fatal, "message contains 'x'", LogFilterAction.LogFinal) },
    LogFilterDefaultAction = LogFilterAction.IgnoreFinal,
})));
await Case("get_traffic_watch_configuration", () => Server(new GetTrafficWatchConfigurationOperation()));
await Case("put_traffic_watch_configuration", () => ServerVoid(new PutTrafficWatchConfigurationOperation(new PutTrafficWatchConfigurationOperation.Parameters
{
    TrafficWatchMode = TrafficWatchMode.ToLogFile,
    Databases = new List<string> { "db1", "db2" },
    StatusCodes = new List<int> { 200, 404 },
    MinimumResponseSizeInBytes = new Size(11, SizeUnit.Bytes),
    MinimumRequestSizeInBytes = new Size(22, SizeUnit.Bytes),
    MinimumDurationInMs = 33,
    HttpMethods = new List<string> { "GET", "POST" },
    ChangeTypes = new List<TrafficWatchChangeType> { TrafficWatchChangeType.Queries, TrafficWatchChangeType.Documents },
    CertificateThumbprints = new List<string> { "0123456789ABCDEF" },
    Persist = true,
})));
await Case("put_traffic_watch_configuration_defaults", () => ServerVoid(new PutTrafficWatchConfigurationOperation(new PutTrafficWatchConfigurationOperation.Parameters { TrafficWatchMode = TrafficWatchMode.Off })));

// ---------------------------------------------------------------- certificates
await Case("create_client_certificate", () => Server(new CreateClientCertificateOperation("client 1",
    new Dictionary<string, DatabaseAccess> { ["db1"] = DatabaseAccess.ReadWrite, ["db2"] = DatabaseAccess.Admin, ["db3"] = DatabaseAccess.Read },
    SecurityClearance.ValidUser, "secret")));
await Case("create_client_certificate_no_password", () => Server(new CreateClientCertificateOperation("admin",
    new Dictionary<string, DatabaseAccess>(), SecurityClearance.ClusterAdmin)));
await Case("put_client_certificate", () =>
{
    var pem = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "client.pem"));
    var certificate = System.Security.Cryptography.X509Certificates.X509Certificate2.CreateFromPem(pem);
    var op = new PutClientCertificateOperation("client 2", certificate,
        new Dictionary<string, DatabaseAccess> { ["db1"] = DatabaseAccess.Read }, SecurityClearance.ValidUser);
    return ServerVoid(op);
});
await Case("put_client_certificate_two_factor", () =>
{
    var pem = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "client.pem"));
    var certificate = System.Security.Cryptography.X509Certificates.X509Certificate2.CreateFromPem(pem);
    var op = new PutClientCertificateOperation("client 2", certificate, new Dictionary<string, DatabaseAccess>(), SecurityClearance.Operator)
    {
        TwoFactorAuthenticationKey = "JBSWY3DPEHPK3PXP",
    };
    return ServerVoid(op);
});
await Case("delete_certificate", () => ServerVoid(new DeleteCertificateOperation("0123456789ABCDEF")));
await Case("edit_client_certificate", () => ServerVoid(new EditClientCertificateOperation(new EditClientCertificateOperation.Parameters
{
    Thumbprint = "0123456789ABCDEF",
    Name = "renamed",
    Permissions = new Dictionary<string, DatabaseAccess> { ["db1"] = DatabaseAccess.Admin, ["db2"] = DatabaseAccess.Read },
    Clearance = SecurityClearance.ValidUser,
})));
await Case("edit_client_certificate_disabled", () => ServerVoid(new EditClientCertificateOperation(new EditClientCertificateOperation.Parameters
{
    Thumbprint = "0123456789ABCDEF",
    Name = "renamed",
    Permissions = new Dictionary<string, DatabaseAccess>(),
    Clearance = SecurityClearance.Operator,
    Disabled = true,
})));
await Case("edit_client_certificate_sso", () => ServerVoid(new EditClientCertificateOperation(new EditClientCertificateOperation.Parameters
{
    Thumbprint = "0123456789ABCDEF",
    Name = "sso user",
    Permissions = new Dictionary<string, DatabaseAccess> { ["db1"] = DatabaseAccess.ReadWrite },
    Clearance = SecurityClearance.ValidUser,
    SsoServerPublicKeyPinningHashes = new List<string> { "hash1", "hash2" },
    AllowAnySsoServer = false,
    SsoIdentifiers = new List<SsoIdentifier>
    {
        new SsoIdentifier { Provider = SsoProvider.Google, Identifier = "user@example.com" },
        new SsoIdentifier { Provider = SsoProvider.Microsoft, Identifier = "user", Domain = "corp.example.com" },
    },
})));
await Case("edit_client_certificate_sso_cleared", () => ServerVoid(new EditClientCertificateOperation(new EditClientCertificateOperation.Parameters
{
    Thumbprint = "0123456789ABCDEF",
    Name = "sso user",
    Permissions = new Dictionary<string, DatabaseAccess>(),
    Clearance = SecurityClearance.ValidUser,
    SsoServerPublicKeyPinningHashes = new List<string>(),
    AllowAnySsoServer = true,
    SsoIdentifiers = new List<SsoIdentifier>(),
})));
await Case("get_certificate", () => Server(new GetCertificateOperation("0123456789ABCDEF")));
await Case("get_certificates", () => Server(new GetCertificatesOperation(5, 10)));
await Case("get_certificate_metadata", () => Server(new GetCertificateMetadataOperation("0123456789ABCDEF")));
await Case("get_certificates_metadata", () => Server(new GetCertificatesMetadataOperation()));
await Case("get_certificates_metadata_name", () => Server(new GetCertificatesMetadataOperation("client 1")));
await Case("replace_cluster_certificate", () => ServerVoid(new ReplaceClusterCertificateOperation(new byte[] { 1, 2, 3, 250 }, true)));
await Case("replace_cluster_certificate_later", () => ServerVoid(new ReplaceClusterCertificateOperation(new byte[] { 9 }, false)));

// ---------------------------------------------------------------- server-wide connection strings (7.2)
ServerWideConnectionString RavenServerWide() => new()
{
    ConnectionString = new RavenConnectionString { Name = "swcs/raven", Database = "target", TopologyDiscoveryUrls = new[] { "http://a:8080", "http://b:8080" } },
    ExcludedDatabases = new[] { "excluded1", "excluded2" },
};
ServerWideConnectionString SqlServerWide() => new()
{
    ConnectionString = new SqlConnectionString { Name = "swcs/sql", ConnectionString = "Server=localhost;Database=test;", FactoryName = "Npgsql" },
};
await Case("get_server_wide_connection_strings", () => Server(new GetServerWideConnectionStringsOperation()));
await Case("get_server_wide_connection_strings_named", () => Server(new GetServerWideConnectionStringsOperation("swcs/a b&c", ConnectionStringType.Raven)));
await Case("get_server_wide_connection_strings_name_only", () => Server(new GetServerWideConnectionStringsOperation("swcs/raven", ConnectionStringType.None)));
await Case("get_server_wide_connection_strings_blank_name", () => Server(new GetServerWideConnectionStringsOperation(" ", ConnectionStringType.Raven)));
await Case("put_server_wide_connection_string", () => Server(new PutServerWideConnectionStringOperation(RavenServerWide())));
await Case("put_server_wide_connection_string_sql", () => Server(new PutServerWideConnectionStringOperation(SqlServerWide())));
await Case("put_server_wide_connection_string_snowflake", () => Server(new PutServerWideConnectionStringOperation(new ServerWideConnectionString
{
    ConnectionString = new SnowflakeConnectionString { Name = "swcs/snowflake", ConnectionString = "account=acc;user=usr;" },
    ExcludedDatabases = new[] { "db1" },
})));
await Case("put_server_wide_connection_string_ai", () => Server(new PutServerWideConnectionStringOperation(new ServerWideConnectionString
{
    ConnectionString = new AiConnectionString { Name = "swcs/ai", Identifier = "swcs-ai", ModelType = AiModelType.TextEmbeddings, OllamaSettings = new OllamaSettings("http://localhost:11434", "mxbai-embed-large") },
})));
await Case("put_server_wide_connection_string_empty", () => Server(new PutServerWideConnectionStringOperation(new ServerWideConnectionString())));
await Case("remove_server_wide_connection_string", () => Server(new RemoveServerWideConnectionStringOperation<RavenConnectionString>(new RavenConnectionString { Name = "swcs/a b&c" })));
await Case("remove_server_wide_connection_string_sql", () => Server(new RemoveServerWideConnectionStringOperation<SqlConnectionString>(new SqlConnectionString { Name = "swcs/sql" })));
await Case("remove_server_wide_connection_string_unnamed", () => Server(new RemoveServerWideConnectionStringOperation<RavenConnectionString>(new RavenConnectionString())));

// ---------------------------------------------------------------- database record builder (7.2 additions)
await Case("create_database_with_ai_and_snowflake", () => Server(new CreateDatabaseOperation(b => b.Regular("db")
    .WithConnectionStrings(c => c
        .AddSnowflakeConnectionString(new SnowflakeConnectionString { Name = "snow", ConnectionString = "account=acc;user=usr;" })
        .AddAiConnectionString(new AiConnectionString { Name = "ollama", Identifier = "ollama", ModelType = AiModelType.TextEmbeddings, OllamaSettings = new OllamaSettings("http://localhost:11434", "mxbai-embed-large") }))
    .WithEtls(e => e
        .AddSnowflakeEtl(new SnowflakeEtlConfiguration
        {
            Name = "to snowflake",
            ConnectionStringName = "snow",
            SnowflakeTables = new List<SnowflakeEtlTable> { new SnowflakeEtlTable { TableName = "Orders", DocumentIdColumn = "Id" } },
            Transforms = new List<Transformation> { new Transformation { Name = "orders", Collections = new List<string> { "Orders" }, Script = "loadToOrders({ Total: this.Total });" } },
        })
        .AddEmbeddingsGeneration(new EmbeddingsGenerationConfiguration
        {
            Name = "embeddings",
            Identifier = "embeddings",
            ConnectionStringName = "ollama",
            Collection = "Products",
            EmbeddingsPathConfigurations = new List<EmbeddingPathConfiguration> { new EmbeddingPathConfiguration { Path = "Name", ChunkingOptions = new ChunkingOptions { ChunkingMethod = ChunkingMethod.PlainTextSplit, MaxTokensPerChunk = 256 } } },
            ChunkingOptionsForQuerying = new ChunkingOptions { ChunkingMethod = ChunkingMethod.PlainTextSplit, MaxTokensPerChunk = 256 },
        })))));

// ---------------------------------------------------------------- migration
await Case("offline_migration", () => Server(new OfflineMigrationOperation(new OfflineMigrationConfiguration("/data/old", "/tools/Raven.StorageExporter.exe", new DatabaseRecord("migrated"))
{
    BatchSize = 100,
    IsCompressed = true,
    Timeout = TimeSpan.FromMinutes(10),
})));

// ---------------------------------------------------------------- cluster commands
await Case("add_cluster_node", () => Construct("Raven.Client.ServerWide.Commands.Cluster.AddClusterNodeCommand", "http://c:8080/a b", null, false));
await Case("add_cluster_node_watcher", () => Construct("Raven.Client.ServerWide.Commands.Cluster.AddClusterNodeCommand", "http://d:8080", "D", true));
await Case("remove_cluster_node", () => Construct("Raven.Client.ServerWide.Commands.Cluster.RemoveClusterNodeCommand", "C"));
await Case("promote_cluster_node", () => Construct("Raven.Client.ServerWide.Commands.Cluster.PromoteClusterNodeCommand", "C"));
await Case("demote_cluster_node", () => Construct("Raven.Client.ServerWide.Commands.Cluster.DemoteClusterNodeCommand", "C"));
await Case("is_database_loaded", () => new IsDatabaseLoadedCommand());
await Case("put_secret_key", () => new PutSecretKeyCommand("db", "c2VjcmV0"));
await Case("put_secret_key_overwrite", () => new PutSecretKeyCommand("db", "c2VjcmV0", overwrite: true));
await Case("wait_for_raft_index", () => new WaitForRaftIndexCommand(42));
await Case("wait_for_raft_index_node", () => new WaitForRaftIndexCommand(42, "B"));
await Case("get_raw_stream_result", () => new GetRawStreamResultCommand("/admin/debug/info-package"));
await Case("get_raw_stream_result_relative", () => new GetRawStreamResultCommand("debug/routes", new MemoryStream(Encoding.UTF8.GetBytes("payload")), HttpMethod.Post));

// ---------------------------------------------------------------- sharding
await Case("add_database_shard", () => Server(new AddDatabaseShardOperation("db")));
await Case("add_database_shard_number", () => Server(new AddDatabaseShardOperation("db", shardNumber: 3, dynamicNodeDistribution: true)));
await Case("add_database_shard_nodes", () => Server(new AddDatabaseShardOperation("db", new[] { "A", "B c" }, shardNumber: 2)));
await Case("add_database_shard_replication_factor", () => Server(new AddDatabaseShardOperation("db", replicationFactor: 2, shardNumber: null, dynamicNodeDistribution: false)));
await Case("add_node_to_orchestrator_topology", () => Server(new AddNodeToOrchestratorTopologyOperation("db")));
await Case("add_node_to_orchestrator_topology_node", () => Server(new AddNodeToOrchestratorTopologyOperation("db", "B")));
await Case("remove_node_from_orchestrator_topology", () => Server(new RemoveNodeFromOrchestratorTopologyOperation("db", "B")));
await Case("add_prefixed_sharding_setting", () => MaintenanceVoid(new AddPrefixedShardingSettingOperation(new PrefixedShardingSetting("users/") { Shards = new List<int> { 0, 2 } })));
await Case("update_prefixed_sharding_setting", () => MaintenanceVoid(new UpdatePrefixedShardingSettingOperation(new PrefixedShardingSetting { Prefix = "users/", Shards = new List<int> { 1 } })));
await Case("delete_prefixed_sharding_setting", () => MaintenanceVoid(new DeletePrefixedShardingSettingOperation("users/")));
await Case("create_sharded_database", () => Server(new CreateDatabaseOperation(b => b.Sharded("db", t => t
    .Orchestrator(o => o.AddNode("A").AddNode("B"))
    .AddShard(0, s => s.AddNode("A"))
    .AddShard(1, new DatabaseTopology { Members = { "B" } })
    .AddShard(2, s => s.AddNode("A").AddNode("B").EnableDynamicNodesDistribution())))));
await Case("create_sharded_database_prefixed", () =>
{
    var record = new DatabaseRecord("db")
    {
        Sharding = new ShardingConfiguration
        {
            Shards = new Dictionary<int, DatabaseTopology> { [0] = new DatabaseTopology(), [1] = new DatabaseTopology() },
            Prefixed = new List<PrefixedShardingSetting> { new PrefixedShardingSetting("users/") { Shards = new List<int> { 1 } } },
        },
    };
    return Server(new CreateDatabaseOperation(record));
});

// ---------------------------------------------------------------- write
var jsonOptions = new JsonSerializerOptions
{
    WriteIndented = true,
    Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
};
var noBom = new UTF8Encoding(false);
var text = results.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n";
File.WriteAllText(Path.Combine(outDir, "requests.json"), text, noBom);

// Records and DTOs exactly as C# serializes them.
var defaultConventions = (DocumentConventions)typeof(DocumentConventions).GetField("Default", BindingFlags.NonPublic | BindingFlags.Static)!.GetValue(null)!;
var converter = defaultConventions.Serialization.DefaultConverter;
void WriteDto(string file, object value)
{
    using var json = converter.ToBlittable(value, ctx);
    File.WriteAllText(Path.Combine(outDir, file), json.ToString(), noBom);
}

var sharded = new DatabaseRecord("db")
{
    Sharding = new ShardingConfiguration
    {
        Orchestrator = new OrchestratorConfiguration { Topology = new OrchestratorTopology { Members = { "A" } } },
        Shards = new Dictionary<int, DatabaseTopology> { [0] = new DatabaseTopology { Members = { "A" } }, [1] = new DatabaseTopology { Members = { "A" } } },
        BucketRanges = new List<ShardBucketRange> { new ShardBucketRange { BucketRangeStart = 0, ShardNumber = 0 }, new ShardBucketRange { BucketRangeStart = 524288, ShardNumber = 1 } },
        Prefixed = new List<PrefixedShardingSetting> { new PrefixedShardingSetting("users/") { Shards = new List<int> { 1 } } },
        BucketMigrations = new Dictionary<int, ShardBucketMigration>
        {
            [5] = new ShardBucketMigration { Bucket = 5, SourceShard = 0, DestinationShard = 1, MigrationIndex = 9, Status = MigrationStatus.Moving, MentorNode = "A" },
        },
        MigrationCutOffIndex = 3,
        DatabaseId = "dbid",
    },
    ConflictSolverConfig = new ConflictSolver { ResolveToLatest = true, ResolveByCollection = new Dictionary<string, ScriptResolver> { ["Users"] = Resolver("return docs[0];") } },
    Integrations = new IntegrationConfigurations
    {
        PostgreSql = new PostgreSqlConfiguration
        {
            Authentication = new PostgreSqlAuthenticationConfiguration { Users = { new PostgreSqlUser { Username = "user", Password = "pass" } } },
        },
    },
};
WriteDto("database_record_sharded.json", sharded);
WriteDto("certificate_definition.json", new CertificateDefinition
{
    Name = "cert",
    Certificate = "MIIB",
    Password = "pw",
    SecurityClearance = SecurityClearance.Operator,
    Thumbprint = "ABC",
    NotAfter = fixedTime,
    NotBefore = fixedTime,
    Permissions = { ["db"] = DatabaseAccess.Admin },
    CollectionSecondaryKeys = { "B" },
    CollectionPrimaryKey = "A",
    PublicKeyPinningHash = "hash",
    Disabled = true,
    Usage = CertificateUsage.SsoClient,
    SsoServerPublicKeyPinningHashes = { "sso-hash" },
    AllowAnySsoServer = true,
    SsoIdentifiers = { new SsoIdentifier { Provider = SsoProvider.Github, Identifier = "octocat" }, new SsoIdentifier { Provider = SsoProvider.Windows, Identifier = "user", Domain = "CORP" } },
});
WriteDto("server_wide_external_replication.json", new ServerWideExternalReplication
{
    Disabled = true,
    TaskId = 5,
    Name = "r",
    MentorNode = "A",
    DelayReplicationFor = TimeSpan.FromSeconds(90),
    TopologyDiscoveryUrls = new[] { "http://a" },
    ExcludedDatabases = new[] { "x" },
});
WriteDto("offline_migration_configuration.json", new OfflineMigrationConfiguration("/data", "/tools", new DatabaseRecord("m"))
{
    OutputFilePath = "/out",
    BatchSize = 1,
    IsRavenFs = true,
    IsCompressed = true,
    JournalsPath = "/j",
    LogFileSize = 2,
    MaxVerPages = 3,
    EncryptionKey = "key",
    EncryptionAlgorithm = "alg",
    EncryptionKeyBitsSize = 256,
    Timeout = TimeSpan.FromSeconds(5),
});

void WriteDynamic(string file, Sparrow.Json.Parsing.DynamicJsonValue value)
{
    using var json = ctx.ReadObject(value, file);
    File.WriteAllText(Path.Combine(outDir, file), json.ToString(), noBom);
}
WriteDynamic("server_wide_connection_string.json", RavenServerWide().ToJson());
WriteDynamic("server_wide_connection_string_sql.json", SqlServerWide().ToJson());

Console.WriteLine($"wrote {results.Count} cases");
