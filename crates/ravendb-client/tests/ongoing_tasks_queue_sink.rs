//! Queue sinks against a live server: added, read back from the database record, updated and
//! deleted. No broker runs; the sinks stay disabled.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Server/Etl/Sink/QueueSink.ts`
//! (`canSetupKafkaSink`, `canSetupRabbitMqSink`), and (7.2) an Azure Service Bus sink set up
//! the same way. The task is read back from the database record and with
//! `GetOngoingTaskInfoOperation`.
//!
//! Queue sinks need a license; the tests skip (with a note) when the server answers with a
//! `LicenseLimitException`.

use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
use ravendb_client::documents::operations::etl::queue::{
    AzureServiceBusConnectionSettings, KafkaConnectionSettings, QueueBrokerType,
    QueueConnectionString, RabbitMqConnectionSettings,
};
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, GetOngoingTaskInfoOperation, OngoingTask, OngoingTaskState,
    OngoingTaskType,
};
use ravendb_client::documents::operations::queue_sink::{
    AddQueueSinkOperation, AzureServiceBusSinkSource, QueueSinkConfiguration, QueueSinkScript,
    UpdateQueueSinkOperation,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn stored_sinks(
    store: &DocumentStore,
    database: &str,
) -> ravendb_client::Result<Vec<QueueSinkConfiguration>> {
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?
        .expect("the test database exists");
    Ok(record.queue_sinks.clone())
}

/// Port of `setupQueueSink`: add a disabled sink, read it back, enable it with an update.
async fn setup_queue_sink(
    broker_type: QueueBrokerType,
    connection_string: QueueConnectionString,
) -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;

    let mut configuration = QueueSinkConfiguration::new("QueueSink", "k1", broker_type.clone());
    configuration.disabled = true;
    configuration.scripts = vec![QueueSinkScript::new("Script #1", ["users"], "this.a = 5")];
    let added = match store
        .maintenance()
        .send(AddQueueSinkOperation::new(configuration))
        .await
    {
        Ok(added) => added,
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a queue sink test: the server's license has no queue sinks");
            store.close().await;
            db.delete().await?;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    assert!(added.task_id > 0);
    assert!(added.raft_command_index > 0);

    let sinks = stored_sinks(&store, db.name()).await?;
    assert_eq!(sinks.len(), 1);
    let mut sink = sinks[0].clone();
    assert_eq!(sink.task_id, added.task_id);
    assert_eq!(sink.broker_type, broker_type);
    assert_eq!(sink.connection_string_name.as_deref(), Some("k1"));
    assert_eq!(sink.name.as_deref(), Some("QueueSink"));
    assert!(sink.disabled);
    assert_eq!(sink.scripts.len(), 1);
    assert_eq!(sink.scripts[0].queues, ["users"]);
    assert_eq!(sink.scripts[0].script.as_deref(), Some("this.a = 5"));

    // The ongoing-task information of the sink, by id and by name.
    let info = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::new(
            added.task_id,
            OngoingTaskType::QueueSink,
        )?)
        .await?;
    let Some(OngoingTask::QueueSink(info)) = info else {
        panic!("expected a queue sink, got {info:?}");
    };
    assert_eq!(info.task_id, added.task_id);
    assert_eq!(info.task_name.as_deref(), Some("QueueSink"));
    assert_eq!(info.task_state, OngoingTaskState::Disabled);
    assert_eq!(info.broker_type, broker_type);
    assert_eq!(info.connection_string_name.as_deref(), Some("k1"));
    assert_eq!(
        info.configuration.as_ref().map(|c| c.scripts.len()),
        Some(1)
    );
    let by_name = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::by_name(
            "QueueSink",
            OngoingTaskType::QueueSink,
        ))
        .await?
        .expect("the sink exists by name");
    assert_eq!(by_name.task_id(), added.task_id);

    // Update: a second script; the task stays disabled (no broker runs here).
    sink.scripts.push(QueueSinkScript::new(
        "Script #2",
        ["orders"],
        "put(this.Id, this)",
    ));
    let updated = store
        .maintenance()
        .send(UpdateQueueSinkOperation::new(added.task_id, sink))
        .await?;
    assert!(updated.raft_command_index > added.raft_command_index);
    let sinks = stored_sinks(&store, db.name()).await?;
    assert_eq!(sinks.len(), 1);
    assert_eq!(sinks[0].scripts.len(), 2);
    assert_eq!(sinks[0].scripts[1].name.as_deref(), Some("Script #2"));

    store
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(
            updated.task_id,
            OngoingTaskType::QueueSink,
        ))
        .await?;
    assert!(stored_sinks(&store, db.name()).await?.is_empty());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_kafka_sink() -> TestResult {
    setup_queue_sink(
        QueueBrokerType::Kafka,
        QueueConnectionString::kafka("k1", KafkaConnectionSettings::new("localhost:9092")),
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_rabbit_mq_sink() -> TestResult {
    setup_queue_sink(
        QueueBrokerType::RabbitMq,
        QueueConnectionString::rabbit_mq("k1", RabbitMqConnectionSettings::new("localhost:9050")),
    )
    .await
}

/// 7.2: an Azure Service Bus sink (its queue entries are what `AzureServiceBusSinkSource`
/// builds).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_azure_service_bus_sink() -> TestResult {
    assert_eq!(AzureServiceBusSinkSource::queue("users")?, "users");
    setup_queue_sink(
        QueueBrokerType::AzureServiceBus,
        QueueConnectionString::azure_service_bus(
            "k1",
            AzureServiceBusConnectionSettings::passwordless("rvn-test.servicebus.windows.net"),
        ),
    )
    .await
}
