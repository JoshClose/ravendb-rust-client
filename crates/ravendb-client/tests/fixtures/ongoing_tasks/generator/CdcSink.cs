using Raven.Client.Documents.Operations.CdcSink;

// The CDC sink area (7.2 only): configurations and the add and update operations.
public static class CdcSink
{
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
    }
}
