//! External replication, pull replication (hub and sink), hub accesses and replication
//! performance statistics against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Utils/ReplicationTestContext.ts`
//! (setting up external replication and waiting for a document),
//! `test/Ported/Server/Replication/ReplicationPerformanceStatisticsTest.ts`,
//! `test/Ported/Server/Replication/PullReplicationTest.ts` (define a hub and a sink, pull
//! replication works) and `test/Ported/FilteredReplicationTest.ts` (hub accesses), and from
//! the Python client's `tests/jvm_migrated_tests/client_tests/replication_tests/`
//! `test_pull_replication.py` and `test_pull_replication_secured.py` (MIT). Sessions and
//! connection-string operations are replaced by raw commands until those areas are ported.
//!
//! Replication tasks need a license; those tests skip (with a note) when the server answers
//! with a `LicenseLimitException`. The test servers are unsecured, so the hub stays
//! `HubToSink` without filtering (`SinkToHub` and filtering need a secured server), and the
//! hub access uses a static certificate instead of one from the secured-only
//! `/admin/pull-replication/generate-certificate` endpoint.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, OngoingTaskType,
};
use ravendb_client::documents::operations::replication::{
    ExternalReplication, GetReplicationHubAccessOperation,
    GetReplicationPerformanceStatisticsOperation, PullReplicationAsSink, PullReplicationDefinition,
    PullReplicationMode, PutPullReplicationAsHubOperation, RegisterReplicationHubAccessOperation,
    ReplicationHubAccess, UnregisterReplicationHubAccessOperation,
    UpdateExternalReplicationOperation, UpdatePullReplicationAsSinkOperation,
};
use ravendb_client::documents::replication::ReplicationNode;
use ravendb_client::http::{RavenRequest, RequestBody, ServerNode};
use ravendb_client::prelude::*;
use ravendb_client::util::{RaftIdGenerator, url_encode};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// `PUT /databases/{db}/admin/connection-strings` with a body shaped like C#'s
/// `ConnectionString.ToJson` (a stand-in for `PutConnectionStringOperation`).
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

/// A throwaway self-signed certificate (CN `ravendb-rust-test-client`; the same one
/// `tests/security.rs` uses), as the base64 DER a hub access takes. The Node.js tests generate
/// one with `/admin/pull-replication/generate-certificate`, which only a secured server
/// offers.
const SINK_CERTIFICATE_BASE64: &str = concat!(
    "MIIBwDCCAWWgAwIBAgIUDfqt2udkytBPio+ND3rLqnupCaUwCgYIKoZIzj0EAwIw",
    "IzEhMB8GA1UEAwwYcmF2ZW5kYi1ydXN0LXRlc3QtY2xpZW50MCAXDTI2MTIxMTIy",
    "MzAzM1oYDzIxMjYxMTE3MjIzMDMzWjAjMSEwHwYDVQQDDBhyYXZlbmRiLXJ1c3Qt",
    "dGVzdC1jbGllbnQwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQddBP8ed0cwf7Q",
    "JHgx+HXK5xmxIf1FHWhI2RE6NtiOADWzASb6nGqkTHomv1tmwxjfiGEjmgUk8nyb",
    "2PV19S7Co3UwczAdBgNVHQ4EFgQUyN39DAdz76GYqaelVben1CnLx4MwHwYDVR0j",
    "BBgwFoAUyN39DAdz76GYqaelVben1CnLx4MwDwYDVR0TAQH/BAUwAwEB/zATBgNV",
    "HSUEDDAKBggrBgEFBQcDAjALBgNVHQ8EBAMCB4AwCgYIKoZIzj0EAwIDSQAwRgIh",
    "AND5w/G0MZ/YkYmk6p1SazQ+nyjmv+D9CKbg3fqDWA0PAiEAjTDUxiD3ZEpQN3sH",
    "bL3lP66VGxwXhpnArKdGNjaS0Qc=",
);

/// Adds a RavenDB connection string named `name` on `store`'s database, to `database` on
/// `url`.
async fn put_raven_connection_string(
    store: &DocumentStore,
    name: &str,
    database: &str,
    url: &str,
) -> ravendb_client::Result<()> {
    let mut command = PutConnectionString {
        body: json!({
            "Name": name,
            "Type": "Raven",
            "Database": database,
            "TopologyDiscoveryUrls": [url],
        }),
        raft_id: RaftIdGenerator::new_id(),
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn record(store: &DocumentStore, database: &str) -> ravendb_client::Result<Value> {
    let mut command = GetRecord {
        name: database.to_owned(),
        result: None,
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command.into_result())
}

async fn put_document(
    store: &DocumentStore,
    id: &str,
    document: &Value,
) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(id, None, document)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

/// Port of `ReplicationTestContext.waitForDocumentToReplicate`.
async fn wait_for_document(
    store: &DocumentStore,
    id: &str,
    timeout: Duration,
) -> ravendb_client::Result<Option<Value>> {
    let executor = store.request_executor(None)?;
    let deadline = Instant::now() + timeout;
    loop {
        let mut command = GetDocumentsCommand::new(id);
        executor.execute(&mut command, None).await?;
        if let Some(document) = command
            .into_result()
            .and_then(|r| r.results.into_iter().next())
            .filter(|d| !d.is_null())
        {
            return Ok(Some(document));
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `Ok(None)` (after a note) when the server's license doesn't allow the feature.
fn licensed<T>(
    result: ravendb_client::Result<T>,
    feature: &str,
) -> ravendb_client::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a test: the server's license doesn't allow {feature}");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Port of `ReplicationTestContext.setupReplication`: replicates `source` to `destination`.
async fn setup_replication(
    source: &DocumentStore,
    destination: &ravendb_test_driver::TestDatabase,
) -> ravendb_client::Result<Option<i64>> {
    let connection_string = format!("ConnectionString-{}", destination.name());
    put_raven_connection_string(
        source,
        &connection_string,
        destination.name(),
        destination.server_url(),
    )
    .await?;
    let mut watcher = ExternalReplication::new(destination.name(), &connection_string)?;
    watcher.name = Some(format!("to {}", destination.name()));
    let result = source
        .maintenance()
        .send(UpdateExternalReplicationOperation::new(watcher))
        .await;
    Ok(licensed(result, "external replication")?.map(|r| r.task_id))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_empty_statistics_when_there_is_no_replication() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let stats = store
        .maintenance()
        .send(GetReplicationPerformanceStatisticsOperation::new())
        .await?;
    assert!(stats.outgoing.unwrap_or_default().is_empty());
    assert!(stats.incoming.unwrap_or_default().is_empty());
    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn external_replication_replicates_documents_and_reports_statistics() -> TestResult {
    let source_db = ravendb_test_driver::database().await?;
    let destination_db = ravendb_test_driver::database().await?;
    let source = source_db.store()?;
    let destination = destination_db.store()?;

    let Some(task_id) = setup_replication(&source, &destination_db).await? else {
        return Ok(());
    };
    assert!(task_id > 0);

    put_document(
        &source,
        "users/1",
        &json!({ "name": "John Dow", "age": 30 }),
    )
    .await?;
    put_document(
        &source,
        "users/2",
        &json!({ "name": "Jane Dow", "age": 31 }),
    )
    .await?;
    let user = wait_for_document(&destination, "users/1", Duration::from_secs(30))
        .await?
        .expect("users/1 replicated");
    assert_eq!(user["name"], "John Dow");
    assert!(
        wait_for_document(&destination, "users/2", Duration::from_secs(10))
            .await?
            .is_some()
    );

    // The task as the database record stores it reads back into an ExternalReplication.
    let record = record(&source, source_db.name()).await?;
    let stored: Vec<ExternalReplication> =
        serde_json::from_value(record["ExternalReplications"].clone())?;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].task_id, task_id);
    assert_eq!(stored[0].database(), Some(destination_db.name()));
    assert_eq!(
        stored[0].connection_string_name.as_deref(),
        Some(format!("ConnectionString-{}", destination_db.name()).as_str())
    );

    // Port of ReplicationPerformanceStatisticsTest.can_get_performance_stats.
    let stats1 = source
        .maintenance()
        .send(GetReplicationPerformanceStatisticsOperation::new())
        .await?;
    let stats2 = destination
        .maintenance()
        .send(GetReplicationPerformanceStatisticsOperation::new())
        .await?;
    let outgoing = stats1.outgoing.unwrap_or_default();
    assert!(!outgoing.is_empty());
    assert!(stats1.incoming.unwrap_or_default().is_empty());
    assert!(stats2.outgoing.unwrap_or_default().is_empty());
    let incoming = stats2.incoming.unwrap_or_default();
    assert!(!incoming.is_empty());
    assert!(outgoing[0].destination.is_some());
    let performance = outgoing[0].performance.clone().unwrap_or_default();
    assert!(!performance.is_empty());
    assert!(performance[0].started.timestamp() > 0);
    assert!(incoming[0].source.is_some());
    assert!(
        !incoming[0]
            .performance
            .clone()
            .unwrap_or_default()
            .is_empty()
    );

    // Update the task: same id, now delayed and disabled.
    let mut watcher = stored[0].clone();
    watcher.delay_replication_for = Duration::from_secs(60);
    watcher.disabled = true;
    let updated = source
        .maintenance()
        .send(UpdateExternalReplicationOperation::new(watcher))
        .await?;
    assert_eq!(updated.task_id, task_id);
    let record = self::record(&source, source_db.name()).await?;
    let stored: Vec<ExternalReplication> =
        serde_json::from_value(record["ExternalReplications"].clone())?;
    assert_eq!(stored.len(), 1);
    assert!(stored[0].disabled);
    assert_eq!(stored[0].delay_replication_for, Duration::from_secs(60));

    source
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(
            task_id,
            OngoingTaskType::Replication,
        ))
        .await?;

    source.close().await;
    destination.close().await;
    source_db.delete().await?;
    destination_db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn pull_replication_hub_and_sink_replicate_documents() -> TestResult {
    let hub_db = ravendb_test_driver::database().await?;
    let sink_db = ravendb_test_driver::database().await?;
    let hub = hub_db.store()?;
    let sink = sink_db.store()?;

    // Port of PullReplicationTest.canDefinePullReplication.
    let Some(defined) = licensed(
        hub.maintenance()
            .send(PutPullReplicationAsHubOperation::new("hub")?)
            .await,
        "pull replication",
    )?
    else {
        return Ok(());
    };
    assert!(defined.task_id > 0);

    // Update the hub through its definition. (SinkToHub needs a secured server.)
    let mut definition = PullReplicationDefinition::new("hub");
    definition.task_id = defined.task_id;
    definition.delay_replication_for = Duration::from_secs(1);
    let updated = hub
        .maintenance()
        .send(PutPullReplicationAsHubOperation::with_definition(
            definition,
        )?)
        .await?;
    assert_eq!(updated.task_id, defined.task_id);
    let record = record(&hub, hub_db.name()).await?;
    let hubs: Vec<PullReplicationDefinition> =
        serde_json::from_value(record["HubPullReplications"].clone())?;
    assert_eq!(hubs.len(), 1);
    assert_eq!(hubs[0].name.as_deref(), Some("hub"));
    assert_eq!(hubs[0].task_id, defined.task_id);
    assert_eq!(hubs[0].mode, PullReplicationMode::HUB_TO_SINK);
    assert_eq!(hubs[0].delay_replication_for, Duration::from_secs(1));

    // Port of PullReplicationTest.pullReplicationShouldWork (setupPullReplication).
    let connection_string = format!("ConnectionString-{}", hub_db.name());
    put_raven_connection_string(
        &sink,
        &connection_string,
        hub_db.name(),
        hub_db.server_url(),
    )
    .await?;
    let mut definition = PullReplicationAsSink::new(hub_db.name(), &connection_string, "hub")?;
    definition.name = Some("sink".into());
    definition.url = Some(format!("{}/", hub_db.server_url()));
    let sink_task = sink
        .maintenance()
        .send(UpdatePullReplicationAsSinkOperation::new(definition)?)
        .await?;
    assert!(sink_task.task_id > 0);

    let record = self::record(&sink, sink_db.name()).await?;
    let sinks: Vec<PullReplicationAsSink> =
        serde_json::from_value(record["SinkPullReplications"].clone())?;
    assert_eq!(sinks.len(), 1);
    assert_eq!(sinks[0].task_id, sink_task.task_id);
    assert_eq!(sinks[0].hub_name.as_deref(), Some("hub"));
    assert_eq!(sinks[0].mode, PullReplicationMode::HUB_TO_SINK);
    assert_eq!(sinks[0].database(), Some(hub_db.name()));

    put_document(&hub, "users/1", &json!({ "name": "Arava" })).await?;
    let user = wait_for_document(&sink, "users/1", Duration::from_secs(30))
        .await?
        .expect("users/1 pulled by the sink");
    assert_eq!(user["name"], "Arava");

    sink.maintenance()
        .send(DeleteOngoingTaskOperation::new(
            sink_task.task_id,
            OngoingTaskType::PullReplicationAsSink,
        ))
        .await?;
    hub.maintenance()
        .send(DeleteOngoingTaskOperation::new(
            defined.task_id,
            OngoingTaskType::PullReplicationAsHub,
        ))
        .await?;

    hub.close().await;
    sink.close().await;
    hub_db.delete().await?;
    sink_db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn hub_accesses_can_be_registered_listed_and_removed() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let Some(_) = licensed(
        store
            .maintenance()
            .send(PutPullReplicationAsHubOperation::new("Franchises")?)
            .await,
        "pull replication",
    )?
    else {
        return Ok(());
    };

    // Port of test_pull_replication.py: a new hub has no accesses, and removing an unknown
    // thumbprint is accepted.
    let accesses = store
        .maintenance()
        .send(GetReplicationHubAccessOperation::new("Franchises"))
        .await?;
    assert!(accesses.is_empty());
    store
        .maintenance()
        .send(UnregisterReplicationHubAccessOperation::new(
            "Franchises",
            "0123456789ABCDEF0123456789ABCDEF01234567",
        )?)
        .await?;

    // Port of FilteredReplicationTest: register an access for a sink certificate. (Path
    // filters need a hub with filtering, which needs a secured server.)
    let access = ReplicationHubAccess::new("Franchises", SINK_CERTIFICATE_BASE64);
    let registered = store
        .maintenance()
        .send(RegisterReplicationHubAccessOperation::new(
            "Franchises",
            access,
        )?)
        .await;
    match registered {
        Ok(()) => {}
        Err(Error::BadRequest { message, .. }) if message.contains("secured server") => {
            eprintln!("skipping hub access registration: the server isn't secured");
            store.close().await;
            db.delete().await?;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }

    let accesses = store
        .maintenance()
        .send(GetReplicationHubAccessOperation::new("Franchises"))
        .await?;
    assert_eq!(accesses.len(), 1);
    let access = &accesses[0];
    assert_eq!(access.name.as_deref(), Some("Franchises"));
    let thumbprint = access.thumbprint.clone().expect("a thumbprint");
    assert!(!thumbprint.is_empty());
    assert_eq!(access.certificate.as_deref(), Some(SINK_CERTIFICATE_BASE64));
    assert!(
        access
            .subject
            .as_deref()
            .is_some_and(|s| s.contains("ravendb-rust-test-client")),
        "{access:?}"
    );
    assert!(access.not_after > access.not_before);
    assert!(
        access
            .allowed_hub_to_sink_paths
            .clone()
            .unwrap_or_default()
            .is_empty()
    );
    assert!(
        access
            .allowed_sink_to_hub_paths
            .clone()
            .unwrap_or_default()
            .is_empty()
    );

    store
        .maintenance()
        .send(UnregisterReplicationHubAccessOperation::new(
            "Franchises",
            &thumbprint,
        )?)
        .await?;
    let accesses = store
        .maintenance()
        .send(GetReplicationHubAccessOperation::new("Franchises"))
        .await?;
    assert!(accesses.is_empty());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn registering_access_to_a_missing_hub_fails() -> TestResult {
    // Port of test_pull_replication_secured.py's
    // test_register_replication_hub_access_for_missing_hub_raises.
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let access = ReplicationHubAccess::new("sink", "Y2VydA==");
    let result = store
        .maintenance()
        .send(RegisterReplicationHubAccessOperation::new(
            "hub-that-does-not-exist",
            access,
        )?)
        .await;
    // The client maps a 404 to ReplicationHubNotFound (see the unit tests); 6.2 and 7.2
    // servers answer with a 500 InvalidOperationException instead.
    match result {
        Err(Error::ReplicationHubNotFound { message, .. }) | Err(Error::Server { message, .. }) => {
            assert!(message.contains("hub-that-does-not-exist"), "{message}");
        }
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a test: the server's license doesn't allow pull replication");
        }
        other => panic!("expected ReplicationHubNotFound, got {other:?}"),
    }
    store.close().await;
    db.delete().await?;
    Ok(())
}
