//! Expiration, refresh, data archival and transactions recording against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Server/
//! ExpirationConfigurationTest.ts`, `test/Ported/Issues/RavenDB_13735.ts`
//! ("refreshWillUpdateDocumentChangeVector"), `test/Ported/Documents/DataArchival/
//! DataArchival.ts` ("canSetupArchival") and `test/Ported/Server/
//! RecordingTransactionOperationsMergerTest.ts` ("canRecordTransactions",
//! "startRecordingWithoutStop_ShouldResultInLegalJson" and a replay).

use futures_util::stream;
use ravendb_client::documents::commands::{
    GetDocumentsCommand, GetNextOperationIdCommand, PutDocumentCommand,
};
use ravendb_client::documents::operations::data_archival::{
    ConfigureDataArchivalOperation, DataArchivalConfiguration,
};
use ravendb_client::documents::operations::expiration::{
    ConfigureExpirationOperation, ExpirationConfiguration,
};
use ravendb_client::documents::operations::refresh::{
    ConfigureRefreshOperation, RefreshConfiguration,
};
use ravendb_client::documents::operations::transactions_recording::{
    ReplayTransactionsRecordingOperation, StartTransactionsRecordingOperation,
    StopTransactionsRecordingOperation,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put(store: &DocumentStore, id: &str, document: Value) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(id, None, &document)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn load(store: &DocumentStore, id: &str) -> ravendb_client::Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|r| r.results.into_iter().next())
        .filter(|d| !d.is_null()))
}

/// `true` (after a note) when the server's license doesn't have the feature.
fn license_limited<T>(result: &ravendb_client::Result<T>, feature: &str) -> bool {
    if let Err(Error::LicenseLimit { .. }) = result {
        eprintln!("skipping a {feature} test: the server's license doesn't include it");
        return true;
    }
    false
}

// ExpirationConfigurationTest: canSetupExpiration
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn configures_expiration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let result = store
        .maintenance()
        .send(ConfigureExpirationOperation::new(
            ExpirationConfiguration::new()
                .delete_frequency_in_sec(5)
                .max_items_to_process(100),
        ))
        .await;
    if license_limited(&result, "expiration") {
        return Ok(());
    }
    assert!(result?.raft_command_index.is_some());

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the database record");
    let configuration: ExpirationConfiguration = serde_json::from_value(
        record
            .expiration
            .clone()
            .expect("an expiration configuration"),
    )?;
    assert_eq!(
        configuration,
        ExpirationConfiguration::new()
            .delete_frequency_in_sec(5)
            .max_items_to_process(100)
    );

    // An expired document is deleted on the next run.
    put(
        &store,
        "users/1",
        json!({ "name": "Expired", "@metadata": { "@collection": "Users", "@expires": "2020-01-01T00:00:00.0000000Z" } }),
    )
    .await?;
    let started = Instant::now();
    while load(&store, "users/1").await?.is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the expired document was not deleted"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(())
}

// RavenDB_13735: refreshWillUpdateDocumentChangeVector
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn refreshes_documents() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let result = store
        .maintenance()
        .send(ConfigureRefreshOperation::new(
            RefreshConfiguration::new().refresh_frequency_in_sec(1),
        ))
        .await;
    if license_limited(&result, "refresh") {
        return Ok(());
    }
    assert!(result?.raft_command_index.is_some());

    let hour_ago =
        ravendb_client::serde::format_date_time(&(chrono::Utc::now() - chrono::Duration::hours(1)));
    put(
        &store,
        "users/1-A",
        json!({ "name": "Oren", "@metadata": { "@collection": "Users", "@refresh": hour_ago } }),
    )
    .await?;
    let expected = load(&store, "users/1-A").await?.unwrap()["@metadata"]["@change-vector"].clone();

    let started = Instant::now();
    loop {
        let document = load(&store, "users/1-A").await?.expect("the document");
        if document["@metadata"]["@change-vector"] != expected {
            assert!(document["@metadata"].get("@refresh").is_none());
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the document was not refreshed"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the database record");
    let configuration: RefreshConfiguration =
        serde_json::from_value(record.refresh.clone().expect("a refresh configuration"))?;
    assert_eq!(configuration.refresh_frequency_in_sec, Some(1));
    assert!(!configuration.disabled);
    Ok(())
}

// DataArchival: canSetupArchival
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn configures_data_archival() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let result = store
        .maintenance()
        .send(ConfigureDataArchivalOperation::new(
            DataArchivalConfiguration::new()
                .disabled(true)
                .archive_frequency_in_sec(5),
        ))
        .await;
    if license_limited(&result, "data archival") {
        return Ok(());
    }
    assert!(result?.raft_command_index.is_some());

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the database record");
    let configuration: DataArchivalConfiguration = serde_json::from_value(
        record
            .data_archival
            .clone()
            .expect("a data archival configuration"),
    )?;
    assert!(configuration.disabled);
    assert_eq!(configuration.archive_frequency_in_sec, Some(5));
    Ok(())
}

/// Copies a file out of the test server's container; `None` when the server isn't a
/// container this run started (its files may be on another machine).
fn copy_from_server(
    db: &ravendb_test_driver::TestDatabase,
    path: &str,
) -> std::io::Result<Option<Vec<u8>>> {
    let Some(container) = db.server().container_name() else {
        return Ok(None);
    };
    let local = std::env::temp_dir().join(format!("ravendb-recording-{}", uuid::Uuid::new_v4()));
    let status = std::process::Command::new("docker")
        .arg("cp")
        .arg(format!("{container}:{path}"))
        .arg(&local)
        .status()?;
    if !status.success() {
        return Err(std::io::Error::other(format!("docker cp failed: {status}")));
    }
    let content = std::fs::read(&local)?;
    let _ = std::fs::remove_file(&local);
    Ok(Some(content))
}

// RecordingTransactionOperationsMergerTest: canRecordTransactions, and a replay of the
// recording into another database
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn records_and_replays_transactions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let path = format!("/tmp/record-tx-{}", uuid::Uuid::new_v4());

    store
        .maintenance()
        .send(StartTransactionsRecordingOperation::new(path.clone()))
        .await?;
    for i in 1..=3 {
        put(
            &store,
            &format!("users/{i}"),
            json!({ "name": format!("User{i}"), "@metadata": { "@collection": "Users" } }),
        )
        .await?;
    }
    store
        .maintenance()
        .send(StopTransactionsRecordingOperation::new())
        .await?;

    let Some(recording) = copy_from_server(&db, &path)? else {
        eprintln!("skipping the replay: the server's files are not reachable from this test");
        return Ok(());
    };
    assert!(!recording.is_empty());

    for streamed in [false, true] {
        let target = ravendb_test_driver::database().await?;
        let target_store = target.store()?;
        let mut next_id = GetNextOperationIdCommand::new();
        target_store
            .request_executor(None)?
            .execute(&mut next_id, None)
            .await?;
        let operation_id = next_id.into_result();
        let operation = if streamed {
            let chunks: Vec<std::io::Result<bytes::Bytes>> = recording
                .chunks(1000)
                .map(|chunk| Ok(bytes::Bytes::copy_from_slice(chunk)))
                .collect();
            ReplayTransactionsRecordingOperation::from_stream(stream::iter(chunks), operation_id)
        } else {
            ReplayTransactionsRecordingOperation::new(recording.clone(), operation_id)
        };
        let result = target_store.maintenance().send(operation).await?;
        assert!(result.executed_commands_amount > 0, "{result:?}");
        assert_eq!(
            result.message(),
            format!("Processed {} commands.", result.executed_commands_amount)
        );
        for i in 1..=3 {
            let user = load(&target_store, &format!("users/{i}"))
                .await?
                .expect("the replayed document");
            assert_eq!(user["name"], format!("User{i}"));
        }
    }
    Ok(())
}

// RecordingTransactionOperationsMergerTest:
// startRecordingWithoutStop_ShouldResultInLegalJson (the recording is gzip-compressed
// JSON; here only that it was written), and the client-side check
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn starts_a_recording_without_stopping_it() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let path = format!("/tmp/record-tx-{}", uuid::Uuid::new_v4());

    store
        .maintenance()
        .send(StartTransactionsRecordingOperation::new(path.clone()))
        .await?;
    if let Some(recording) = copy_from_server(&db, &path)? {
        // A gzip stream starts with 1f 8b.
        assert!(
            recording.starts_with(&[0x1f, 0x8b]),
            "{:?}",
            &recording[..recording.len().min(4)]
        );
    }
    store
        .maintenance()
        .send(StopTransactionsRecordingOperation::new())
        .await?;

    let empty = store
        .maintenance()
        .send(StartTransactionsRecordingOperation::new(""))
        .await;
    assert!(matches!(empty, Err(Error::InvalidArgument { .. })));
    Ok(())
}
