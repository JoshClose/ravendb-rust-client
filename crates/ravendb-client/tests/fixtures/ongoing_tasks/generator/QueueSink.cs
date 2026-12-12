using Raven.Client.Documents.Operations.ETL.Queue;
using Raven.Client.Documents.Operations.QueueSink;

public static class QueueSink
{
    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

        var configuration = new QueueSinkConfiguration
        {
            Name = "sink",
            BrokerType = QueueBrokerType.Kafka,
            ConnectionStringName = "kafka",
            MentorNode = "A",
            PinToMentorNode = true,
            TaskId = 4,
            Scripts =
            {
                new QueueSinkScript { Name = "users", Queues = { "users", "people" }, Script = "put(this.Id, this)" },
                new QueueSinkScript { Name = "orders", Queues = { "orders" }, Script = "put(this.Id, this)", Disabled = true },
            },
        };

        fx.Serialized("queue_sink_configuration", configuration);
        fx.Serialized("queue_sink_configuration_default", new QueueSinkConfiguration());
        fx.Dynamic("queue_sink_configuration_to_json", configuration.ToJson());
        fx.Dynamic("queue_sink_process_state", new QueueSinkProcessState { NodeTag = "A", ConfigurationName = "sink", ScriptName = "users" }.ToJson());

        await fx.Case("add_queue_sink", () => new AddQueueSinkOperation<QueueConnectionString>(configuration).GetCommand(c, ctx));
        await fx.Case("update_queue_sink", () => new UpdateQueueSinkOperation<QueueConnectionString>(4, configuration).GetCommand(c, ctx));
    }
}
