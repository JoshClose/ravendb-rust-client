//! Queue sinks against a live server: added, read back from the database record, updated and
//! deleted. No broker runs; the sinks stay disabled.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Server/Etl/Sink/QueueSink.ts`
//! (`canSetupKafkaSink`, `canSetupRabbitMqSink`). The connection string is added with a raw
//! command (shaped like C#'s `QueueConnectionString.ToJson`) and the task is read from the
//! database record, until the connection-string and task-info operations are ported.
//!
//! Queue sinks need a license; the tests skip (with a note) when the server answers with a
//! `LicenseLimitException`.

use ravendb_client::documents::operations::etl::queue::QueueBrokerType;
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, OngoingTaskType,
};
use ravendb_client::documents::operations::queue_sink::{
    AddQueueSinkOperation, QueueSinkConfiguration, QueueSinkScript, UpdateQueueSinkOperation,
};
use ravendb_client::http::{RavenRequest, RequestBody, ServerNode};
use ravendb_client::prelude::*;
use ravendb_client::util::{RaftIdGenerator, url_encode};
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// `PUT /databases/{db}/admin/connection-strings` (a stand-in for
/// `PutConnectionStringOperation`).
struct PutConnectionString {
    body: Value,
    raft_id: String,
}

impl RavenCommand for PutConnectionString {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> ravendb_client::Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/connection-strings",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&self.body)?))
    }

    fn set_response(&mut self, _: Option<&[u8]>, _: bool) -> ravendb_client::Result<()> {
        Ok(())
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_id)
    }
}

/// `GET /admin/databases?name={db}`: the database record as the server sends it.
struct GetRecord {
    name: String,
    result: Option<Value>,
}

impl RavenCommand for GetRecord {
    type Result = Value;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> ravendb_client::Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/admin/databases?name={}",
            node.url,
            url_encode(&self.name)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _: bool) -> ravendb_client::Result<()> {
        self.result = response.and_then(|r| serde_json::from_slice(r).ok());
        Ok(())
    }

    fn into_result(self) -> Value {
        self.result.unwrap_or_default()
    }
}

async fn stored_sinks(
    store: &DocumentStore,
    database: &str,
) -> std::result::Result<Vec<QueueSinkConfiguration>, Box<dyn std::error::Error>> {
    let mut command = GetRecord {
        name: database.to_owned(),
        result: None,
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(serde_json::from_value(
        command.into_result()["QueueSinks"].clone(),
    )?)
}

/// Port of `setupQueueSink`: add a disabled sink, read it back, enable it with an update.
async fn setup_queue_sink(broker_type: QueueBrokerType, connection_string: Value) -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut put = PutConnectionString {
        body: connection_string,
        raft_id: RaftIdGenerator::new_id(),
    };
    store
        .request_executor(None)?
        .execute(&mut put, None)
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
        json!({
            "Name": "k1",
            "Type": "Queue",
            "BrokerType": "Kafka",
            "KafkaConnectionSettings": {
                "BootstrapServers": "localhost:9092",
                "UseRavenCertificate": false,
            },
            "RabbitMqConnectionSettings": null,
            "AzureQueueStorageConnectionSettings": null,
        }),
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_rabbit_mq_sink() -> TestResult {
    setup_queue_sink(
        QueueBrokerType::RabbitMq,
        json!({
            "Name": "k1",
            "Type": "Queue",
            "BrokerType": "RabbitMq",
            "KafkaConnectionSettings": null,
            "RabbitMqConnectionSettings": { "ConnectionString": "localhost:9050" },
            "AzureQueueStorageConnectionSettings": null,
        }),
    )
    .await
}
