// Generates requests.json, database_record_default.json and database_record_full.json in
// this directory from RavenDB.Client (the version in FixtureGen.csproj): each case builds the
// C# command and records its method, URL, headers, body and properties. The document
// operations of Phase 4b write one file per area (requests_<area>.json, see Area below). Run
// `dotnet run -- <output directory>` (.NET 8 SDK or later). The files in responses/ were
// captured with curl from a server of the same version; responses/headers.txt lists the
// requests. Regenerate both when the upstream pin moves.

using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Microsoft.AspNetCore.JsonPatch;
using Raven.Client.Documents.Commands;
using Raven.Client.Documents.Commands.Batches;
using Raven.Client.Documents.Conventions;
using Raven.Client.Documents.Operations;
using Raven.Client.Documents.Operations.Attachments;
using Raven.Client;
using Raven.Client.Documents.Attachments;
using Raven.Client.Documents.Operations.Attachments.Remote;
using Raven.Client.Documents.Operations.CompareExchange;
using Raven.Client.Documents.Operations.Counters;
using Raven.Client.Documents.Operations.DataArchival;
using Raven.Client.Documents.Operations.Expiration;
using Raven.Client.Documents.Operations.Identities;
using Raven.Client.Documents.Operations.Refresh;
using Raven.Client.Documents.Operations.Revisions;
using Raven.Client.Documents.Operations.TimeSeries;
using Raven.Client.Documents.Operations.TransactionsRecording;
using Raven.Client.Documents.Queries;
using Raven.Client.Documents.Session;
using Raven.Client.Http;
using Sparrow;
using Raven.Client.ServerWide;
using Raven.Client.ServerWide.Operations;
using Sparrow.Json;
using Sparrow.Json.Parsing;

var outDir = args.Length > 0 ? args[0] : "out";
Directory.CreateDirectory(outDir);

var conventions = new DocumentConventions { UseHttpCompression = false };
using var ctx = JsonOperationContext.ShortTermSingleUse();
var legacy = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };
var atomic = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };
atomic.UpdateServerVersion("6.2");

var clientAsm = typeof(DocumentConventions).Assembly;
const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

var results = new JsonObject();
var current = results;
var areaFiles = new List<(string File, JsonObject Cases)>();

// Starts an area whose cases go to their own file.
void Area(string file)
{
    current = new JsonObject();
    areaFiles.Add((file, current));
}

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

AbstractTimeSeriesRange WithFields(object target, params (string, object)[] fields)
{
    foreach (var (n, v) in fields)
    {
        FieldInfo? f = null;
        for (var t = target.GetType(); t != null && f == null; t = t.BaseType)
            f = t.GetField(n, All | BindingFlags.DeclaredOnly);
        f!.SetValue(target, v);
    }
    return (AbstractTimeSeriesRange)target;
}

async Task Case(string name, Func<object> make, bool useAtomic = false, string? note = null, bool hexBody = false)
{
    var node = useAtomic ? atomic : legacy;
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
        {
            // A body with a compressed part is binary: it is recorded as hex.
            body = hexBody
                ? Convert.ToHexString(await request.Content.ReadAsByteArrayAsync())
                : await request.Content.ReadAsStringAsync();
        }

        var headers = new JsonObject();
        foreach (var h in request.Headers)
            headers[h.Key] = string.Join(", ", h.Value);
        if (request.Content != null)
            foreach (var h in request.Content.Headers)
                headers[h.Key] = string.Join(", ", h.Value);

        // Multipart: replace the random boundary with a fixed literal.
        if (request.Content is MultipartContent)
        {
            var ct = request.Content.Headers.ContentType!;
            var boundary = ct.Parameters.First(p => p.Name == "boundary").Value!.Trim('"');
            foreach (var key in headers.Select(kv => kv.Key).ToList())
                headers[key] = headers[key]!.GetValue<string>().Replace(boundary, "BOUNDARY");
            body = hexBody
                ? body?.Replace(Convert.ToHexString(Encoding.ASCII.GetBytes(boundary)), Convert.ToHexString(Encoding.ASCII.GetBytes("BOUNDARY")))
                : body?.Replace(boundary, "BOUNDARY");
        }

        entry["method"] = request.Method.Method;
        entry["url"] = url;
        entry["headers"] = headers;
        entry[hexBody ? "body_hex" : "body"] = body;
        entry["is_read_request"] = (bool)GetProp(command, "IsReadRequest")!;
        entry["response_type"] = GetProp(command, "ResponseType")!.ToString();
        entry["selected_node_tag"] = (string?)GetProp(command, "SelectedNodeTag");
        var timeout = (TimeSpan?)GetProp(command, "Timeout");
        entry["timeout"] = timeout?.ToString("c");
        entry["raft"] = command.GetType().GetInterfaces().Any(i => i.FullName == "Raven.Client.Http.IRaftCommand");
        if (note != null)
            entry["note"] = note;
    }
    catch (Exception e)
    {
        entry = new JsonObject { ["error"] = $"{e.GetType().Name}: {e.Message}" };
        if (note != null)
            entry["note"] = note;
        Console.Error.WriteLine($"{name}: {e}");
    }
    current[name] = entry;
}

DynamicJsonValue Djv(params (string, object?)[] props)
{
    var d = new DynamicJsonValue();
    foreach (var (k, v) in props)
        d[k] = v;
    return d;
}

var utc = DateTimeKind.Utc;

// ---------------------------------------------------------------- documents
await Case("get_documents_by_id", () => new GetDocumentsCommand(conventions, "users/1 é", new[] { "Address.City", "Friends[]" }, metadataOnly: true));
await Case("get_documents_by_id_plain", () => new GetDocumentsCommand(conventions, "users/1", null, false));
await Case("get_documents_by_ids", () => new GetDocumentsCommand(conventions, new[] { "users/1", "users/2", "users/1", "a b/ü" }, new[] { "Company" }, false));
await Case("get_documents_by_ids_long", () => new GetDocumentsCommand(conventions,
    Enumerable.Range(0, 120).Select(i => $"users/{i}-A").Append("users/0-A").ToArray(), null, false));
await Case("get_documents_by_ids_1023", () => new GetDocumentsCommand(conventions, new[] { new string('a', 1023) }, null, false));
await Case("get_documents_by_ids_1024", () => new GetDocumentsCommand(conventions, new[] { new string('a', 1024) }, null, false));
await Case("get_documents_by_ids_unicode_long", () => new GetDocumentsCommand(conventions,
    Enumerable.Range(0, 60).Select(i => $"użytkownicy/{i}-ż").ToArray(), null, false));
await Case("get_documents_by_ids_with_includes", () => new GetDocumentsCommand(conventions, new[] { "users/1" }, new[] { "Company" },
    counterIncludes: new[] { "likes", "dis likes" },
    revisionsIncludesByChangeVector: new[] { "A:1-x" },
    revisionIncludeByDateTimeBefore: new DateTime(2024, 1, 2, 3, 4, 5, utc).AddTicks(1234567),
    timeSeriesIncludes: null,
    compareExchangeValueIncludes: new[] { "key/1" },
    metadataOnly: true));
await Case("get_documents_by_ids_all_counters", () => new GetDocumentsCommand(conventions, new[] { "users/1" }, null,
    includeAllCounters: true, timeSeriesIncludes: null, compareExchangeValueIncludes: null, metadataOnly: false));
await Case("get_documents_by_ids_time_series", () => new GetDocumentsCommand(conventions, new[] { "users/1" }, null,
    counterIncludes: null,
    timeSeriesIncludes: new AbstractTimeSeriesRange[]
    {
        new TimeSeriesRange { Name = "Heart Rate", From = new DateTime(2024, 1, 1, 0, 0, 0, utc), To = null },
        WithFields(Construct("Raven.Client.Documents.Operations.TimeSeries.TimeSeriesTimeRange"),
            ("Name", "BloodPressure"), ("Time", TimeValue.FromMinutes(5)), ("Type", TimeSeriesRangeType.Last)),
        WithFields(Construct("Raven.Client.Documents.Operations.TimeSeries.TimeSeriesCountRange"),
            ("Name", "Temperature"), ("Count", 3), ("Type", TimeSeriesRangeType.Last)),
    },
    compareExchangeValueIncludes: null,
    metadataOnly: false));
await Case("get_documents_starts_with", () => new GetDocumentsCommand(conventions, "users/", "users/5", "j*|k?", "x*", 10, 25, true));
await Case("get_documents_starts_with_only", () => new GetDocumentsCommand(conventions, "users/", null, null, null, 0, 25, false));
await Case("get_documents_paging", () => new GetDocumentsCommand(0, 25));
await Case("get_documents_cluster_wide", () =>
{
    var cmd = new GetDocumentsCommand(conventions, "users/1", null, false);
    typeof(GetDocumentsCommand).GetMethod("SetTransactionMode", All)!.Invoke(cmd, new object[] { TransactionMode.ClusterWide });
    return cmd;
});
await Case("head_document", () => new HeadDocumentCommand("users/1", "A:1-x"));
await Case("head_document_no_change_vector", () => new HeadDocumentCommand("users/1 é", null));
await Case("conditional_get_documents", () => new ConditionalGetDocumentsCommand("users/1 é", "A:1-x"));
await Case("put_document", () => new PutDocumentCommand(conventions, "users/1 ü", "A:1-x", ctx.ReadObject(Djv(("Name", "Marcin")), "doc")));
await Case("delete_document", () => new DeleteDocumentCommand("users/1 ü", "A:1-x"));
await Case("next_identity_for", () => new NextIdentityForCommand("users|/ é"));
await Case("seed_identity_for", () => new SeedIdentityForCommand("users", 5, false));
await Case("seed_identity_for_forced", () => new SeedIdentityForCommand("users", 5, true));
await Case("get_next_operation_id", () => new GetNextOperationIdCommand());
await Case("kill_operation", () => new KillOperationCommand(5, "A"));
await Case("get_operation_state", () => new GetOperationStateOperation(5, "A").GetCommand(conventions, ctx));
await Case("get_server_wide_operation_state", () => new GetServerWideOperationStateOperation(5).GetCommand(conventions, ctx));
await Case("get_statistics", () => new GetStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_statistics_debug", () =>
{
    var op = (GetStatisticsOperation)Activator.CreateInstance(typeof(GetStatisticsOperation), All, null, new object?[] { "failure=check", "A" }, null)!;
    return op.GetCommand(conventions, ctx);
});
await Case("get_identities", () => new GetIdentitiesOperation().GetCommand(conventions, ctx));

// ---------------------------------------------------------------- batches
SingleNodeBatchCommand Batch(BatchOptions? options, params ICommandData[] commands) =>
    new SingleNodeBatchCommand(conventions, commands.ToList(), options);

await Case("batch_put", () => Batch(null, new PutCommandData("users/1", null, Djv(("Name", "John"), ("Age", 30)))));
await Case("batch_put_full_legacy", () => Batch(null,
    new PutCommandData("users/1", "A:1-x", "A:0-y", Djv(("Name", "John")), ForceRevisionStrategy.Before)));
await Case("batch_put_full_atomic", () => Batch(null,
    new PutCommandData("users/1", "A:1-x", "A:0-y", Djv(("Name", "John")), ForceRevisionStrategy.Before)), useAtomic: true);
await Case("batch_delete_legacy", () => Batch(null, new DeleteCommandData("users/2", "A:1-x")));
await Case("batch_delete_atomic", () => Batch(null, new DeleteCommandData("users/2", "A:1-x")), useAtomic: true);
await Case("batch_delete_prefixed", () => Batch(null, new DeletePrefixedCommandData("orders/")));
await Case("batch_patch", () => Batch(null,
    new PatchCommandData("users/3", "A:3-z",
        new PatchRequest
        {
            Script = "this.Name = args.name;",
            Values =
            {
                ["name"] = "Jane",
                ["tags"] = new[] { "a", "b" },
                ["n"] = 5,
                ["d"] = 1.5,
                ["nothing"] = null,
            },
        },
        new PatchRequest { Script = "this.Name = 'x'" })
    {
        CreateIfMissing = ctx.ReadObject(Djv(("Name", "Created")), "c"),
    }));
await Case("batch_patch_simple", () => Batch(null, new PatchCommandData("users/3", null, new PatchRequest { Script = "this.X = 1" })));
await Case("batch_batch_patch", () => Batch(null,
    new BatchPatchCommandData(new List<(string, string)> { ("users/1", null!), ("users/2", "A:2-x") }, new PatchRequest { Script = "this.X = 1" }, null)));
await Case("batch_copy_attachment", () => Batch(null, new CopyAttachmentCommandData("users/1", "photo.png", "users/2", "copy.png", "A:1-x")));
await Case("batch_move_attachment", () => Batch(null, new MoveAttachmentCommandData("users/1", "photo.png", "users/2", "moved.png", null)));
await Case("batch_delete_attachment", () => Batch(null, new DeleteAttachmentCommandData("users/1", "photo.png", null)));
await Case("batch_put_attachment", () => Batch(null,
    new PutAttachmentCommandData("users/1", "photo.png", new MemoryStream(new byte[] { 1, 2, 3, 4 }), "image/png", null)));
await Case("batch_put_attachments", () => Batch(null,
    new PutCommandData("users/1", null, Djv(("Name", "John"))),
    new PutAttachmentCommandData("users/1", "photo.png", new MemoryStream(new byte[] { 1, 2, 3, 4 }), "image/png", null),
    new PutAttachmentCommandData("users/1", "notes.txt", new MemoryStream(Encoding.UTF8.GetBytes("hello")), null, "A:5-q")),
    note: "First command: PutCommandData(\"users/1\", null, {Name: \"John\"})");
await Case("batch_counters", () => Batch(null,
    new CountersBatchCommandData("users/1", new List<CounterOperation>
    {
        new CounterOperation { Type = CounterOperationType.Increment, CounterName = "likes", Delta = 5 },
        new CounterOperation { Type = CounterOperationType.Delete, CounterName = "dislikes" },
    })));
await Case("batch_time_series", () => Batch(null,
    new TimeSeriesBatchCommandData("users/1", "Heartrate",
        appends: new List<TimeSeriesOperation.AppendOperation>
        {
            new() { Timestamp = new DateTime(2024, 1, 1, 0, 0, 1, utc), Values = new[] { 61d } },
            new() { Timestamp = new DateTime(2024, 1, 1, 0, 0, 0, utc).AddTicks(1234567), Values = new[] { 59d, 60.5 }, Tag = "watches/fitbit" },
        },
        deletes: new List<TimeSeriesOperation.DeleteOperation>
        {
            new() { From = new DateTime(2024, 1, 1, 0, 0, 0, utc), To = null },
        })));
await Case("batch_incremental_time_series", () => Batch(null,
    new IncrementalTimeSeriesBatchCommandData("users/1", "INC:Downloads", new List<TimeSeriesOperation.IncrementOperation>
    {
        new() { Timestamp = new DateTime(2024, 1, 1, 0, 0, 0, utc), Values = new[] { 1d } },
        new() { Timestamp = new DateTime(2024, 1, 1, 0, 0, 0, utc), Values = new[] { 2d } },
    })));
await Case("batch_copy_time_series", () => Batch(null,
    (ICommandData)Construct("Raven.Client.Documents.Commands.Batches.CopyTimeSeriesCommandData",
        "users/1", "Heartrate", "users/2", "Heartrate2", (DateTime?)new DateTime(2024, 1, 1, 0, 0, 0, utc), null)));
await Case("batch_put_compare_exchange", () => Batch(null,
    new PutCompareExchangeCommandData("emails/a@b.c", ctx.ReadObject(Djv(("Object", "users/1")), "v"), 0)));
await Case("batch_delete_compare_exchange", () => Batch(null, new DeleteCompareExchangeCommandData("emails/a@b.c", 5)));
await Case("batch_force_revision", () => Batch(null, new ForceRevisionCommandData("users/1")));
await Case("batch_json_patch", () => Batch(null, new JsonPatchCommandData("users/1", new JsonPatchDocument().Add("/Name", "x").Remove("/Age"))));
// New in 7.2: remote attachment parameters, SkipOverwriteIfUnchanged and BatchTrackChanges.
await Case("batch_put_attachment_remote", () => Batch(null,
    new PutAttachmentCommandData("users/1", "photo.png", new MemoryStream(new byte[] { 1, 2, 3, 4 }), "image/png", null,
        new RemoteAttachmentParameters("my-s3", new DateTime(2025, 1, 2, 3, 4, 5, utc).AddTicks(1234567)))));
await Case("batch_put_skip_overwrite_if_unchanged", () =>
{
    var put = new PutCommandData("users/1", null, Djv(("Name", "John")));
    typeof(PutCommandDataBase<DynamicJsonValue>).GetProperty("SkipOverwriteIfUnchanged", All)!.SetValue(put, true);
    return Batch(null, put);
});
await Case("batch_track_changes", () => Batch(null,
    new PutCommandData("users/1", null, Djv(("Name", "John"))),
    (ICommandData)Construct("Raven.Client.Documents.Commands.Batches.BatchTrackChangesCommandData",
        new Dictionary<string, string> { ["users/1"] = "A:1-x", ["users/2"] = "A:2-y", ["users/3"] = "A:3-z" },
        new HashSet<string> { "users/2" })));
await Case("batch_options", () => Batch(new BatchOptions
{
    RequestTimeout = TimeSpan.FromSeconds(30),
    ReplicationOptions = new ReplicationBatchOptions
    {
        WaitForReplicas = true,
        NumberOfReplicasToWaitFor = 2,
        WaitForReplicasTimeout = TimeSpan.FromSeconds(30),
        Majority = false,
        ThrowOnTimeoutInWaitForReplicas = true,
    },
    IndexOptions = new IndexBatchOptions
    {
        WaitForIndexes = true,
        WaitForIndexesTimeout = TimeSpan.FromSeconds(15),
        ThrowOnTimeoutInWaitForIndexes = false,
        WaitForSpecificIndexes = new[] { "Users/ByName", "Orders Totals" },
    },
    ShardedOptions = new ShardedBatchOptions { BatchBehavior = ShardedBatchBehavior.NonTransactionalMultiBucket },
}, new ForceRevisionCommandData("users/1")));
await Case("batch_options_majority", () => Batch(new BatchOptions
{
    ReplicationOptions = new ReplicationBatchOptions
    {
        WaitForReplicas = true,
        Majority = true,
        WaitForReplicasTimeout = TimeSpan.FromMinutes(1) + TimeSpan.FromMilliseconds(500),
        ThrowOnTimeoutInWaitForReplicas = false,
    },
}, new ForceRevisionCommandData("users/1")));
await Case("batch_options_indexes_days", () => Batch(new BatchOptions
{
    IndexOptions = new IndexBatchOptions
    {
        WaitForIndexes = true,
        WaitForIndexesTimeout = new TimeSpan(1, 2, 0, 0),
        ThrowOnTimeoutInWaitForIndexes = true,
    },
    ShardedOptions = new ShardedBatchOptions { BatchBehavior = ShardedBatchBehavior.Default },
}, new ForceRevisionCommandData("users/1")));
// The constructor that takes a TransactionMode is protected in RavenDB.Client 7.2.
await Case("batch_transaction_mode", () => Construct("Raven.Client.Documents.Commands.Batches.SingleNodeBatchCommand", conventions,
    new List<ICommandData> { new PutCommandData("users/1", null, Djv(("Name", "John"))) }, null, TransactionMode.ClusterWide));
await Case("batch_cluster_wide", () => Construct("Raven.Client.Documents.Commands.Batches.ClusterWideBatchCommand",
    conventions,
    new List<ICommandData>
    {
        new PutCommandData("users/1", null, Djv(("Name", "John"))),
        new PutCompareExchangeCommandData("emails/a@b.c", ctx.ReadObject(Djv(("Object", "users/1")), "v"), 0),
    },
    null, (bool?)true));
await Case("batch_cluster_wide_default", () => Construct("Raven.Client.Documents.Commands.Batches.ClusterWideBatchCommand",
    conventions,
    new List<ICommandData>
    {
        new PutCommandData("users/1", null, Djv(("Name", "John"))),
        new PutCompareExchangeCommandData("emails/a@b.c", ctx.ReadObject(Djv(("Object", "users/1")), "v"), 0),
    },
    null, null), useAtomic: true);

// ---------------------------------------------------------------- server operations
await Case("create_database", () => new CreateDatabaseOperation(new DatabaseRecord("db")).GetCommand(conventions, ctx));
await Case("create_database_replication_factor", () => new CreateDatabaseOperation(new DatabaseRecord("db")
{
    Settings = { ["Indexing.MapBatchSize"] = "1" },
    Topology = new DatabaseTopology { Members = { "A" } },
}, 3).GetCommand(conventions, ctx));
await Case("create_database_builder", () => new CreateDatabaseOperation(b => b.Regular("db")
    .WithTopology(t => t.AddNode("A").AddNode("B").EnableDynamicNodesDistribution())
    .Encrypted()
    .WithLockMode(DatabaseLockMode.PreventDeletesError)
    .WithSettings(new Dictionary<string, string> { ["a"] = "b" })
    .Disabled()).GetCommand(conventions, ctx));
await Case("create_database_builder_replication_factor", () => new CreateDatabaseOperation(b => b.Regular("db").WithReplicationFactor(2)).GetCommand(conventions, ctx));
await Case("delete_databases", () => new DeleteDatabasesOperation("db", true, "A", TimeSpan.FromSeconds(30)).GetCommand(conventions, ctx));
await Case("delete_databases_parameters", () => new DeleteDatabasesOperation(new DeleteDatabasesOperation.Parameters
{
    DatabaseNames = new[] { "a", "b" },
    HardDelete = false,
}).GetCommand(conventions, ctx));
await Case("get_database_record", () => new GetDatabaseRecordOperation("db").GetCommand(conventions, ctx));
await Case("get_build_number", () => new GetBuildNumberOperation().GetCommand(conventions, ctx));
await Case("get_database_names", () => new GetDatabaseNamesOperation(0, 25).GetCommand(conventions, ctx));
await Case("compact_database", () => new CompactDatabaseOperation(new CompactSettings
{
    DatabaseName = "db",
    Documents = true,
    Indexes = new[] { "Users/ByName" },
    SkipOptimizeIndexes = false,
}).GetCommand(conventions, ctx));

// ---------------------------------------------------------------- document operations
await Case("delete_by_query", () => new DeleteByQueryOperation("from Users").GetCommand(null, conventions, ctx, null));
await Case("delete_by_query_options", () => new DeleteByQueryOperation(new IndexQuery
{
    Query = "from Users where Name = $name",
    QueryParameters = new Parameters { ["name"] = "John" },
}, new QueryOperationOptions
{
    AllowStale = true,
    MaxOpsPerSecond = 100,
    RetrieveDetails = true,
    StaleTimeout = TimeSpan.FromSeconds(10),
}).GetCommand(null, conventions, ctx, null));
await Case("patch_by_query", () => new PatchByQueryOperation("from Users update { this.X = 1 }").GetCommand(null, conventions, ctx, null));

// ================================================================ Phase 4b: document operations
// One file per area, so each area's cases can be regenerated and reviewed apart.

// ---------------------------------------------------------------- attachments
Area("requests_attachments.json");
MemoryStream Text(string text) => new MemoryStream(Encoding.UTF8.GetBytes(text));
await Case("put_attachment", () => new PutAttachmentOperation("users/1 é", "photo #1.png", Text("hello"), "image/png", changeVector: "A:1-x").GetCommand(null, conventions, ctx, null));
// 7.2: remote attachment parameters and StoreAttachmentParameters.
var remoteAt = new DateTime(2026, 1, 2, 3, 4, 5, utc).AddTicks(1234567);
await Case("put_attachment_remote", () => new PutAttachmentOperation("users/1", "a.png", Text("x"), null, new RemoteAttachmentParameters("S3 Test&1", remoteAt)).GetCommand(null, conventions, ctx, null));
await Case("put_attachment_store_parameters", () => new PutAttachmentOperation("users/1 é", new StoreAttachmentParameters("doc #1.pdf", Text("pdf"))
{
    ContentType = "application/pdf",
    ChangeVector = "A:2-y",
    RemoteParameters = new RemoteAttachmentParameters("Azure", remoteAt),
}).GetCommand(null, conventions, ctx, null));
await Case("put_attachment_store_parameters_plain", () => new PutAttachmentOperation("users/1", new StoreAttachmentParameters("a.txt", Text("abc"))).GetCommand(null, conventions, ctx, null));
await Case("store_attachment_parameters_blank_name", () => new PutAttachmentOperation("users/1", new StoreAttachmentParameters(" ", Text("abc"))).GetCommand(null, conventions, ctx, null));
await Case("delete_attachments", () => new DeleteAttachmentsOperation(new[] { new AttachmentRequest("users/1", "a.txt"), new AttachmentRequest("users/2 é", "b \"q\".png") }).GetCommand(null, conventions, ctx, null));
await Case("delete_attachments_empty", () => new DeleteAttachmentsOperation(Array.Empty<AttachmentRequest>()).GetCommand(null, conventions, ctx, null));
RemoteAttachmentsS3Settings S3(string bucket) => new RemoteAttachmentsS3Settings { BucketName = bucket, AwsAccessKey = "access", AwsSecretKey = "secret", AwsRegionName = "us-east-1" };
await Case("configure_remote_attachments", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration
{
    Destinations =
    {
        ["S3-Users"] = new RemoteAttachmentsDestinationConfiguration
        {
            S3Settings = new RemoteAttachmentsS3Settings
            {
                BucketName = "bucket",
                AwsAccessKey = "access",
                AwsSecretKey = "secret",
                AwsSessionToken = "token",
                AwsRegionName = "eu-west-1",
                RemoteFolderName = "folder/sub",
                CustomServerUrl = "http://localhost:9000",
                ForcePathStyle = true,
                DisableChecksumValidation = true,
                StorageClass = Raven.Client.Documents.Operations.Backups.S3StorageClass.GlacierInstantRetrieval,
            },
        },
        ["Azure"] = new RemoteAttachmentsDestinationConfiguration
        {
            Disabled = true,
            AzureSettings = new RemoteAttachmentsAzureSettings
            {
                StorageContainer = "container",
                RemoteFolderName = "folder",
                AccountName = "account",
                AccountKey = "key",
                SasToken = "sas",
            },
        },
    },
    CheckFrequencyInSec = 300,
    MaxItemsToProcess = 1000,
    ConcurrentUploads = 5,
    Disabled = false,
}).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_minimal", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration
{
    Destinations = { ["s3"] = new RemoteAttachmentsDestinationConfiguration { S3Settings = S3("b") } },
}).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_empty", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration { Disabled = true }).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_no_uploader", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration
{
    Destinations = { ["x"] = new RemoteAttachmentsDestinationConfiguration { S3Settings = new RemoteAttachmentsS3Settings { BucketName = " " } } },
}).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_two_uploaders", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration
{
    Destinations = { ["x"] = new RemoteAttachmentsDestinationConfiguration { S3Settings = S3("b"), AzureSettings = new RemoteAttachmentsAzureSettings { StorageContainer = "c" } } },
}).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_bad_frequency", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration { CheckFrequencyInSec = 0 }).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_bad_max_items", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration { MaxItemsToProcess = -1 }).GetCommand(conventions, ctx));
await Case("configure_remote_attachments_bad_concurrency", () => new ConfigureRemoteAttachmentsOperation(new RemoteAttachmentsConfiguration { ConcurrentUploads = 0 }).GetCommand(conventions, ctx));
await Case("get_remote_attachments_configuration", () => new GetRemoteAttachmentsConfigurationOperation().GetCommand(conventions, ctx));
await Case("put_attachment_plain", () => new PutAttachmentOperation("users/1", "notes.txt", Text("abc")).GetCommand(null, conventions, ctx, null));
await Case("put_attachment_blank_content_type", () => new PutAttachmentOperation("users/1", "notes.txt", Text("abc"), "  ").GetCommand(null, conventions, ctx, null));
await Case("put_attachment_blank_name", () => new PutAttachmentOperation("users/1", " ", Text("abc")).GetCommand(null, conventions, ctx, null));
await Case("get_attachment", () => new GetAttachmentOperation("users/1 é", "photo #1.png", AttachmentType.Document, null).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_document_change_vector", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Document, "A:1-x").GetCommand(null, conventions, ctx, null));
await Case("get_attachment_revision", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Revision, "A:3-r").GetCommand(null, conventions, ctx, null));
await Case("get_attachment_revision_no_change_vector", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Revision, null).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_range", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Document, null, 0, 9).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_range_from", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Document, null, 5, null).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_range_to", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Document, null, null, 10).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_range_invalid", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Document, null, 10, 5).GetCommand(null, conventions, ctx, null));
await Case("get_attachment_revision_range", () => new GetAttachmentOperation("users/1", "photo.png", AttachmentType.Revision, "A:3-r", 2, 4).GetCommand(null, conventions, ctx, null));
await Case("get_attachments", () => new GetAttachmentsOperation(new[] { new AttachmentRequest("users/1", "a.txt"), new AttachmentRequest("users/2 é", "b \"q\".png") }, AttachmentType.Document).GetCommand(null, conventions, ctx, null));
await Case("get_attachments_revision", () => new GetAttachmentsOperation(new[] { new AttachmentRequest("users/1", "a.txt") }, AttachmentType.Revision).GetCommand(null, conventions, ctx, null));
await Case("get_attachments_empty", () => new GetAttachmentsOperation(Array.Empty<AttachmentRequest>(), AttachmentType.Document).GetCommand(null, conventions, ctx, null));
await Case("delete_attachment", () => new DeleteAttachmentOperation("users/1 é", "photo #1.png", "A:1-x").GetCommand(null, conventions, ctx, null));
await Case("delete_attachment_plain", () => new DeleteAttachmentOperation("users/1", "a.txt").GetCommand(null, conventions, ctx, null));
await Case("head_attachment", () => new HeadAttachmentCommand("users/1 é", "photo #1.png", "A:1-x"));
await Case("head_attachment_no_change_vector", () => new HeadAttachmentCommand("users/1", "a.txt", null));

// ---------------------------------------------------------------- compare exchange
Area("requests_compare_exchange.json");
var cmpxchgMetadata = new Raven.Client.Json.MetadataAsDictionary
{
    ["@expires"] = "2030-01-01T00:00:00.0000000Z",
    ["Custom"] = "x",
};
await Case("cmpxchg_put_string", () => new PutCompareExchangeValueOperation<string>("users/1 é", "John", 0).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_put_object", () => new PutCompareExchangeValueOperation<Dictionary<string, object>>("emails/a@b.c",
    new Dictionary<string, object> { ["Name"] = "John", ["Age"] = 30, ["Tags"] = new[] { "a", "b" } }, 5).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_put_number", () => new PutCompareExchangeValueOperation<long>("counter", 42, 7).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_put_null", () => new PutCompareExchangeValueOperation<string>("nothing", null, 0).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_put_metadata", () => new PutCompareExchangeValueOperation<string>("users/2", "Jane", 0, cmpxchgMetadata).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get", () => new GetCompareExchangeValueOperation<string>("users/1 é").GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get_node_tag", () => ((GetCompareExchangeValueOperation<string>)Activator.CreateInstance(typeof(GetCompareExchangeValueOperation<string>), All, null,
    new object?[] { "users/1", "B" }, null)!).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get_values_keys", () => new GetCompareExchangeValuesOperation<string>(new[] { "users/1", "a b/é" }).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get_values_starts_with", () => new GetCompareExchangeValuesOperation<string>("users/ é", 10, 25).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get_values_starts_with_only", () => new GetCompareExchangeValuesOperation<string>("users/").GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_get_values_all", () => new GetCompareExchangeValuesOperation<string>((string)null!, 0, 1024).GetCommand(null, conventions, ctx, null));
await Case("cmpxchg_delete", () => new DeleteCompareExchangeValueOperation<string>("users/1 é", 5).GetCommand(null, conventions, ctx, null));

// ---------------------------------------------------------------- counters
Area("requests_counters.json");
await Case("counter_batch", () => new CounterBatchOperation(new CounterBatch
{
    ReplyWithAllNodesValues = true,
    Documents =
    {
        new DocumentCountersOperation
        {
            DocumentId = "users/1",
            Operations = new List<CounterOperation>
            {
                new CounterOperation { Type = CounterOperationType.Increment, CounterName = "likes", Delta = 5 },
                new CounterOperation { Type = CounterOperationType.Delete, CounterName = "dislikes" },
            },
        },
        new DocumentCountersOperation
        {
            DocumentId = "users/2",
            Operations = new List<CounterOperation> { new CounterOperation { Type = CounterOperationType.Get, CounterName = "views" } },
        },
    },
}).GetCommand(null, conventions, ctx, null));
await Case("counter_batch_default", () => new CounterBatchOperation(new CounterBatch()).GetCommand(null, conventions, ctx, null));
await Case("get_counters_one", () => new GetCountersOperation("users/1 é", "likes ü").GetCommand(null, conventions, ctx, null));
await Case("get_counters_many", () => new GetCountersOperation("users/1", new[] { "likes", "dis likes", "likes" }).GetCommand(null, conventions, ctx, null));
await Case("get_counters_all", () => new GetCountersOperation("users/1").GetCommand(null, conventions, ctx, null));
await Case("get_counters_one_full", () => new GetCountersOperation("users/1", "likes", true).GetCommand(null, conventions, ctx, null));
await Case("get_counters_many_full", () => new GetCountersOperation("users/1", new[] { "a", "b" }, true).GetCommand(null, conventions, ctx, null));
await Case("get_counters_all_full", () => new GetCountersOperation("users/1", true).GetCommand(null, conventions, ctx, null));
await Case("get_counters_long", () => new GetCountersOperation("users/1",
    Enumerable.Range(0, 120).Select(i => $"counter-{i:D3}").Append("counter-000").ToArray()).GetCommand(null, conventions, ctx, null));
await Case("get_counters_long_full", () => new GetCountersOperation("users/1",
    Enumerable.Range(0, 120).Select(i => $"counter-{i:D3}").ToArray(), true).GetCommand(null, conventions, ctx, null));

// ---------------------------------------------------------------- time series
Area("requests_time_series.json");

var tsFrom = new DateTime(2024, 1, 2, 3, 4, 5, utc).AddTicks(1234567);
var tsTo = new DateTime(2024, 2, 3, 4, 5, 6, utc);

// GetTimeSeriesOperation's command with includes (only the session passes them, through an
// internal constructor).
object TimeSeriesCommandWithIncludes(bool document, bool tags) =>
    Activator.CreateInstance(
        typeof(GetTimeSeriesOperation<Raven.Client.Documents.Session.TimeSeries.TimeSeriesEntry>)
            .GetNestedType("GetTimeSeriesCommand", BindingFlags.Public | BindingFlags.NonPublic)!
            .MakeGenericType(typeof(Raven.Client.Documents.Session.TimeSeries.TimeSeriesEntry)),
        All, binder: null,
        args: new object?[]
        {
            "users/1", "HeartRate", null, null, 0, int.MaxValue,
            (Action<Raven.Client.Documents.Session.Loaders.ITimeSeriesIncludeBuilder>)(b =>
            {
                if (document) b.IncludeDocument();
                if (tags) b.IncludeTags();
            }),
            false,
        }, culture: null)!;

object MultipleTimeSeriesCommandWithIncludes() =>
    Activator.CreateInstance(
        typeof(GetMultipleTimeSeriesOperation).GetNestedType("GetMultipleTimeSeriesCommand", BindingFlags.Public | BindingFlags.NonPublic)!,
        All, binder: null,
        args: new object?[]
        {
            "users/1", new[] { new TimeSeriesRange { Name = "HeartRate" } }, 0, int.MaxValue,
            (Action<Raven.Client.Documents.Session.Loaders.ITimeSeriesIncludeBuilder>)(b => b.IncludeTags().IncludeDocument()),
            true,
        }, culture: null)!;

object TimeSeriesRanges(int start, int pageSize, bool full) =>
    Construct("Raven.Client.Documents.Operations.TimeSeries.GetMultipleTimeSeriesRangesCommand",
        conventions,
        new Dictionary<string, List<TimeSeriesRange>>
        {
            ["users/1"] = new()
            {
                new TimeSeriesRange { Name = "Heart Rate", From = tsFrom, To = tsTo },
                new TimeSeriesRange { Name = "BloodPressure" },
            },
            ["users/2 é"] = new() { new TimeSeriesRange { Name = "HeartRate", To = tsTo } },
        },
        start, pageSize, full);

await Case("get_time_series", () => new GetTimeSeriesOperation("users/1 é", "Heart Rate").GetCommand(null, conventions, ctx, null));
await Case("get_time_series_all_options", () => new GetTimeSeriesOperation("users/1", "HeartRate", tsFrom, tsTo, start: 5, pageSize: 10, returnFullResults: true)
    .GetCommand(null, conventions, ctx, null));
await Case("get_time_series_from_only", () => new GetTimeSeriesOperation("users/1", "HeartRate", tsFrom).GetCommand(null, conventions, ctx, null));
await Case("get_time_series_to_only_page_size_zero", () => new GetTimeSeriesOperation("users/1", "HeartRate", to: tsTo, pageSize: 0)
    .GetCommand(null, conventions, ctx, null));
await Case("get_time_series_includes", () => TimeSeriesCommandWithIncludes(document: true, tags: true));
await Case("get_time_series_include_tags", () => TimeSeriesCommandWithIncludes(document: false, tags: true));
await Case("get_time_series_missing_name", () => new GetTimeSeriesOperation("users/1", "").GetCommand(null, conventions, ctx, null));
await Case("get_multiple_time_series", () => new GetMultipleTimeSeriesOperation("users/1 é", new[]
{
    new TimeSeriesRange { Name = "Heart Rate", From = tsFrom, To = tsTo },
    new TimeSeriesRange { Name = "BloodPressure" },
    new TimeSeriesRange { Name = "HeartRate", From = tsFrom },
}).GetCommand(null, conventions, ctx, null));
await Case("get_multiple_time_series_all_options", () => new GetMultipleTimeSeriesOperation("users/1", new[]
{
    new TimeSeriesRange { Name = "HeartRate", To = tsTo },
}, start: 3, pageSize: 7, returnFullResults: true).GetCommand(null, conventions, ctx, null));
await Case("get_multiple_time_series_includes", MultipleTimeSeriesCommandWithIncludes);
await Case("get_multiple_time_series_missing_name", () => new GetMultipleTimeSeriesOperation("users/1", new[]
{
    new TimeSeriesRange { Name = "HeartRate" },
    new TimeSeriesRange { From = tsFrom },
}).GetCommand(null, conventions, ctx, null));
await Case("get_multiple_time_series_no_ranges", () => new GetMultipleTimeSeriesOperation("users/1", Array.Empty<TimeSeriesRange>())
    .GetCommand(null, conventions, ctx, null));
await Case("get_multiple_time_series_ranges", () => TimeSeriesRanges(0, int.MaxValue, false));
await Case("get_multiple_time_series_ranges_all_options", () => TimeSeriesRanges(2, 50, true),
    note: "C# appends the query string without a '?'; the port keeps the URL as is.");
await Case("get_time_series_statistics", () => new GetTimeSeriesStatisticsOperation("users/1 é").GetCommand(null, conventions, ctx, null));
await Case("time_series_batch", () =>
{
    var op = new TimeSeriesOperation { Name = "Heart Rate" };
    op.Append(new TimeSeriesOperation.AppendOperation { Timestamp = tsTo, Values = new[] { 59d, 60.5 }, Tag = "watches/fitbit" });
    op.Append(new TimeSeriesOperation.AppendOperation { Timestamp = tsFrom, Values = new[] { 61d } });
    op.Delete(new TimeSeriesOperation.DeleteOperation { From = tsFrom, To = tsTo });
    op.Delete(new TimeSeriesOperation.DeleteOperation());
    return new TimeSeriesBatchOperation("users/1 é", op).GetCommand(null, conventions, ctx, null);
});
await Case("time_series_batch_increments", () =>
{
    var op = new TimeSeriesOperation { Name = "INC:Downloads" };
    op.Increment(new TimeSeriesOperation.IncrementOperation { Timestamp = tsTo, Values = new[] { 1d, -2d } });
    op.Increment(new TimeSeriesOperation.IncrementOperation { Timestamp = tsTo, Values = new[] { 3d, 4d } });
    return new TimeSeriesBatchOperation("users/1", op).GetCommand(null, conventions, ctx, null);
});
await Case("configure_time_series", () =>
{
    var config = new TimeSeriesConfiguration
    {
        // Collections are in key order: the port writes them from a BTreeMap.
        Collections =
        {
            ["Orders"] = new TimeSeriesCollectionConfiguration { Disabled = true },
            ["Users"] = new TimeSeriesCollectionConfiguration
            {
                RawPolicy = new RawTimeSeriesPolicy(TimeValue.FromHours(96)),
                Policies = new List<TimeSeriesPolicy>
                {
                    new TimeSeriesPolicy("ByMinuteFor3Hours", TimeValue.FromMinutes(1), TimeValue.FromMinutes(180)),
                    new TimeSeriesPolicy("ByMonthForever", TimeValue.FromMonths(1)),
                    new TimeSeriesPolicy("ByYearFor3Years", TimeValue.FromYears(1), TimeValue.FromYears(3)),
                },
            },
        },
        PolicyCheckFrequency = TimeSpan.FromSeconds(90),
    };
    config.AddValueName("Users", "HeartRate", new[] { "BPM" });
    config.AddValueName("Users", "Location", new[] { "Latitude", "Longitude" });
    return new ConfigureTimeSeriesOperation(config).GetCommand(conventions, ctx);
});
await Case("configure_time_series_empty", () => new ConfigureTimeSeriesOperation(new TimeSeriesConfiguration()).GetCommand(conventions, ctx));
await Case("configure_time_series_policy", () => new ConfigureTimeSeriesPolicyOperation("Users é",
    new TimeSeriesPolicy("By Hour", TimeValue.FromHours(1), TimeValue.FromDays(2))).GetCommand(conventions, ctx));
await Case("configure_time_series_policy_forever", () => new ConfigureTimeSeriesPolicyOperation("Users",
    new TimeSeriesPolicy("ByDay", TimeValue.FromDays(1))).GetCommand(conventions, ctx));
await Case("configure_raw_time_series_policy", () => new ConfigureRawTimeSeriesPolicyOperation("Users",
    new RawTimeSeriesPolicy(TimeValue.FromMonths(3))).GetCommand(conventions, ctx));
await Case("remove_time_series_policy", () => new RemoveTimeSeriesPolicyOperation("Users é", "By Hour").GetCommand(conventions, ctx));
await Case("configure_time_series_value_names", () => new ConfigureTimeSeriesValueNamesOperation(new ConfigureTimeSeriesValueNamesOperation.Parameters
{
    Collection = "Users",
    TimeSeries = "Heart Rate",
    ValueNames = new[] { "BPM", "Systolic é" },
    Update = true,
}).GetCommand(conventions, ctx));
await Case("configure_time_series_value_names_no_update", () => new ConfigureTimeSeriesValueNamesOperation(new ConfigureTimeSeriesValueNamesOperation.Parameters
{
    Collection = "Users",
    TimeSeries = "Location",
    ValueNames = new[] { "Latitude", "Longitude" },
}).GetCommand(conventions, ctx));
await Case("configure_time_series_value_names_empty", () => new ConfigureTimeSeriesValueNamesOperation(new ConfigureTimeSeriesValueNamesOperation.Parameters
{
    Collection = "Users",
    TimeSeries = "Location",
    ValueNames = Array.Empty<string>(),
}).GetCommand(conventions, ctx));

// ---------------------------------------------------------------- revisions
Area("requests_revisions.json");
var revisionsStore = new Raven.Client.Documents.DocumentStore { Urls = new[] { "http://127.0.0.1:8080" }, Database = "db" };
await Case("configure_revisions", () => new ConfigureRevisionsOperation(new RevisionsConfiguration
{
    Default = new RevisionsCollectionConfiguration
    {
        MinimumRevisionsToKeep = 5,
        MinimumRevisionAgeToKeep = new TimeSpan(1, 2, 3, 4) + TimeSpan.FromTicks(5),
    },
    Collections = new Dictionary<string, RevisionsCollectionConfiguration>
    {
        ["Comments"] = new RevisionsCollectionConfiguration { Disabled = true },
        ["Users"] = new RevisionsCollectionConfiguration
        {
            PurgeOnDelete = true,
            MinimumRevisionsToKeep = 123,
            MaximumRevisionsToDeleteUponDocumentUpdate = 10,
        },
    },
}).GetCommand(conventions, ctx));
await Case("configure_revisions_empty", () => new ConfigureRevisionsOperation(new RevisionsConfiguration()).GetCommand(conventions, ctx));
await Case("configure_revisions_bin_cleaner", () => new ConfigureRevisionsBinCleanerOperation(new RevisionsBinConfiguration
{
    Disabled = true,
    MinimumEntriesAgeToKeepInMin = 10,
    CleanerFrequencyInSec = 100,
}).GetCommand(conventions, ctx));
await Case("configure_revisions_bin_cleaner_default", () => new ConfigureRevisionsBinCleanerOperation(new RevisionsBinConfiguration()).GetCommand(conventions, ctx));
await Case("get_revisions_by_id", () => new GetRevisionsCommand("users/1 é", null, null));
await Case("get_revisions_by_id_paging", () => new GetRevisionsCommand("users/1", 5, 10, metadataOnly: true));
await Case("get_revisions_before", () => new GetRevisionsCommand("users/1", new DateTime(2024, 1, 2, 3, 4, 5, utc).AddTicks(1234567)));
await Case("get_revisions_by_change_vector", () => new GetRevisionsCommand("A:1-x/y"));
await Case("get_revisions_by_change_vector_metadata", () => new GetRevisionsCommand("A:1-x", metadataOnly: true));
await Case("get_revisions_by_change_vectors", () => new GetRevisionsCommand(new[] { "A:1-x", "B:2-y" }, metadataOnly: true));
await Case("get_revisions_bin_entry", () => new GetRevisionsBinEntryCommand(0, 20));
await Case("get_revisions_bin_entry_no_page_size", () => new GetRevisionsBinEntryCommand(5, null));
await Case("get_revisions_bin_entry_continuation", () => new GetRevisionsBinEntryCommand("token+/="));
await Case("get_revisions_operation", () => new GetRevisionsOperation<object>("users/1").GetCommand(revisionsStore, conventions, ctx, null));
await Case("get_revisions_operation_paging", () => new GetRevisionsOperation<object>("users/1", 1, 2).GetCommand(revisionsStore, conventions, ctx, null));
await Case("delete_revisions_ids", () => new DeleteRevisionsOperation(new List<string> { "users/1", "users/2" }, removeForceCreatedRevisions: true).GetCommand(conventions, ctx));
await Case("delete_revisions_range", () => new DeleteRevisionsOperation("users/1", new DateTime(2024, 1, 1, 0, 0, 0, utc), new DateTime(2024, 2, 1, 0, 0, 0, utc).AddTicks(1234567)).GetCommand(conventions, ctx));
await Case("delete_revisions_from_only", () => new DeleteRevisionsOperation(new List<string> { "users/1" }, new DateTime(2024, 1, 1, 0, 0, 0, utc), null).GetCommand(conventions, ctx));
await Case("delete_revisions_change_vectors", () => new DeleteRevisionsOperation("users/1", new List<string> { "A:1-x", "A:2-x" }).GetCommand(conventions, ctx));
await Case("delete_revisions_no_ids", () => new DeleteRevisionsOperation(new List<string>()).GetCommand(conventions, ctx));
await Case("delete_revisions_bad_range", () => new DeleteRevisionsOperation("users/1", new DateTime(2024, 2, 1, 0, 0, 0, utc), new DateTime(2024, 1, 1, 0, 0, 0, utc)).GetCommand(conventions, ctx));
// RevertRevisionsByIdCommand writes its body with DocumentConventions.Default, which gzips it;
// record it uncompressed (the Rust client compresses per the executor's conventions).
var revisionsDefaultConventions = (DocumentConventions)typeof(DocumentConventions).GetField("Default", BindingFlags.NonPublic | BindingFlags.Static)!.GetValue(null)!;
var useHttpCompressionField = typeof(DocumentConventions).GetField("_useHttpCompression", All)!; // Default is frozen
var defaultCompression = useHttpCompressionField.GetValue(revisionsDefaultConventions);
useHttpCompressionField.SetValue(revisionsDefaultConventions, (bool?)false);
await Case("revert_revisions_by_id", () => new RevertRevisionsByIdOperation(new Dictionary<string, string> { ["users/1"] = "A:1-x", ["users/2"] = "A:2-x" }).GetCommand(revisionsStore, conventions, ctx, null), note: "recorded with DocumentConventions.Default compression off");
await Case("revert_revisions_by_id_single", () => new RevertRevisionsByIdOperation("users/1 é", "A:1-x").GetCommand(revisionsStore, conventions, ctx, null), note: "recorded with DocumentConventions.Default compression off");
await Case("revert_revisions_by_id_empty", () => new RevertRevisionsByIdOperation(new Dictionary<string, string>()).GetCommand(revisionsStore, conventions, ctx, null));
useHttpCompressionField.SetValue(revisionsDefaultConventions, defaultCompression);
await Case("enforce_revisions_configuration", () => new EnforceRevisionsConfigurationOperation().GetCommand(revisionsStore, conventions, ctx, null));
await Case("enforce_revisions_configuration_parameters", () => new EnforceRevisionsConfigurationOperation(new EnforceRevisionsConfigurationOperation.Parameters
{
    IncludeForceCreated = true,
    Collections = new[] { "Users", "Orders" },
    ContinuationParameters = new RevisionsOperationContinuationParameters
    {
        StartFromEtags = new Dictionary<string, long> { ["db"] = 10 },
        EtagBarriers = new Dictionary<string, long> { ["db"] = 100 },
        NodeTags = new Dictionary<string, string> { ["db"] = "A" },
    },
}).GetCommand(revisionsStore, conventions, ctx, null));
// 7.2: MaxOpsPerSecond.
await Case("enforce_revisions_configuration_max_ops", () => new EnforceRevisionsConfigurationOperation(new EnforceRevisionsConfigurationOperation.Parameters
{
    MaxOpsPerSecond = 100,
}).GetCommand(revisionsStore, conventions, ctx, null));
await Case("enforce_revisions_configuration_bad_max_ops", () => new EnforceRevisionsConfigurationOperation(new EnforceRevisionsConfigurationOperation.Parameters
{
    MaxOpsPerSecond = 0,
}).GetCommand(revisionsStore, conventions, ctx, null));
await Case("get_collection_revisions_statistics", () => new GetCollectionRevisionsStatisticsOperation().GetCommand(conventions, ctx));
await Case("adopt_orphaned_revisions", () => new AdoptOrphanedRevisionsOperation().GetCommand(revisionsStore, conventions, ctx, null));
await Case("adopt_orphaned_revisions_parameters", () => new AdoptOrphanedRevisionsOperation(new AdoptOrphanedRevisionsOperation.Parameters
{
    Collections = new[] { "Users" },
    ContinuationParameters = new RevisionsOperationContinuationParameters
    {
        NodeTags = new Dictionary<string, string> { ["db"] = "B" },
    },
}).GetCommand(revisionsStore, conventions, ctx, null));

// ---------------------------------------------------------------- expiration, refresh, data archival, transactions recording
Area("requests_document_settings.json");
await Case("configure_expiration", () => new ConfigureExpirationOperation(new ExpirationConfiguration
{
    Disabled = false,
    DeleteFrequencyInSec = 60,
    MaxItemsToProcess = 1000,
}).GetCommand(conventions, ctx));
await Case("configure_expiration_default", () => new ConfigureExpirationOperation(new ExpirationConfiguration { Disabled = true }).GetCommand(conventions, ctx));
await Case("configure_refresh", () => new ConfigureRefreshOperation(new RefreshConfiguration
{
    Disabled = false,
    RefreshFrequencyInSec = 30,
    MaxItemsToProcess = 500,
}).GetCommand(conventions, ctx));
await Case("configure_refresh_default", () => new ConfigureRefreshOperation(new RefreshConfiguration()).GetCommand(conventions, ctx));
await Case("configure_data_archival", () => new ConfigureDataArchivalOperation(new DataArchivalConfiguration
{
    Disabled = false,
    ArchiveFrequencyInSec = 120,
    MaxItemsToProcess = 10,
}).GetCommand(conventions, ctx));
await Case("configure_data_archival_default", () => new ConfigureDataArchivalOperation(new DataArchivalConfiguration()).GetCommand(conventions, ctx));
await Case("start_transactions_recording", () => new StartTransactionsRecordingOperation("/tmp/recording é.log").GetCommand(conventions, ctx));
await Case("stop_transactions_recording", () => new StopTransactionsRecordingOperation().GetCommand(conventions, ctx));
await Case("replay_transactions_recording", () => new ReplayTransactionsRecordingOperation(new MemoryStream(Encoding.UTF8.GetBytes("recorded transactions")), 5).GetCommand(conventions, ctx));

// ---------------------------------------------------------------- statistics, patching and other document commands
Area("requests_document_operations.json");
await Case("get_essential_statistics", () => new GetEssentialStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_essential_statistics_debug", () => ((GetEssentialStatisticsOperation)Activator.CreateInstance(typeof(GetEssentialStatisticsOperation), All, null,
    new object?[] { "failure=check" }, null)!).GetCommand(conventions, ctx));
await Case("get_detailed_statistics", () => new GetDetailedStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_detailed_statistics_debug", () => ((GetDetailedStatisticsOperation)Activator.CreateInstance(typeof(GetDetailedStatisticsOperation), All, null,
    new object?[] { "failure=check" }, null)!).GetCommand(conventions, ctx));
await Case("get_collection_statistics", () => new GetCollectionStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_detailed_collection_statistics", () => new GetDetailedCollectionStatisticsOperation().GetCommand(conventions, ctx));
await Case("patch", () => new PatchOperation("users/1 é", "A:1-x",
    new PatchRequest { Script = "this.Name = args.name;", Values = { ["name"] = "Jane", ["n"] = 5 } },
    new PatchRequest { Script = "this.Name = 'created';" },
    skipPatchIfChangeVectorMismatch: true).GetCommand(null, conventions, ctx, null));
await Case("patch_simple", () => new PatchOperation("users/1", null, new PatchRequest { Script = "this.X = 1" }).GetCommand(null, conventions, ctx, null));
await Case("patch_debug_test", () => new PatchOperation("users/1", null, new PatchRequest { Script = "this.X = 1" })
    .GetCommand(null, conventions, ctx, null, returnDebugInformation: true, test: true));
await Case("json_patch", () => new JsonPatchOperation("users/1 é+x", new JsonPatchDocument().Add("/Name", "x").Remove("/Age").Replace("/Tags/0", new[] { 1, 2 })).GetCommand(null, conventions, ctx, null));
await Case("get_conflicts", () => new GetConflictsCommand("users/1 é"));
await Case("get_document_size", () => Construct("Raven.Client.Documents.Commands.GetDocumentSizeCommand", "users/1 é"));
await Case("get_collection_fields", () => Construct("Raven.Client.Documents.Commands.GetCollectionFieldsCommand", "Users é", "Na me"));
await Case("get_collection_fields_collection", () => Construct("Raven.Client.Documents.Commands.GetCollectionFieldsCommand", "Users", null));
await Case("get_collection_fields_prefix", () => Construct("Raven.Client.Documents.Commands.GetCollectionFieldsCommand", null, "Name"));
await Case("get_collection_fields_all", () => Construct("Raven.Client.Documents.Commands.GetCollectionFieldsCommand", null, null));
await Case("preview_collection", () => Construct("Raven.Client.Documents.Commands.PreviewCollectionCommand", "Users é"));
await Case("preview_collection_all", () => Construct("Raven.Client.Documents.Commands.PreviewCollectionCommand", new object?[] { null }));
await Case("get_next_server_operation_id", () => Construct("Raven.Client.Documents.Commands.GetNextServerOperationIdCommand"));

// ---------------------------------------------------------------- batches with attachments, compressed
// With UseHttpCompression (the default), BlittableJsonContent compresses the commands part of
// the multipart body and names the encoding in that part's headers.
Area("requests_batch_compressed.json");
foreach (var (encoding, algorithm) in new[] { ("gzip", HttpCompressionAlgorithm.Gzip), ("zstd", HttpCompressionAlgorithm.Zstd) })
{
    var compressing = new DocumentConventions { UseHttpCompression = true, HttpCompressionAlgorithm = algorithm };
    await Case($"batch_put_attachments_{encoding}", () => new SingleNodeBatchCommand(compressing, new List<ICommandData>
        {
            new PutCommandData("users/1", null, Djv(("Name", "John"))),
            new PutAttachmentCommandData("users/1", "photo.png", new MemoryStream(new byte[] { 1, 2, 3, 4 }), "image/png", null),
            new PutAttachmentCommandData("users/1", "notes.txt", new MemoryStream(Encoding.UTF8.GetBytes("hello")), null, "A:5-q"),
        }),
        note: "The inputs of batch_put_attachments, with UseHttpCompression = true. The body is hex.",
        hexBody: true);
}

current = results;

// ---------------------------------------------------------------- write
var jsonOptions = new JsonSerializerOptions
{
    WriteIndented = true,
    Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
};
var noBom = new UTF8Encoding(false);
var text = results.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n";
File.WriteAllText(Path.Combine(outDir, "requests.json"), text, noBom);
foreach (var (file, cases) in areaFiles)
    File.WriteAllText(Path.Combine(outDir, file), cases.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", noBom);

// Database records exactly as C# serializes them.
var defaultConventions = (DocumentConventions)typeof(DocumentConventions).GetField("Default", BindingFlags.NonPublic | BindingFlags.Static)!.GetValue(null)!;
var converter = defaultConventions.Serialization.DefaultConverter;
using (var defaultRecord = converter.ToBlittable(new DatabaseRecord("db"), ctx))
    File.WriteAllText(Path.Combine(outDir, "database_record_default.json"), defaultRecord.ToString(), noBom);

var full = new DatabaseRecord("db")
{
    Disabled = true,
    Encrypted = true,
    LockMode = DatabaseLockMode.PreventDeletesError,
    Topology = new DatabaseTopology { Members = { "A" }, ReplicationFactor = 1 },
    Settings = { ["x"] = "y" },
    DocumentsCompression = new DocumentsCompressionConfiguration(true, "Users"),
};
using (var fullRecord = converter.ToBlittable(full, ctx))
    File.WriteAllText(Path.Combine(outDir, "database_record_full.json"), fullRecord.ToString(), noBom);

Console.WriteLine($"wrote {results.Count + areaFiles.Sum(a => a.Cases.Count)} cases");
