using Raven.Client.Documents.Operations.CdcSink;
using Raven.Client.Documents.Operations.CdcSink.Schema;
using Raven.Client.Documents.Operations.ETL.SQL;
using Sparrow.Json.Parsing;

// The CDC sink area (7.2 only): configurations, the add and update operations, and the
// schema and test operations. The latter are internal in RavenDB.Client, so they are built
// and called through reflection.
public static class CdcSink
{
    private const string SchemaNs = "Raven.Client.Documents.Operations.CdcSink.Schema.";
    private const string TestNs = "Raven.Client.Documents.Operations.CdcSink.Test.";

    public static SqlConnectionString Postgres() => new()
    {
        Name = "pg-inline",
        ConnectionString = "Host=db;Port=5432;Username=cdc;Password=secret;Database=shop",
        FactoryName = "Npgsql",
    };

    // An instance of an internal type with these properties set.
    private static object Make(string typeName, params (string Name, object Value)[] properties)
    {
        var instance = Fixtures.Construct(typeName);
        foreach (var (name, value) in properties)
            instance.GetType().GetProperty(name, Fixtures.All)!.SetValue(instance, value);
        return instance;
    }

    private static object EnumValue(string typeName, string value) =>
        Enum.Parse(Fixtures.ClientAssembly.GetType(typeName, throwOnError: true)!, value);

    private static object Command(Fixtures fx, object operation) =>
        operation.GetType().GetMethod("GetCommand", Fixtures.All)!.Invoke(operation, new object[] { fx.Conventions, fx.Ctx })!;

    private static DynamicJsonValue ToJson(object value) =>
        (DynamicJsonValue)value.GetType().GetMethod("ToJson", Fixtures.All)!.Invoke(value, null)!;

    public static CdcSinkSourceSchema SourceSchema() => new()
    {
        CatalogName = "shop",
        HasPermissionToSetup = true,
        Warnings = { "the slot exists already" },
        Tables =
        {
            new CdcSinkSourceTable
            {
                SourceTableSchema = "public",
                SourceTableName = "orders",
                PrimaryKeyColumns = { "id" },
                IsCdcEnabled = true,
                Warnings = { "REPLICA IDENTITY is DEFAULT" },
                Columns =
                {
                    new CdcSinkSourceColumn { Name = "id", NativeType = "integer", IsPrimaryKey = true, IsCdcCapturable = true },
                    new CdcSinkSourceColumn { Name = "data", NativeType = "jsonb", SuggestedType = CdcColumnType.Json, IsCdcCapturable = true },
                    new CdcSinkSourceColumn { Name = "photo", NativeType = "bytea", SuggestedType = CdcColumnType.Attachment, IsCdcCapturable = true },
                    new CdcSinkSourceColumn { Name = "shape", NativeType = "geometry", UnsupportedReason = "no CDC mapping for this type" },
                },
                ForeignKeys =
                {
                    new CdcSinkSourceForeignKey { Columns = { "customer_id" }, ReferencedSchema = "public", ReferencedTable = "customers", ReferencedColumns = { "id" } },
                },
            },
            new CdcSinkSourceTable { SourceTableSchema = "public", SourceTableName = "log", UnsupportedReason = "not captured" },
        },
    };

    public static CdcSinkConfiguration Orders() => new()
    {
        Name = "orders-cdc",
        ConnectionStringName = "pg-cs",
        MentorNode = "A",
        SkipInitialLoad = true,
        Postgres = new CdcSinkPostgresSettings { PublicationName = "rvn_pub", SlotName = "rvn_slot" },
        Tables =
        {
            new CdcSinkTableConfig
            {
                CollectionName = "Orders",
                SourceTableSchema = "public",
                SourceTableName = "orders",
                PrimaryKeyColumns = { "id" },
                Columns =
                {
                    new CdcColumnMapping { Column = "id", Name = "Id" },
                    new CdcColumnMapping { Column = "data", Name = "Data", Type = CdcColumnType.Json },
                },
                Patch = "this.Total = this.Lines.length;",
                OnDelete = new CdcSinkOnDeleteConfig { Patch = "archive(this);", IgnoreDeletes = false },
                EmbeddedTables =
                {
                    new CdcSinkEmbeddedTableConfig
                    {
                        SourceTableName = "order_lines",
                        PropertyName = "Lines",
                        JoinColumns = { "order_id" },
                        PrimaryKeyColumns = { "line_id" },
                        Columns = { new CdcColumnMapping { Column = "line_id", Name = "LineId" }, new CdcColumnMapping { Column = "photo", Name = "Photo", Type = CdcColumnType.Attachment } },
                        Type = CdcSinkRelationType.Map,
                        CaseSensitiveKeys = true,
                    },
                },
                LinkedTables =
                {
                    new CdcSinkLinkedTableConfig { SourceTableName = "customers", PropertyName = "Customer", JoinColumns = { "customer_id" }, LinkedCollectionName = "Customers" },
                },
            },
        },
    };

    public static CdcSinkConfiguration Minimal() => new()
    {
        Name = "minimal",
        ConnectionStringName = "pg-cs",
        Disabled = true,
        Tables = { new CdcSinkTableConfig { CollectionName = "Users", SourceTableName = "users", PrimaryKeyColumns = { "id" }, Columns = { new CdcColumnMapping { Column = "id", Name = "Id" } } } },
    };

    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;
        fx.Serialized("orders_serialized", Orders());
        fx.Dynamic("orders_to_json", Orders().ToJson());
        fx.Serialized("minimal_serialized", Minimal());
        fx.Dynamic("minimal_to_json", Minimal().ToJson());
        await fx.Case("add", () => new AddCdcSinkOperation(Orders()).GetCommand(c, ctx));
        await fx.Case("update", () => new UpdateCdcSinkOperation(42, Minimal()).GetCommand(c, ctx));

        // Schema discovery: by an inline connection, and by a saved one with a schema filter.
        await fx.Case("schema_connection", () => Command(fx,
            Fixtures.Construct(SchemaNs + "GetCdcSinkSchemaOperation", Postgres(), null)));
        await fx.Case("schema_name", () => Command(fx,
            Fixtures.Construct(SchemaNs + "GetCdcSinkSchemaOperation", "pg-cs", new[] { "public", "sales" })));
        fx.Dynamic("source_schema_to_json", SourceSchema().ToJson());
        fx.Dynamic("source_schema_failed_to_json", new CdcSinkSourceSchema { Errors = { "wal_level is not logical" } }.ToJson());

        // The mapping preview: the request's defaults, and every property set.
        await fx.Case("test_mapping_defaults", () => Command(fx,
            Fixtures.Construct(TestNs + "TestCdcSinkMappingOperation",
                Make(TestNs + "TestCdcSinkMappingRequest",
                    ("Configuration", Orders()),
                    ("SourceTableName", "orders")))));
        await fx.Case("test_mapping_by_key", () => Command(fx,
            Fixtures.Construct(TestNs + "TestCdcSinkMappingOperation",
                Make(TestNs + "TestCdcSinkMappingRequest",
                    ("Configuration", Minimal()),
                    ("Connection", Postgres()),
                    ("SourceTableSchema", "public"),
                    ("SourceTableName", "users"),
                    ("RowSelector", EnumValue(TestNs + "TestCdcSinkRowSelector", "ByPrimaryKey")),
                    ("PrimaryKeyValues", new[] { "7", "a b" }),
                    ("Operation", EnumValue(TestNs + "TestCdcSinkOperation", "Delete")),
                    ("MaxRows", 1)))));
        await fx.Case("test_mapping_first_rows", () => Command(fx,
            Fixtures.Construct(TestNs + "TestCdcSinkMappingOperation",
                Make(TestNs + "TestCdcSinkMappingRequest",
                    ("Configuration", Orders()),
                    ("SourceTableSchema", "public"),
                    ("SourceTableName", "orders"),
                    ("MaxRows", 25)))));
        fx.Dynamic("mapping_result_to_json", ToJson(Make(TestNs + "TestCdcSinkMappingResult",
            ("Results", Results()),
            ("Errors", new List<string> { "row 3 could not be read" }),
            ("Warnings", new List<string> { "embedded tables are not exercised" }))));

        // The dry run: by the saved connection string, and by an inline one.
        await fx.Case("verify", () => Command(fx,
            Fixtures.Construct(TestNs + "VerifyCdcSinkOperation",
                Make(TestNs + "CdcTestRequest", ("Configuration", Orders())))));
        await fx.Case("verify_connection", () => Command(fx,
            Fixtures.Construct(TestNs + "VerifyCdcSinkOperation",
                Make(TestNs + "CdcTestRequest", ("Configuration", Minimal()), ("Connection", Postgres())))));
        fx.Dynamic("test_result_to_json", ToJson(Make(TestNs + "CdcTestResult",
            ("Success", true),
            ("CompletedTables", new List<string> { "public.orders", "public.order_lines" }),
            ("Warnings", new List<string> { "REPLICA IDENTITY FULL is not set" }))));
        fx.Dynamic("test_result_failed_to_json", ToJson(Make(TestNs + "CdcTestResult",
            ("Error", "the source is unreachable"))));
    }

    // A List<TestCdcSinkRowResult> (an internal type): an upserted row and a deleted one.
    private static object Results()
    {
        var rowType = Fixtures.ClientAssembly.GetType(TestNs + "TestCdcSinkRowResult", throwOnError: true)!;
        var list = (System.Collections.IList)Activator.CreateInstance(typeof(List<>).MakeGenericType(rowType))!;
        list.Add(Make(TestNs + "TestCdcSinkRowResult",
            ("DocumentId", "Orders/1"),
            ("Document", "{\"Id\":1}"),
            ("SourceRow", "{\"id\":1}"),
            ("DebugOutput", new List<string> { "saw 1" })));
        list.Add(Make(TestNs + "TestCdcSinkRowResult",
            ("DocumentId", "Orders/2"),
            ("WouldDelete", true),
            ("IgnoreDeletes", true),
            ("Error", "the patch threw")));
        return list;
    }
}
