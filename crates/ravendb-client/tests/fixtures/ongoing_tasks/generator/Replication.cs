using Raven.Client.Documents.Operations.Replication;

public static class Replication
{
    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

        // ---------------------------------------------------------------- DTOs
        var external = new ExternalReplication("target", "cs")
        {
            Name = "to-target",
            Url = "http://b:8080//",
            TaskId = 7,
            MentorNode = "B",
            PinToMentorNode = true,
            DelayReplicationFor = TimeSpan.FromMinutes(90),
        };
        fx.Dynamic("external_replication", external.ToJson());
        fx.Dynamic("external_replication_default", new ExternalReplication().ToJson());

        var sink = new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            Name = "sink",
            Url = "http://c:8080/",
            Mode = PullReplicationMode.HubToSink | PullReplicationMode.SinkToHub,
            AllowedHubToSinkPaths = new[] { "users/*" },
            AllowedSinkToHubPaths = new[] { "orders/*", "x" },
            CertificateWithPrivateKey = "Y2VydA==",
            CertificatePassword = "secret",
            AccessName = "access",
        };
        fx.Dynamic("pull_replication_as_sink", sink.ToJson());
        fx.Dynamic("pull_replication_as_sink_none_mode", new PullReplicationAsSink { HubName = "hub", Mode = PullReplicationMode.None }.ToJson());

        var definition = new PullReplicationDefinition("hub", TimeSpan.FromSeconds(30), "A")
        {
            TaskId = 3,
            Disabled = true,
            PinToMentorNode = true,
            Mode = PullReplicationMode.SinkToHub,
            WithFiltering = true,
            PreventDeletionsMode = PreventDeletionsMode.PreventSinkToHubDeletions,
        };
        fx.Dynamic("pull_replication_definition", definition.ToJson());
        fx.Dynamic("pull_replication_definition_default", new PullReplicationDefinition("hub").ToJson());

        fx.Dynamic("internal_replication", new InternalReplication { NodeTag = "B", Url = "http://b:8080/", Database = "db" }.ToJson());

        fx.Dynamic("replication_hub_access", new ReplicationHubAccess
        {
            Name = "access",
            CertificateBase64 = "Y2VydA==",
            AllowedHubToSinkPaths = new[] { "users/*" },
            AllowedSinkToHubPaths = null,
        }.ToJson());

        // ---------------------------------------------------------------- commands
        await fx.Case("update_external_replication", () => new UpdateExternalReplicationOperation(external).GetCommand(c, ctx));
        await fx.Case("update_external_replication_default", () => new UpdateExternalReplicationOperation(new ExternalReplication("target", "cs")).GetCommand(c, ctx));
        await fx.Case("external_replication_null_connection_string", () => new ExternalReplication("target", ""));
        await fx.Case("external_replication_null_database", () => new ExternalReplication(null, "cs"));

        await fx.Case("put_pull_replication_as_hub_name", () => new PutPullReplicationAsHubOperation("hub").GetCommand(c, ctx));
        await fx.Case("put_pull_replication_as_hub_definition", () => new PutPullReplicationAsHubOperation(definition).GetCommand(c, ctx));
        await fx.Case("put_pull_replication_as_hub_empty_name", () => new PutPullReplicationAsHubOperation(""));
        await fx.Case("put_pull_replication_as_hub_empty_definition_name", () => new PutPullReplicationAsHubOperation(new PullReplicationDefinition()));

        await fx.Case("update_pull_replication_as_sink", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            Name = "sink",
            AllowedHubToSinkPaths = new[] { " users/* ", "", "  " },
            AllowedSinkToHubPaths = new[] { " " },
        }).GetCommand(c, ctx));
        await fx.Case("update_pull_replication_as_sink_server_certificate", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            Mode = PullReplicationMode.SinkToHub,
            AccessName = "access",
        }, useServerCertificate: true).GetCommand(c, ctx));
        await fx.Case("update_pull_replication_as_sink_certificate_and_server_certificate", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            CertificateWithPrivateKey = "Y2VydA==",
        }, useServerCertificate: true));
        await fx.Case("update_pull_replication_as_sink_invalid_base64", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            CertificateWithPrivateKey = "fake-certificate-data",
        }));
        await fx.Case("update_pull_replication_as_sink_no_hub_name", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink
        {
            ConnectionStringName = "cs",
        }).GetCommand(c, ctx).CreateRequest(ctx, fx.Node, out _));
        await fx.Case("update_pull_replication_as_sink_invalid_path", () => new UpdatePullReplicationAsSinkOperation(new PullReplicationAsSink("hub-db", "hub-cs", "hub")
        {
            AllowedHubToSinkPaths = new[] { "users*" },
        }).GetCommand(c, ctx).CreateRequest(ctx, fx.Node, out _));

        await fx.Case("register_replication_hub_access", () => new RegisterReplicationHubAccessOperation("my hub/ü", new ReplicationHubAccess
        {
            Name = "access",
            CertificateBase64 = "Y2VydA==",
            AllowedHubToSinkPaths = new[] { " users/* ", "" },
            AllowedSinkToHubPaths = new[] { "  " },
        }).GetCommand(c, ctx));
        await fx.Case("register_replication_hub_access_blank_hub", () => new RegisterReplicationHubAccessOperation(" ", new ReplicationHubAccess { Name = "access" }));
        await fx.Case("register_replication_hub_access_invalid_path", () => new RegisterReplicationHubAccessOperation("hub", new ReplicationHubAccess
        {
            Name = "access",
            AllowedSinkToHubPaths = new[] { "orders*" },
        }).GetCommand(c, ctx).CreateRequest(ctx, fx.Node, out _));

        await fx.Case("unregister_replication_hub_access", () => new UnregisterReplicationHubAccessOperation("my hub/ü", "AB CD").GetCommand(c, ctx));
        await fx.Case("unregister_replication_hub_access_blank_hub", () => new UnregisterReplicationHubAccessOperation(" ", "AB"));
        await fx.Case("unregister_replication_hub_access_blank_thumbprint", () => new UnregisterReplicationHubAccessOperation("hub", ""));

        await fx.Case("get_replication_hub_access", () => new GetReplicationHubAccessOperation("my hub/ü").GetCommand(c, ctx));
        await fx.Case("get_replication_hub_access_paging", () => new GetReplicationHubAccessOperation("hub", 10, 5).GetCommand(c, ctx));
        await fx.Case("get_replication_hub_access_blank_hub", () => new GetReplicationHubAccessOperation(" ").GetCommand(c, ctx));

        await fx.Case("get_replication_performance_statistics", () => new GetReplicationPerformanceStatisticsOperation().GetCommand(c, ctx));
    }
}
