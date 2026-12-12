// Generates the files in the parent directory from RavenDB.Client (the version in
// IndexFixtureGen.csproj):
//
// - requests.json: each index operation's command, built by the C# client, with its method,
//   URL, headers, body and command properties.
// - definitions.json: index definitions serialized exactly as PutIndexesOperation sends them,
//   both built by hand and produced by C# index creation tasks (LINQ maps, multi-map,
//   map-reduce, JavaScript, counters, time series).
// - helpers.json: the outputs of internal helpers (index type and source type detection,
//   query sources, index names, the invalid-index check).
// - others.json: other index types as C# serializes them (an auto index definition, an
//   analyzer, a database record with index fields, index statistics).
//
// Run `dotnet run -- <output directory>` (.NET 8 SDK or later) from a copy of this directory
// outside the repository, so bin/ and obj/ stay out of the tree. The files in responses/ were
// captured from a server of the same version; responses/README.md lists the requests.
// Regenerate everything when the upstream pin moves.

using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Raven.Client.Documents.Conventions;
using Raven.Client.Documents.DataArchival;
using Raven.Client.Documents.Indexes;
using Raven.Client.Documents.Indexes.Counters;
using Raven.Client.Documents.Indexes.Spatial;
using Raven.Client.Documents.Indexes.TimeSeries;
using Raven.Client.Documents.Operations.Indexes;
using Raven.Client.Http;
using Sparrow.Json;

var outDir = args.Length > 0 ? args[0] : "out";
Directory.CreateDirectory(outDir);

var conventions = new DocumentConventions { UseHttpCompression = false };
using var ctx = JsonOperationContext.ShortTermSingleUse();
var node = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };

var clientAsm = typeof(DocumentConventions).Assembly;
const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;
const BindingFlags AllStatic = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static;

var requests = new JsonObject();
var definitions = new JsonObject();

object GetProp(object obj, string name)
{
    for (var t = obj.GetType(); t != null; t = t.BaseType)
    {
        var p = t.GetProperty(name, All | BindingFlags.DeclaredOnly);
        if (p != null)
            return p.GetValue(obj);
    }
    throw new MissingMemberException(obj.GetType().FullName, name);
}

async Task Case(string name, Func<object> make)
{
    var entry = new JsonObject();
    try
    {
        var command = make();
        var createRequest = command.GetType().GetMethod("CreateRequest", All,
            new[] { typeof(JsonOperationContext), typeof(ServerNode), typeof(string).MakeByRefType() })!;
        var invokeArgs = new object[] { ctx, node, null };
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

        string body = null;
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
        entry["selected_node_tag"] = (string)GetProp(command, "SelectedNodeTag");
        var timeout = (TimeSpan?)GetProp(command, "Timeout");
        entry["timeout"] = timeout?.ToString("c");
        entry["raft"] = command.GetType().GetInterfaces().Any(i => i.FullName == "Raven.Client.Http.IRaftCommand");
    }
    catch (Exception e)
    {
        entry = new JsonObject { ["error"] = $"{e.GetType().Name}: {e.Message}" };
    }
    requests[name] = entry;
}

void Error(string name, Action act)
{
    try
    {
        act();
        requests[name] = new JsonObject { ["error"] = null };
    }
    catch (Exception e)
    {
        requests[name] = new JsonObject { ["error"] = $"{e.GetType().Name}: {e.Message}" };
    }
}

var defaultConventions = (DocumentConventions)typeof(DocumentConventions).GetField("Default", AllStatic)!.GetValue(null)!;
var converter = defaultConventions.Serialization.DefaultConverter;

void Definition(string name, Func<IndexDefinition> make)
{
    try
    {
        var definition = make();
        using var json = converter.ToBlittable(definition, ctx);
        definitions[name] = json.ToString();
    }
    catch (Exception e)
    {
        definitions[name] = $"error: {e.GetType().Name}: {e.Message}";
    }
}

// The internal IndexCreation.CreateIndexesToAdd, as IndexCreation.CreateIndexesAsync and
// DocumentStore.ExecuteIndexesAsync use it.
IndexDefinition[] CreateIndexesToAdd(params IAbstractIndexCreationTask[] tasks)
{
    var method = typeof(IndexCreation).GetMethod("CreateIndexesToAdd", AllStatic)!;
    return (IndexDefinition[])method.Invoke(null, new object[] { tasks, conventions })!;
}

// ---------------------------------------------------------------- definitions by hand
Definition("default", () => new IndexDefinition
{
    Name = "Users/ByName",
    Maps = { "from u in docs.Users select new { u.Name }" },
});
Definition("empty", () => new IndexDefinition { Maps = { "docs.Users.Select(u => new { u.Name })" } });
Definition("full", () => new IndexDefinition
{
    Name = "Orders/Totals",
    Maps =
    {
        "from o in docs.Orders select new { o.Company, Count = 1 }",
        "from o in docs.OldOrders select new { o.Company, Count = 1 }",
    },
    Reduce = "from r in results group r by r.Company into g select new { Company = g.Key, Count = g.Sum(x => x.Count) }",
    Fields =
    {
        ["Company"] = new IndexFieldOptions
        {
            Storage = FieldStorage.Yes,
            Indexing = FieldIndexing.Exact,
            TermVector = FieldTermVector.WithPositions,
            Analyzer = "KeywordAnalyzer",
            Suggestions = true,
        },
        ["Location"] = new IndexFieldOptions { Spatial = new SpatialOptionsFactory().Geography.Default(SpatialUnits.Miles) },
        ["Shape"] = new IndexFieldOptions
        {
            Spatial = new SpatialOptionsFactory().Cartesian.QuadPrefixTreeIndex(6, new SpatialBounds(-10.5, -20, 30, 40.25)),
        },
        ["Box"] = new IndexFieldOptions { Spatial = new SpatialOptionsFactory().Geography.BoundingBoxIndex() },
        ["Count"] = new IndexFieldOptions(),
    },
    Configuration = { ["Indexing.MapBatchSize"] = "128", ["Indexing.Static.SearchEngineType"] = "Lucene" },
    AdditionalSources = { ["Helper"] = "public static class Helper { }" },
    AdditionalAssemblies =
    {
        AdditionalAssembly.FromNuGet("Bogus", "34.0.2", "https://api.nuget.org/v3/index.json", new HashSet<string> { "Bogus", "Bogus.DataSets" }),
        AdditionalAssembly.FromRuntime("System.Net.Http"),
        AdditionalAssembly.OnlyUsings(new HashSet<string> { "System.Text" }),
        AdditionalAssembly.FromPath("/tmp/x.dll"),
    },
    LockMode = IndexLockMode.LockedError,
    Priority = IndexPriority.High,
    State = IndexState.Disabled,
    OutputReduceToCollection = "OrderTotals",
    ReduceOutputIndex = 5,
    PatternForOutputReduceToCollectionReferences = "reports/{Company}",
    PatternReferencesCollectionName = "OrderTotalsReferences",
    DeploymentMode = IndexDeploymentMode.Rolling,
    CompoundFields = { new[] { "Company", "Count" } },
    ArchivedDataProcessingBehavior = ArchivedDataProcessingBehavior.ArchivedOnly,
});
Definition("javascript", () => new IndexDefinition
{
    Name = "Users/ByNameJs",
    Maps = { "map('Users', function (u) { return { Name: u.Name }; })" },
    Reduce = "groupBy(x => x.Name).aggregate(g => ({ Name: g.key, Count: g.values.length }))",
});
Definition("counters", () => new CountersIndexDefinition
{
    Name = "Companies/ByHeartRate",
    Maps = { "from c in counters.Companies.HeartRate select new { HeartBeat = c.Value, c.Name, User = c.DocumentId }" },
});
Definition("counters_javascript", () => new CountersIndexDefinition
{
    Name = "Companies/ByHeartRateJs",
    Maps = { "counters.map('Companies', 'HeartRate', function (counter) { return { HeartBeat: counter.Value, Name: counter.Name, User: counter.DocumentId }; })" },
});
Definition("time_series", () => new TimeSeriesIndexDefinition
{
    Name = "Companies/ByHeartRateTs",
    Maps = { "from ts in timeSeries.Companies.HeartRate from entry in ts.Entries select new { HeartBeat = entry.Values[0], entry.Timestamp.Date, User = ts.DocumentId }" },
});
Definition("time_series_javascript", () => new TimeSeriesIndexDefinition
{
    Name = "Companies/ByHeartRateTsJs",
    Maps = { "timeSeries.map('Companies', 'HeartRate', function (ts) { return ts.Entries.map(entry => ({ HeartBeat: entry.Values[0], Date: new Date(entry.Timestamp.getFullYear(), entry.Timestamp.getMonth(), entry.Timestamp.getDate()), User: ts.documentId })); })" },
});
Definition("removed_defaults", () =>
{
    var definition = new IndexDefinition
    {
        Name = "Users/ByName",
        Maps = { "from u in docs.Users select new { u.Name }" },
        Fields =
        {
            ["Name"] = new IndexFieldOptions { Storage = FieldStorage.No, Indexing = FieldIndexing.Default, TermVector = FieldTermVector.No, Suggestions = false, Analyzer = " " },
            ["Age"] = new IndexFieldOptions { Storage = FieldStorage.Yes, Indexing = FieldIndexing.Default },
            ["Other"] = null,
        },
    };
    definition.RemoveDefaultValues();
    return definition;
});

// ---------------------------------------------------------------- definitions from tasks
Definition("task_users_by_name", () => new Users_ByName { Conventions = conventions }.CreateIndexDefinition());
Definition("task_users_by_name_put", () => CreateIndexesToAdd(new Users_ByName())[0]);
Definition("task_users_full", () => new Users_Full { Conventions = conventions }.CreateIndexDefinition());
Definition("task_users_full_put", () => CreateIndexesToAdd(new Users_Full())[0]);
Definition("task_orders_totals", () => new Orders_Totals { Conventions = conventions }.CreateIndexDefinition());
Definition("task_orders_pattern_bug", () => new Orders_PatternBug { Conventions = conventions }.CreateIndexDefinition());
Definition("task_people_by_name", () => new People_ByName { Conventions = conventions }.CreateIndexDefinition());
Definition("task_users_by_name_js", () => new Users_ByNameJs { Conventions = conventions }.CreateIndexDefinition());
Definition("task_users_by_name_js_put", () => CreateIndexesToAdd(new Users_ByNameJs())[0]);
Definition("task_companies_by_counter", () => new Companies_ByCounter { Conventions = conventions }.CreateIndexDefinition());
Definition("task_counters_all", () => new Counters_All { Conventions = conventions }.CreateIndexDefinition());
Definition("task_counters_multi_map", () => new Counters_MultiMap { Conventions = conventions }.CreateIndexDefinition());
Definition("task_counters_js", () => new Companies_ByCounterJs { Conventions = conventions }.CreateIndexDefinition());
Definition("task_companies_by_time_series", () => new Companies_ByTimeSeries { Conventions = conventions }.CreateIndexDefinition());
Definition("task_time_series_multi_map", () => new TimeSeries_MultiMap { Conventions = conventions }.CreateIndexDefinition());
Definition("task_time_series_js", () => new Companies_ByTimeSeriesJs { Conventions = conventions }.CreateIndexDefinition());

// ---------------------------------------------------------------- other definitions
var autoIndex = new AutoIndexDefinition
{
    Name = "Auto/Users/ByCountReducedByLastName",
    Type = IndexType.AutoMapReduce,
    Collection = "Users",
    Priority = IndexPriority.Normal,
    State = IndexState.Idle,
    MapFields =
    {
        ["Count"] = new AutoIndexDefinition.AutoIndexFieldOptions { Storage = FieldStorage.No, Indexing = AutoFieldIndexing.Default, Aggregation = AggregationOperation.Count },
        ["Location"] = new AutoIndexDefinition.AutoIndexFieldOptions
        {
            Indexing = AutoFieldIndexing.Search | AutoFieldIndexing.Exact | AutoFieldIndexing.Highlighting,
            Spatial = new AutoSpatialOptions(AutoSpatialOptions.AutoSpatialMethodType.Point, new List<string> { "Lat", "Lng" }),
            Suggestions = true,
            IsNameQuoted = true,
        },
        ["None"] = new AutoIndexDefinition.AutoIndexFieldOptions { Indexing = AutoFieldIndexing.No },
    },
    GroupByFields =
    {
        ["LastName"] = new AutoIndexDefinition.AutoIndexFieldOptions { GroupByArrayBehavior = GroupByArrayBehavior.ByContent },
    },
    GroupByFieldNames = new List<string> { "LastName" },
};
var others = new JsonObject();
void Other(string name, object value)
{
    using var json = converter.ToBlittable(value, ctx);
    others[name] = json.ToString();
}
Other("auto_index", autoIndex);
Other("analyzer", new Raven.Client.Documents.Indexes.Analysis.AnalyzerDefinition { Name = "MyAnalyzer", Code = "public class MyAnalyzer { }" });
var record = new Raven.Client.ServerWide.DatabaseRecord("db")
{
    Indexes = new Dictionary<string, IndexDefinition>
    {
        ["Users/ByName"] = new IndexDefinition { Name = "Users/ByName", Maps = { "from u in docs.Users select new { u.Name }" }, Priority = IndexPriority.Normal },
    },
    AutoIndexes = new Dictionary<string, AutoIndexDefinition> { [autoIndex.Name] = autoIndex },
    RollingIndexes = new Dictionary<string, RollingIndex>
    {
        ["Users/ByName"] = new RollingIndex
        {
            RaftCommandIndex = 9,
            ActiveDeployments =
            {
                ["A"] = new RollingIndexDeployment
                {
                    State = RollingIndexState.Running,
                    CreatedAt = new DateTime(2024, 1, 2, 3, 4, 5, DateTimeKind.Utc).AddTicks(1234567),
                    StartedAt = new DateTime(2024, 1, 2, 3, 4, 6, DateTimeKind.Utc),
                },
            },
        },
    },
    IndexesHistory = new Dictionary<string, List<Raven.Client.ServerWide.IndexHistoryEntry>>
    {
        ["Users/ByName"] = new List<Raven.Client.ServerWide.IndexHistoryEntry>
        {
            new Raven.Client.ServerWide.IndexHistoryEntry
            {
                Definition = new IndexDefinition { Name = "Users/ByName", Maps = { "from u in docs.Users select new { u.Name }" } },
                Source = "127.0.0.1",
                CreatedAt = new DateTime(2024, 1, 2, 3, 4, 5, DateTimeKind.Utc),
                RollingDeployment = null,
            },
        },
    },
    Analyzers = { ["MyAnalyzer"] = new Raven.Client.Documents.Indexes.Analysis.AnalyzerDefinition { Name = "MyAnalyzer", Code = "public class MyAnalyzer { }" } },
};
Other("database_record", record);
Other("index_stats", new IndexStats
{
    Name = "Users/ByName",
    Collections = new Dictionary<string, IndexStats.CollectionStats> { ["Users"] = new IndexStats.CollectionStats() },
    Memory = new IndexStats.MemoryStats(),
});

// ---------------------------------------------------------------- helpers
var helpers = new JsonObject();
var helper = clientAsm.GetType("Raven.Client.Documents.Indexes.IndexDefinitionHelper", throwOnError: true)!;
var detectType = helper.GetMethod("DetectStaticIndexType", AllStatic)!;
var detectSource = helper.GetMethod("DetectStaticIndexSourceType", AllStatic)!;
var getQuerySource = helper.GetMethod("GetQuerySource", AllStatic)!;

var typeCases = new (string Map, string Reduce)[]
{
    ("from u in docs.Users select new { u.Name }", null),
    ("docs.Users.Select(u => new { u.Name })", null),
    ("  /* comment */ // line\n from u in docs.Users select new { u.Name }", "  "),
    ("from u in docs.Users select new { u.Name }", "from r in results group r by r.Name into g select new { Name = g.Key }"),
    ("map('Users', function (u) { return { Name: u.Name }; })", null),
    ("map('Users', function (u) { return { Name: u.Name }; })", "groupBy(x => x.Name)"),
    ("timeSeries.Companies.HeartRate.Select(ts => ts)", null),
    ("timeSeries.map('Companies', 'HeartRate', function (ts) { return ts; })", null),
    ("TimeSeries.Map('Companies', 'HeartRate', function (ts) { return ts; })", "x"),
    ("counters.Companies.Likes.Select(c => c)", null),
    ("counters.map('Companies', 'Likes', function (c) { return c; })", null),
    ("from ts in timeSeries.Companies.HeartRate select ts", null),
    ("from  c   in\tcounters select c", null),
    ("From u in docs.Users select u", null),
    ("\n\n// docs\n/* x */docs.Users.Select(u => u)", null),
};
var typeResults = new JsonArray();
foreach (var (map, reduce) in typeCases)
{
    string type, source;
    try { type = detectType.Invoke(null, new object[] { map, reduce })!.ToString(); }
    catch (TargetInvocationException e) { type = "error: " + e.InnerException!.Message; }
    try { source = detectSource.Invoke(null, new object[] { map })!.ToString(); }
    catch (TargetInvocationException e) { source = "error: " + e.InnerException!.Message; }
    typeResults.Add(new JsonObject { ["map"] = map, ["reduce"] = reduce, ["type"] = type, ["source_type"] = source });
}
helpers["detect"] = typeResults;

var querySources = new JsonArray();
foreach (var collection in new[] { "Users", "Order_Lines", "Ünïcode", "Weird Name", "with\"quote", "tab\there", "1Users", "a\\b" })
{
    var c = new DocumentConventions { FindCollectionName = _ => collection };
    foreach (var sourceType in new[] { IndexSourceType.Documents, IndexSourceType.Counters, IndexSourceType.TimeSeries })
    {
        querySources.Add(new JsonObject
        {
            ["collection"] = collection,
            ["source_type"] = sourceType.ToString(),
            ["query_source"] = (string)getQuerySource.Invoke(null, new object[] { c, typeof(User), sourceType })!,
        });
    }
}
helpers["query_sources"] = querySources;

helpers["index_names"] = new JsonObject
{
    ["Users_ByName"] = new Users_ByName().IndexName,
    ["People_ByName"] = new People_ByName().IndexName,
    ["Orders_Totals"] = new Orders_Totals().IndexName,
};

var invalid = new JsonArray();
foreach (var (attempts, errors, refAttempts, refErrors, reduceAttempts, reduceErrors, stale) in new (long, long, long?, long?, long?, long?, bool)[]
{
    (0, 0, null, null, null, null, false),
    (10, 10, null, null, null, null, false),
    (10, 10, null, null, null, null, true),
    (10, 2, null, null, null, null, false),
    (5, 1, null, null, null, null, false),
    (5, 5, null, null, null, null, false),
    (200, 31, null, null, null, null, true),
    (200, 30, null, null, null, null, true),
    (50, 5, 50, 5, 10, 10, false),
    (3, 1, null, null, null, null, false),
    (6, 2, null, null, null, null, false),
})
{
    invalid.Add(new JsonObject
    {
        ["map_attempts"] = attempts,
        ["map_errors"] = errors,
        ["map_reference_attempts"] = refAttempts,
        ["map_reference_errors"] = refErrors,
        ["reduce_attempts"] = reduceAttempts,
        ["reduce_errors"] = reduceErrors,
        ["is_stale"] = stale,
        ["invalid"] = IndexFailureInformation.CheckIndexInvalid(attempts, errors, refAttempts, refErrors, reduceAttempts, reduceErrors, stale),
    });
}
helpers["check_index_invalid"] = invalid;

var failure = new IndexFailureInformation { Name = "Users/ByName", MapAttempts = 300, MapErrors = 100 };
var failureReduce = new IndexFailureInformation { Name = "Orders/Totals", MapAttempts = 300, MapErrors = 100, ReduceAttempts = 30, ReduceErrors = 7 };
helpers["failure_messages"] = new JsonArray(failure.GetErrorMessage(), failureReduce.GetErrorMessage());

// ---------------------------------------------------------------- requests
var simple = new IndexDefinition { Name = "Users/ByName", Maps = { "from u in docs.Users select new { u.Name }" } };
var js = new IndexDefinition { Name = "Users/ByNameJs", Maps = { "map('Users', function (u) { return { Name: u.Name }; })" } };

await Case("put_indexes", () => new PutIndexesOperation(simple).GetCommand(conventions, ctx));
await Case("put_indexes_mixed", () => new PutIndexesOperation(simple, js).GetCommand(conventions, ctx));
await Case("put_indexes_javascript", () => new PutIndexesOperation(js).GetCommand(conventions, ctx));
Error("put_indexes_no_name", () => new PutIndexesOperation(new IndexDefinition { Maps = { "from u in docs.Users select u" } }).GetCommand(conventions, ctx));
Error("put_indexes_none", () => new PutIndexesOperation());
Error("put_indexes_no_maps", () => new PutIndexesOperation(new IndexDefinition { Name = "x" }).GetCommand(conventions, ctx));
await Case("get_index", () => new GetIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("get_indexes", () => new GetIndexesOperation(5, 10).GetCommand(conventions, ctx));
await Case("get_index_names", () => new GetIndexNamesOperation(0, 25).GetCommand(conventions, ctx));
await Case("get_index_statistics", () => new GetIndexStatisticsOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("get_indexes_statistics", () => new GetIndexesStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_indexing_status", () => new GetIndexingStatusOperation().GetCommand(conventions, ctx));
await Case("get_index_errors", () => new GetIndexErrorsOperation().GetCommand(conventions, ctx));
await Case("get_index_errors_names", () => new GetIndexErrorsOperation(new[] { "Users/ByName", "a b+c" }).GetCommand(conventions, ctx));
await Case("get_index_errors_empty_names", () => new GetIndexErrorsOperation(new string[0]).GetCommand(conventions, ctx));
await Case("delete_index_errors", () => new DeleteIndexErrorsOperation().GetCommand(conventions, ctx));
await Case("delete_index_errors_names", () => new DeleteIndexErrorsOperation(new[] { "Users/ByName", "a b+c" }).GetCommand(conventions, ctx));
await Case("delete_index", () => new DeleteIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("disable_index", () => new DisableIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("disable_index_cluster_wide", () => new DisableIndexOperation("Users/ByName", true).GetCommand(conventions, ctx));
await Case("enable_index", () => new EnableIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("enable_index_cluster_wide", () => new EnableIndexOperation("Users/ByName", true).GetCommand(conventions, ctx));
await Case("reset_index", () => new ResetIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("reset_index_in_place", () => new ResetIndexOperation("Users/ByName", IndexResetMode.InPlace).GetCommand(conventions, ctx));
await Case("reset_index_side_by_side", () => new ResetIndexOperation("Users/ByName", IndexResetMode.SideBySide).GetCommand(conventions, ctx));
await Case("set_indexes_lock", () => new SetIndexesLockOperation("Users/ByName", IndexLockMode.LockedIgnore).GetCommand(conventions, ctx));
await Case("set_indexes_lock_parameters", () => new SetIndexesLockOperation(new SetIndexesLockOperation.Parameters
{
    IndexNames = new[] { "Users/ByName", "Orders/Totals" },
    Mode = IndexLockMode.LockedError,
}).GetCommand(conventions, ctx));
Error("set_indexes_lock_auto", () => new SetIndexesLockOperation("auto/Users/ByName", IndexLockMode.Unlock));
Error("set_indexes_lock_empty", () => new SetIndexesLockOperation(new SetIndexesLockOperation.Parameters { IndexNames = new string[0] }));
await Case("set_indexes_priority", () => new SetIndexesPriorityOperation("Users/ByName", IndexPriority.Low).GetCommand(conventions, ctx));
await Case("set_indexes_priority_parameters", () => new SetIndexesPriorityOperation(new SetIndexesPriorityOperation.Parameters
{
    IndexNames = new[] { "Users/ByName", "Auto/Users/ByAge" },
    Priority = IndexPriority.High,
}).GetCommand(conventions, ctx));
Error("set_indexes_priority_empty", () => new SetIndexesPriorityOperation(new SetIndexesPriorityOperation.Parameters { IndexNames = new string[0] }));
await Case("start_index", () => new StartIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("stop_index", () => new StopIndexOperation("Users/ByName é").GetCommand(conventions, ctx));
await Case("start_indexing", () => new StartIndexingOperation().GetCommand(conventions, ctx));
await Case("stop_indexing", () => new StopIndexingOperation().GetCommand(conventions, ctx));
await Case("get_terms", () => new GetTermsOperation("Users/ByName é", "Name x", null).GetCommand(conventions, ctx));
await Case("get_terms_from", () => new GetTermsOperation("Users/ByName", "Name", "a b/c", 128).GetCommand(conventions, ctx));
await Case("index_has_changed", () => new IndexHasChangedOperation(simple).GetCommand(conventions, ctx));
Error("index_has_changed_no_name", () => new IndexHasChangedOperation(new IndexDefinition { Name = " ", Maps = { "from u in docs.Users select u" } }).GetCommand(conventions, ctx));
await Case("get_index_performance_statistics", () => new GetIndexPerformanceStatisticsOperation().GetCommand(conventions, ctx));
await Case("get_index_performance_statistics_names", () => new GetIndexPerformanceStatisticsOperation(new[] { "Users/ByName", "a b+c" }).GetCommand(conventions, ctx));
await Case("index_creation_put", () => new PutIndexesOperation(CreateIndexesToAdd(new Users_ByName(), new Users_ByNameJs())).GetCommand(conventions, ctx));

// ---------------------------------------------------------------- write
var jsonOptions = new JsonSerializerOptions
{
    WriteIndented = true,
    Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
};
var noBom = new UTF8Encoding(false);
File.WriteAllText(Path.Combine(outDir, "requests.json"), requests.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", noBom);
File.WriteAllText(Path.Combine(outDir, "definitions.json"), definitions.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", noBom);
File.WriteAllText(Path.Combine(outDir, "helpers.json"), helpers.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", noBom);
File.WriteAllText(Path.Combine(outDir, "others.json"), others.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", noBom);
Console.WriteLine($"wrote {requests.Count} requests, {definitions.Count} definitions");

// ---------------------------------------------------------------- entities and tasks
public class User
{
    public string Id { get; set; }
    public string Name { get; set; }
    public string LastName { get; set; }
    public int Age { get; set; }
    public double Latitude { get; set; }
    public double Longitude { get; set; }
    public string Wkt { get; set; }
}

public class Company
{
    public string Id { get; set; }
    public string Name { get; set; }
}

public class Order
{
    public string Id { get; set; }
    public string Company { get; set; }
}

public class Users_ByName : AbstractIndexCreationTask<User>
{
    public Users_ByName()
    {
        Map = users => from u in users select new { u.Name, u.LastName };
        Index(x => x.Name, FieldIndexing.Search);
        Store(x => x.Name, FieldStorage.Yes);
        Analyze(x => x.Name, "StandardAnalyzer");
        TermVector(x => x.Name, FieldTermVector.WithPositionsAndOffsets);
        Suggestion(x => x.Name);
        Index("LastName", FieldIndexing.Exact);
        Store("LastName", FieldStorage.No);
    }
}

public class Users_Full : AbstractIndexCreationTask<User>
{
    public Users_Full()
    {
        Map = users => from u in users select new { u.Name, Location = CreateSpatialField(u.Latitude, u.Longitude), u.Wkt };
        Spatial("Location", f => f.Geography.QuadPrefixTreeIndex(12, SpatialUnits.Miles));
        Spatial("Wkt", f => f.Cartesian.QuadPrefixTreeIndex(5, new SpatialBounds(0, 0, 100, 200)));
        StoreAllFields(FieldStorage.Yes);
        Priority = IndexPriority.High;
        LockMode = IndexLockMode.LockedIgnore;
        DeploymentMode = IndexDeploymentMode.Rolling;
        State = IndexState.Idle;
        SearchEngineType = Raven.Client.Documents.Indexes.SearchEngineType.Corax;
        ArchivedDataProcessingBehavior = Raven.Client.Documents.DataArchival.ArchivedDataProcessingBehavior.IncludeArchived;
        Configuration["Indexing.MapBatchSize"] = "128";
        AdditionalSources = new Dictionary<string, string> { ["Helper"] = "public static class Helper { }" };
        AddAssembly(AdditionalAssembly.FromNuGet("Bogus", "34.0.2", "https://api.nuget.org/v3/index.json", new HashSet<string> { "Bogus" }));
        AddAssembly(AdditionalAssembly.FromRuntime("System.Net.Http"));
        CompoundField("Name", "Wkt");
    }
}

public class Orders_Totals : AbstractIndexCreationTask<Order, Orders_Totals.Result>
{
    public class Result
    {
        public string Company { get; set; }
        public int Count { get; set; }
    }

    public Orders_Totals()
    {
        Map = orders => from o in orders select new { o.Company, Count = 1 };
        Reduce = results => from r in results group r by r.Company into g select new { Company = g.Key, Count = g.Sum(x => x.Count) };
        OutputReduceToCollection = "OrderTotals";
        PatternReferencesCollectionName = "OrderTotalsReferences";
        PatternForOutputReduceToCollectionReferences = x => $"reports/{x.Company}";
        Store(x => x.Count, FieldStorage.Yes);
    }
}

// IndexDefinitionBuilder copies PatternReferencesCollectionName into
// PatternForOutputReduceToCollectionReferences when no pattern is set.
public class Orders_PatternBug : AbstractIndexCreationTask<Order, Orders_Totals.Result>
{
    public Orders_PatternBug()
    {
        Map = orders => from o in orders select new { o.Company, Count = 1 };
        Reduce = results => from r in results group r by r.Company into g select new { Company = g.Key, Count = g.Sum(x => x.Count) };
        OutputReduceToCollection = "OrderTotals";
        PatternReferencesCollectionName = "OrderTotalsReferences";
    }
}

public class People_ByName : AbstractMultiMapIndexCreationTask
{
    public People_ByName()
    {
        AddMap<User>(users => from u in users select new { u.Name });
        AddMap<Company>(companies => from c in companies select new { c.Name });
        Index("Name", FieldIndexing.Search);
    }
}

public class Users_ByNameJs : AbstractJavaScriptIndexCreationTask
{
    public Users_ByNameJs()
    {
        Maps = new HashSet<string> { "map('Users', function (u) { return { Name: u.Name, Count: 1 }; })" };
        Reduce = "groupBy(x => x.Name).aggregate(g => ({ Name: g.key, Count: g.values.reduce((a, v) => a + v.Count, 0) }))";
        Fields = new Dictionary<string, IndexFieldOptions> { ["Name"] = new IndexFieldOptions { Indexing = FieldIndexing.Search } };
        Priority = IndexPriority.Low;
    }
}

public class Companies_ByCounter : AbstractCountersIndexCreationTask<Company>
{
    public Companies_ByCounter()
    {
        AddMap("HeartRate", counters => from c in counters select new { HeartBeat = c.Value, c.Name, User = c.DocumentId });
    }
}

public class Counters_All : AbstractCountersIndexCreationTask<object>
{
    public Counters_All()
    {
        AddMapForAll(counters => from c in counters select new { c.Value, c.Name });
    }
}

public class Counters_MultiMap : AbstractMultiMapCountersIndexCreationTask
{
    public Counters_MultiMap()
    {
        AddMap<Company>("Heart Rate", counters => from c in counters select new { c.Value });
        AddMap<User>("Likes", counters => from c in counters select new { c.Value });
    }
}

public class Companies_ByCounterJs : AbstractJavaScriptCountersIndexCreationTask
{
    public Companies_ByCounterJs()
    {
        Maps = new HashSet<string> { "counters.map('Companies', 'HeartRate', function (counter) { return { HeartBeat: counter.Value, Name: counter.Name, User: counter.DocumentId }; })" };
    }
}

public class Companies_ByTimeSeries : AbstractTimeSeriesIndexCreationTask<Company>
{
    public Companies_ByTimeSeries()
    {
        AddMap("HeartRate", segments => from ts in segments from entry in ts.Entries select new { HeartBeat = entry.Values[0], entry.Timestamp.Date, User = ts.DocumentId });
    }
}

public class TimeSeries_MultiMap : AbstractMultiMapTimeSeriesIndexCreationTask
{
    public TimeSeries_MultiMap()
    {
        AddMap<Company>("HeartRate", segments => from ts in segments from entry in ts.Entries select new { HeartBeat = entry.Values[0] });
        AddMap<User>("Heart \"Rate\"", segments => from ts in segments from entry in ts.Entries select new { HeartBeat = entry.Values[0] });
    }
}

public class Companies_ByTimeSeriesJs : AbstractJavaScriptTimeSeriesIndexCreationTask
{
    public Companies_ByTimeSeriesJs()
    {
        Maps = new HashSet<string> { "timeSeries.map('Companies', 'HeartRate', function (ts) { return ts.Entries.map(entry => ({ HeartBeat: entry.Values[0], User: ts.documentId })); })" };
    }
}
