//! Bulk insert against a live server.
//!
//! Ported from the MIT clients' tests:
//! - Node.js `test/Ported/BulkInsert/BulkInsertsTest.ts` ("simple bulk insert should work",
//!   compressed and not, "can be killed early before making connection", "can be aborted
//!   after a while", "should not accept ids ending with pipeline", "can modify metadata with
//!   bulk insert", "canBulkInsertOnStoreWithoutTopologyUpdates");
//! - Node.js `test/Ported/Counters/BulkInsertCountersTest.ts` ("incrementCounter",
//!   "addDocumentAfterIncrementCounter", "incrementCounterInSeparateBulkInserts",
//!   "incrementCounterNullId", "incrementManyCounters");
//! - Node.js `test/Ported/TimeSeries/TimeSeriesBulkInsertTest.ts` ("canCreateSimpleTimeSeries",
//!   "usingDifferentTags", "canStoreAndReadMultipleTimestamps", "canAppendALotOfTimeSeries",
//!   "errorHandling", "canHaveBulkInsertWithDocumentsAndAttachmentAndCountersAndTimeSeries",
//!   "createTimeSeriesWithInvalidNameShouldThrow");
//! - Java `test/client/timeSeries/TypedBulkInsert.java` (the typed time-series writer:
//!   "canCreateSimpleTimeSeries", "canCreateSimpleTimeSeries2",
//!   "canCreateTimeSeriesWithoutPassingName", "canDeleteTimestamp", "usingDifferentTags",
//!   "canStoreAndReadMultipleTimestamps", "canGetTimeSeriesNames",
//!   "canStoreAndReadMultipleTimeseriesForDifferentDocuments");
//! - Node.js `test/Ported/Attachments/BulkInsertAttachmentsTest.ts` ("storeManyAttachments",
//!   "storeAttachmentsLargerThanTheWriteBuffer", "canHaveAttachmentBulkInsertsWithCounters",
//!   "storeAsyncShouldThrowIfRunningTimeSeriesBulkInsert", "storeAsyncNullId") and
//!   `test/Documents/BulkInsertAttachmentStreamTest.ts`;
//! - Node.js `test/Ported/Issues/RavenDB_15109.ts`, `RavenDB_15706.ts`, `RavenDB_17012.ts` and
//!   `RavenDB_18643.ts` (counter and time-series names in the metadata, no database,
//!   `skipOverwriteIfUnchanged`, progress);
//! - Python `ravendb/tests/jvm_migrated_tests/bulk_insert_tests/test_bulk_insert_server_error.py`
//!   and `test_bulk_insert_compression.py`.
//!
//! Scenarios the reference clients don't cover (zstd, a heartbeat on an idle stream, a
//! streamed attachment that ends early, a time series or attachment opening the stream) are
//! the port's own. Attachments with remote parameters are in `remote_attachments.rs`, with
//! the remote-attachments configuration they need.

use bytes::Bytes;
use chrono::{DateTime, Duration, TimeZone, Utc};
use futures_util::{StreamExt, stream};
use ravendb_client::TimeSeriesValues;
use ravendb_client::documents::bulk_insert::{
    BulkInsertOperation, BulkInsertOptions, CompressionLevel,
};
use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::operations::attachments::GetAttachmentOperation;
use ravendb_client::documents::operations::counters::GetCountersOperation;
use ravendb_client::documents::operations::time_series::{
    GetTimeSeriesOperation, TimeSeriesEntry, TypedTimeSeriesEntry,
};
use ravendb_client::documents::operations::{GetOperationStateOperation, GetStatisticsOperation};
use ravendb_client::http::{HttpCompressionAlgorithm, StreamBody};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::future::IntoFuture;
use std::sync::{Arc, Mutex};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct FooBar {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

impl FooBar {
    fn new(name: &str) -> Self {
        FooBar {
            id: None,
            name: name.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    age: i32,
}

impl User {
    fn new(name: &str) -> Self {
        User {
            name: name.to_owned(),
            ..User::default()
        }
    }
}

// The driver throttles database creation and retries it when a fresh server answers 408.
use ravendb_test_driver::database;

/// The raw document `id` (body and `@metadata`), or `None`.
async fn raw_document(store: &DocumentStore, id: &str) -> Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id);
    match store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
    {
        Ok(()) => Ok(command
            .into_result()
            .and_then(|result| result.results.into_iter().next())
            .filter(|document| !document.is_null())),
        Err(Error::DocumentDoesNotExist { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

async fn counter(store: &DocumentStore, id: &str, name: &str) -> Result<Option<i64>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::new(id, [name]))
        .await?;
    Ok(detail
        .and_then(|detail| detail.counters.into_iter().next())
        .flatten()
        .map(|counter| counter.total_value))
}

async fn time_series(store: &DocumentStore, id: &str, name: &str) -> Result<Vec<TimeSeriesEntry>> {
    Ok(store
        .operations()
        .send(GetTimeSeriesOperation::new(id, name)?)
        .await?
        .map(|range| range.entries)
        .unwrap_or_default())
}

async fn attachment(
    store: &DocumentStore,
    id: &str,
    name: &str,
) -> Result<Option<(Option<String>, Vec<u8>)>> {
    let Some(result) = store
        .operations()
        .send(GetAttachmentOperation::new(id, name))
        .await?
    else {
        return Ok(None);
    };
    let content = result.stream.bytes().await?;
    Ok(Some((result.details.content_type, content.to_vec())))
}

/// Bytes that don't compress well, like the random content of the Node.js tests.
fn noise(size: usize, seed: u64) -> Vec<u8> {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..size)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u8
        })
        .collect()
}

fn base_line() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap()
}

fn store_with(
    db: &ravendb_test_driver::TestDatabase,
    configure: impl FnOnce(
        ravendb_client::documents::conventions::DocumentConventionsBuilder,
    ) -> ravendb_client::documents::conventions::DocumentConventionsBuilder,
) -> std::result::Result<DocumentStore, Box<dyn std::error::Error>> {
    let conventions = configure(DocumentConventions::builder()).build()?;
    Ok(db.store_builder()?.conventions(conventions).initialize()?)
}

/// Node.js `bulkInsertTest`: four documents with generated ids, read back.
async fn simple_bulk_insert(store: &DocumentStore, options: BulkInsertOptions) -> TestResult {
    let mut bulk_insert = store.bulk_insert_with(None, options)?;
    let mut ids = Vec::new();
    for name in ["John Doe", "Jane Doe", "Mega John", "Mega Jane"] {
        ids.push(bulk_insert.store(&FooBar::new(name)).await?);
    }
    assert!(bulk_insert.operation_id().is_some());
    bulk_insert.finish().await?;
    assert_eq!(
        ids,
        ["FooBars/1-A", "FooBars/2-A", "FooBars/3-A", "FooBars/4-A"]
    );

    let mut session = store.open_session()?;
    for (id, name) in ids
        .iter()
        .zip(["John Doe", "Jane Doe", "Mega John", "Mega Jane"])
    {
        let doc = session.load::<FooBar>(id.as_str()).await?.expect("stored");
        assert_eq!(doc.read().name, name);
        assert_eq!(doc.read().id.as_deref(), Some(id.as_str()));
    }
    let raw = raw_document(store, "FooBars/1-A").await?.expect("stored");
    assert_eq!(raw["@metadata"]["@collection"], "FooBars");
    assert!(raw["@metadata"]["Raven-Rust-Type"].is_string());
    assert!(
        raw.get("Id").is_none(),
        "the identity property isn't stored"
    );
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    // The documents and the HiLo document.
    assert_eq!(statistics.count_of_documents, 5);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn simple_bulk_insert_without_compression() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    simple_bulk_insert(
        &store,
        BulkInsertOptions::new().with_compression_level(CompressionLevel::NoCompression),
    )
    .await?;
    store.close().await;
    Ok(())
}

/// RavenDB 7.2 compresses by default: the fastest level of the conventions' algorithm
/// (zstd by default).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn simple_bulk_insert_with_the_default_compression() -> TestResult {
    assert_eq!(
        BulkInsertOptions::new().compression_level,
        CompressionLevel::Fastest
    );
    assert_eq!(
        DocumentConventions::default().http_compression_algorithm(),
        HttpCompressionAlgorithm::Zstd
    );
    let db = database().await?;
    let store = db.store()?;
    simple_bulk_insert(&store, BulkInsertOptions::new()).await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn simple_bulk_insert_with_gzip() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.http_compression_algorithm(HttpCompressionAlgorithm::Gzip)
    })?;
    simple_bulk_insert(
        &store,
        BulkInsertOptions::new().with_compression_level(CompressionLevel::Optimal),
    )
    .await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn simple_bulk_insert_with_zstd() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.http_compression_algorithm(HttpCompressionAlgorithm::Zstd)
    })?;
    simple_bulk_insert(
        &store,
        BulkInsertOptions::new().with_compression_level(CompressionLevel::Fastest),
    )
    .await?;
    store.close().await;
    Ok(())
}

/// Node.js "canBulkInsertOnStoreWithoutTopologyUpdates".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn bulk_insert_without_topology_updates() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| c.disable_topology_updates(true))?;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&FooBar::new("John"), "foobars/1")
        .await?;
    bulk_insert.finish().await?;
    let mut session = store.open_session()?;
    assert!(session.load::<FooBar>("foobars/1").await?.is_some());
    store.close().await;
    Ok(())
}

/// Python `test_bulk_insert_compression.py`, with more and larger documents, for each
/// compression level and algorithm: enough data for several flushes, and buffers over
/// 1 MiB.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn many_large_documents_with_every_compression() -> TestResult {
    let db = database().await?;
    for (algorithm, level) in [
        (
            HttpCompressionAlgorithm::Gzip,
            CompressionLevel::NoCompression,
        ),
        (HttpCompressionAlgorithm::Gzip, CompressionLevel::Fastest),
        (
            HttpCompressionAlgorithm::Gzip,
            CompressionLevel::SmallestSize,
        ),
        (HttpCompressionAlgorithm::Zstd, CompressionLevel::Optimal),
        (
            HttpCompressionAlgorithm::Zstd,
            CompressionLevel::SmallestSize,
        ),
    ] {
        let store = store_with(&db, |c| c.http_compression_algorithm(algorithm))?;
        let prefix = format!("{algorithm:?}-{level:?}");
        let notes = "x".repeat(20_000);
        let mut bulk_insert =
            store.bulk_insert_with(None, BulkInsertOptions::new().with_compression_level(level))?;
        for i in 0..300 {
            let user = User {
                name: format!("{notes}{i}"),
                age: i,
                ..User::default()
            };
            bulk_insert
                .store_with_id(&user, &format!("{prefix}/users/{i}"))
                .await?;
        }
        bulk_insert.finish().await?;

        let mut session = store.open_session()?;
        for i in [0, 150, 299] {
            let user = session
                .load::<User>(format!("{prefix}/users/{i}"))
                .await?
                .expect("stored");
            assert_eq!(user.read().age, i);
            assert_eq!(user.read().name.len(), 20_000 + i.to_string().len());
        }
        store.close().await;
    }
    let store = db.store()?;
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(statistics.count_of_documents, 5 * 300);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn many_small_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    for i in 0..20_000 {
        bulk_insert
            .store_with_id(&User::new(&format!("user {i}")), &format!("users/{i}"))
            .await?;
    }
    bulk_insert.finish().await?;
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(statistics.count_of_documents, 20_000);
    store.close().await;
    Ok(())
}

/// Ids from the entity's identity field, given ids, and `@id` in the metadata.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn entities_with_and_without_ids() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let with_id = User {
        id: Some("users/with-id".to_owned()),
        name: "With id".to_owned(),
        age: 1,
    };
    assert_eq!(bulk_insert.store(&with_id).await?, "users/with-id");
    // HiLo: the server may take the prefix's case from the collection's documents.
    let generated = bulk_insert.store(&User::new("Generated")).await?;
    assert!(generated.eq_ignore_ascii_case("users/1-A"), "{generated}");
    bulk_insert
        .store_with_id(&User::new("Given"), "users/given")
        .await?;
    let mut metadata = Map::new();
    metadata.insert("@id".to_owned(), json!("users/from-metadata"));
    assert_eq!(
        bulk_insert
            .store_with_metadata(&User::new("Metadata"), metadata)
            .await?,
        "users/from-metadata"
    );
    // Documents without a collection need an id.
    let error = bulk_insert
        .store(&json!({ "Name": "Dynamic" }))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::BulkInsertInvalidOperation { .. }),
        "{error:?}"
    );
    bulk_insert
        .store_with_id(&json!({ "Name": "Dynamic" }), "dynamic/1")
        .await?;
    bulk_insert.finish().await?;

    let mut session = store.open_session()?;
    for (id, name) in [
        ("users/with-id", "With id"),
        (generated.as_str(), "Generated"),
        ("users/given", "Given"),
        ("users/from-metadata", "Metadata"),
    ] {
        let user = session.load::<User>(id).await?.expect("stored");
        assert_eq!(user.read().name, name);
    }
    let dynamic = raw_document(&store, "dynamic/1").await?.expect("stored");
    assert_eq!(dynamic["Name"], "Dynamic");
    assert_eq!(dynamic["@metadata"]["@collection"], Value::Null);
    store.close().await;
    Ok(())
}

/// Node.js "should not accept ids ending with pipeline".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn ids_ending_with_a_pipe_are_rejected() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let error = bulk_insert
        .store_with_id(&FooBar::new("x"), "foobars|")
        .await
        .unwrap_err();
    match error {
        Error::NotSupported { message, .. } => assert_eq!(
            message,
            "Document ids cannot end with '|', but was called with foobars|"
        ),
        other => panic!("unexpected {other:?}"),
    }
    let error = bulk_insert
        .store_with_id(&FooBar::new("x"), "")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::BulkInsertInvalidOperation { .. }));
    // Nothing was sent: finishing has nothing to report.
    assert!(bulk_insert.operation_id().is_none());
    bulk_insert.finish().await?;
    store.close().await;
    Ok(())
}

/// Node.js "can modify metadata with bulk insert".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_is_stored() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let expires = "2099-01-01T00:00:00.0000000Z";
    let mut metadata = Map::new();
    metadata.insert("@expires".to_owned(), json!(expires));
    metadata.insert("Custom".to_owned(), json!({ "Nested": [1, 2] }));
    let mut bulk_insert = store.bulk_insert()?;
    let id = bulk_insert
        .store_with_metadata(&FooBar::new("John Snow"), metadata)
        .await?;
    let mut collection = Map::new();
    collection.insert("@collection".to_owned(), json!("Heroes"));
    bulk_insert
        .store_with_id_and_metadata(&FooBar::new("Arya"), "heroes/1", collection)
        .await?;
    bulk_insert.finish().await?;

    let mut session = store.open_session()?;
    let entity = session.load::<FooBar>(id.as_str()).await?.expect("stored");
    let metadata = session.advanced().metadata_for(&entity)?;
    assert_eq!(metadata.get("@expires"), Some(&json!(expires)));
    assert_eq!(metadata.get("Custom"), Some(&json!({ "Nested": [1, 2] })));
    let hero = raw_document(&store, "heroes/1").await?.expect("stored");
    assert_eq!(hero["@metadata"]["@collection"], "Heroes");
    store.close().await;
    Ok(())
}

/// Waits until the server has registered the bulk insert's operation.
///
/// The first store returns once the HTTP client reads the request's body, which can be before
/// the server handles the request. Until then the server doesn't know the operation, and
/// refuses to kill it.
async fn wait_until_registered(
    store: &DocumentStore,
    bulk_insert: &BulkInsertOperation,
) -> TestResult {
    let id = bulk_insert
        .operation_id()
        .expect("the first store reserves the operation id");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while store
        .maintenance()
        .send(GetOperationStateOperation::new(id, None))
        .await?
        .is_none()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "operation {id} is not registered after 30s"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    Ok(())
}

/// Node.js "can be killed early before making connection".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn killed_early() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store(&FooBar::new("first")).await?;
    wait_until_registered(&store, &bulk_insert).await?;
    bulk_insert.abort().await?;
    let mut error = None;
    for _ in 0..100 {
        if let Err(e) = bulk_insert.store(&FooBar::new("next")).await {
            error = Some(e);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let error = error.expect("the bulk insert was aborted");
    assert!(
        matches!(error, Error::BulkInsertAborted { .. }),
        "{error:?}"
    );
    let finished = bulk_insert.finish().await;
    assert!(
        matches!(finished, Err(Error::BulkInsertAborted { .. })),
        "{finished:?}"
    );
    store.close().await;
    Ok(())
}

/// Node.js "can be aborted after a while".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aborted_after_a_while() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    for _ in 0..4 {
        bulk_insert.store(&FooBar::new("before")).await?;
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    wait_until_registered(&store, &bulk_insert).await?;
    bulk_insert.abort().await?;
    let mut error = None;
    for _ in 0..100 {
        if let Err(e) = bulk_insert.store(&FooBar::new("after")).await {
            error = Some(e);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let error = error.expect("the bulk insert was aborted");
    assert!(
        matches!(error, Error::BulkInsertAborted { .. }),
        "{error:?}"
    );
    let _ = bulk_insert.finish().await;
    store.close().await;
    Ok(())
}

/// Aborting before anything was sent does nothing.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn abort_before_the_first_store() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.abort().await?;
    bulk_insert.finish().await?;
    store.close().await;
    Ok(())
}

/// Python `test_bulk_insert_server_error.py`: the server's error reaches the caller.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_server_error_reaches_the_caller() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let stored = async {
        bulk_insert
            .attachments_for("users/missing")?
            .store("photo.png", vec![1u8, 2, 3])
            .await?;
        // The server fails while these are on their way, or `finish` reports it.
        for i in 0..100 {
            bulk_insert
                .store_with_id(&User::new("after"), &format!("users/{i}"))
                .await?;
        }
        Ok::<_, Error>(())
    }
    .await;
    let error = match stored {
        Err(error) => error,
        Ok(()) => bulk_insert.finish().await.unwrap_err(),
    };
    match &error {
        Error::BulkInsertAborted { message, .. } => {
            assert!(message.contains("users/missing"), "{message}");
        }
        other => panic!("unexpected {other:?}"),
    }
    store.close().await;
    Ok(())
}

/// Node.js `RavenDB_15706`: no database to insert into.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn bulk_insert_without_a_database() -> TestResult {
    let db = database().await?;
    let store = DocumentStore::builder()
        .urls(db.store()?.urls().to_vec())
        .initialize()?;
    let error = store.bulk_insert().unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    store.close().await;
    Ok(())
}

/// A database that doesn't exist fails the first store.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn bulk_insert_into_a_missing_database() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert =
        store.bulk_insert_with(Some("no-such-database-6b"), BulkInsertOptions::new())?;
    let error = bulk_insert.store(&FooBar::new("x")).await.unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );
    store.close().await;
    Ok(())
}

/// Node.js `RavenDB_17012`: `skipOverwriteIfUnchanged`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn skip_overwrite_if_unchanged() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let count = 500;
    let mut bulk_insert = store.bulk_insert()?;
    for i in 0..count {
        let user = User {
            age: i,
            ..User::default()
        };
        bulk_insert.store_with_id(&user, &i.to_string()).await?;
    }
    bulk_insert.finish().await?;
    let last_etag = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?
        .last_doc_etag;

    let mut bulk_insert = store.bulk_insert_with(
        None,
        BulkInsertOptions::new().with_skip_overwrite_if_unchanged(true),
    )?;
    for i in 0..count {
        let age = if i % 2 == 0 { 2 * (i + 1) } else { i };
        let user = User {
            age,
            ..User::default()
        };
        bulk_insert.store_with_id(&user, &i.to_string()).await?;
    }
    bulk_insert.finish().await?;
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(
        statistics.last_doc_etag,
        last_etag.map(|etag| etag + i64::from(count / 2))
    );
    store.close().await;
    Ok(())
}

/// Node.js "incrementCounter" and "addDocumentAfterIncrementCounter".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increment_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let user1 = bulk_insert.store(&User::new("Aviv1")).await?;
    let user2 = bulk_insert.store(&User::new("Aviv2")).await?;
    {
        let mut counters = bulk_insert.counters_for(&user1)?;
        counters.increment("likes", 100).await?;
        counters.increment("downloads", 500).await?;
    }
    bulk_insert
        .counters_for(&user2)?
        .increment("votes", 1000)
        .await?;
    // A document after the counters ends their command.
    bulk_insert
        .store_with_id(&User::new("Grisha"), "users/after")
        .await?;
    bulk_insert
        .counters_for("users/after")?
        .increment("likes", -5)
        .await?;
    bulk_insert.finish().await?;

    assert_eq!(counter(&store, &user1, "likes").await?, Some(100));
    assert_eq!(counter(&store, &user1, "downloads").await?, Some(500));
    assert_eq!(counter(&store, &user2, "votes").await?, Some(1000));
    assert_eq!(counter(&store, "users/after", "likes").await?, Some(-5));
    // Node.js RavenDB_15109: the counter names are in the metadata.
    let raw = raw_document(&store, &user1).await?.expect("stored");
    assert_eq!(raw["@metadata"]["@counters"], json!(["downloads", "likes"]));
    store.close().await;
    Ok(())
}

/// Node.js "incrementCounterInSeparateBulkInserts".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increment_counters_in_separate_bulk_inserts() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let user1 = bulk_insert.store(&User::new("Aviv1")).await?;
    let user2 = bulk_insert.store(&User::new("Aviv2")).await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .counters_for(&user1)?
        .increment("likes", 100)
        .await?;
    bulk_insert
        .counters_for(&user2)?
        .increment("votes", 1000)
        .await?;
    bulk_insert
        .counters_for(&user1)?
        .increment("downloads", 500)
        .await?;
    bulk_insert.finish().await?;

    assert_eq!(counter(&store, &user1, "likes").await?, Some(100));
    assert_eq!(counter(&store, &user1, "downloads").await?, Some(500));
    assert_eq!(counter(&store, &user2, "votes").await?, Some(1000));
    store.close().await;
    Ok(())
}

/// Node.js "incrementManyCounters": more than one command's worth (1024) of increments.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increment_many_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let counter_count = 20_000;
    let mut bulk_insert = store.bulk_insert()?;
    let id = bulk_insert.store(&User::new("Aviv1")).await?;
    {
        let mut counters = bulk_insert.counters_for(&id)?;
        for i in 1..=counter_count {
            counters.increment(&i.to_string(), i).await?;
        }
    }
    bulk_insert.finish().await?;

    for i in [1, 1024, 1025, 19_999, counter_count] {
        assert_eq!(counter(&store, &id, &i.to_string()).await?, Some(i));
    }
    let raw = raw_document(&store, &id).await?.expect("stored");
    assert_eq!(
        raw["@metadata"]["@counters"].as_array().map(Vec::len),
        Some(counter_count as usize)
    );
    store.close().await;
    Ok(())
}

/// Node.js "incrementCounterNullId" and "storeAsyncNullId".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn empty_document_ids_are_rejected() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    for error in [
        bulk_insert.counters_for("").unwrap_err(),
        bulk_insert.attachments_for("").unwrap_err(),
        bulk_insert.time_series_for("", "Heartrate").unwrap_err(),
    ] {
        match error {
            Error::InvalidArgument { message, .. } => {
                assert!(
                    message.contains("Document id cannot be null or empty"),
                    "{message}"
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    bulk_insert.finish().await?;
    store.close().await;
    Ok(())
}

/// Node.js "canCreateSimpleTimeSeries", "usingDifferentTags" and
/// "canStoreAndReadMultipleTimestamps".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn append_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base = base_line();
    let id = "users/ayende";
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("Oren"), id).await?;
    {
        let mut series = bulk_insert.time_series_for(id, "Heartrate")?;
        series
            .append_with_tag(base + Duration::minutes(1), 59.0, "watches/fitbit")
            .await?;
        series
            .append_values_with_tag(base + Duration::minutes(2), &[70.0, 71.5], "watches/apple")
            .await?;
        series.append(base + Duration::minutes(3), 1e-7).await?;
        series
            .append_values(base + Duration::milliseconds(3 * 60_000 + 1), &[-0.5])
            .await?;
    }
    bulk_insert.finish().await?;

    // A second bulk insert adds to the same series.
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .time_series_for(id, "Heartrate")?
        .append(base + Duration::hours(1), 1e20)
        .await?;
    bulk_insert.finish().await?;

    let entries = time_series(&store, id, "Heartrate").await?;
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].timestamp, base + Duration::minutes(1));
    assert_eq!(entries[0].values, [59.0]);
    assert_eq!(entries[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(entries[1].values, [70.0, 71.5]);
    assert_eq!(entries[1].tag.as_deref(), Some("watches/apple"));
    assert_eq!(entries[2].values, [1e-7]);
    assert_eq!(entries[2].tag, None);
    assert_eq!(
        entries[3].timestamp,
        base + Duration::milliseconds(3 * 60_000 + 1)
    );
    assert_eq!(entries[3].values, [-0.5]);
    assert_eq!(entries[4].values, [1e20]);
    let raw = raw_document(&store, id).await?.expect("stored");
    assert_eq!(raw["@metadata"]["@timeseries"], json!(["Heartrate"]));
    store.close().await;
    Ok(())
}

/// Node.js "canAppendALotOfTimeSeries", with a small batch size so the series spans many
/// commands.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn append_a_lot_of_time_series() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| c.bulk_insert_time_series_batch_size(100))?;
    let base = base_line();
    let count = 5_000;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("Oren"), "users/1")
        .await?;
    for name in ["Heartrate", "Pulse"] {
        let mut series = bulk_insert.time_series_for("users/1", name)?;
        for i in 0..count {
            series.append(base + Duration::seconds(i), i as f64).await?;
        }
    }
    bulk_insert.finish().await?;
    for name in ["Heartrate", "Pulse"] {
        let entries = time_series(&store, "users/1", name).await?;
        assert_eq!(entries.len(), count as usize);
        assert_eq!(entries[4_999].values, [4_999.0]);
    }
    store.close().await;
    Ok(())
}

/// Node.js "errorHandling" and "storeAsyncShouldThrowIfRunningTimeSeriesBulkInsert": the
/// borrow of a time-series writer keeps other calls out at compile time; a leaked writer
/// leaves its command open, and the other calls fail like in C#.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn calls_fail_while_a_time_series_command_is_open() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = "users/ayende";
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("Oren"), id).await?;
    let mut series = bulk_insert.time_series_for(id, "Heartrate")?;
    series
        .append_with_tag(base_line() + Duration::minutes(1), 59.0, "watches/fitbit")
        .await?;
    std::mem::forget(series);

    let expected =
        "There is an already running time series operation, did you forget to Dispose it?";
    let errors = [
        bulk_insert.store(&User::new("Oren")).await.unwrap_err(),
        bulk_insert
            .counters_for("test")?
            .increment("1", 1)
            .await
            .unwrap_err(),
        bulk_insert.time_series_for(id, "Pulse").unwrap_err(),
        bulk_insert
            .attachments_for(id)?
            .store("name", vec![1u8, 2, 3])
            .await
            .unwrap_err(),
    ];
    for error in errors {
        match error {
            Error::BulkInsertInvalidOperation { message, .. } => assert_eq!(message, expected),
            other => panic!("unexpected {other:?}"),
        }
    }
    // Finishing fails too, and ends the request.
    match bulk_insert.finish().await {
        Err(Error::BulkInsertInvalidOperation { message, .. }) => assert_eq!(message, expected),
        other => panic!("unexpected {other:?}"),
    }
    store.close().await;
    Ok(())
}

/// Node.js "createTimeSeriesWithInvalidNameShouldThrow".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invalid_time_series_names_are_rejected() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let error = bulk_insert
        .time_series_for("users/1", "INC:Heartrate")
        .unwrap_err();
    match error {
        Error::InvalidArgument { message, .. } => {
            assert!(
                message.contains("Time Series name cannot start with INC: prefix"),
                "{message}"
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    // The failed call left no command open.
    bulk_insert
        .store_with_id(&User::new("Oren"), "users/1")
        .await?;
    bulk_insert.finish().await?;
    store.close().await;
    Ok(())
}

/// Node.js "storeManyAttachments" and "storeAttachmentsLargerThanTheWriteBuffer".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_many_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (count, size) in [(1, 32 * 1024), (100, 64 * 1024), (5, 3 * 1024 * 1024)] {
        let id = format!("users/{count}-{size}");
        let mut contents = Vec::new();
        let mut bulk_insert = store.bulk_insert()?;
        bulk_insert.store_with_id(&User::new("EGR"), &id).await?;
        {
            let mut attachments = bulk_insert.attachments_for(&id)?;
            for i in 0..count {
                let content = noise(size, i as u64);
                attachments.store(i.to_string(), content.clone()).await?;
                contents.push(content);
            }
        }
        bulk_insert.finish().await?;

        for (i, expected) in contents.iter().enumerate() {
            let (_, content) = attachment(&store, &id, &i.to_string())
                .await?
                .expect("stored");
            assert!(content == *expected, "attachment {i} of {id} differs");
        }
    }
    store.close().await;
    Ok(())
}

/// Node.js `BulkInsertAttachmentStreamTest`: an attachment read from a stream in chunks,
/// between two documents, with its content type.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_an_attachment_from_a_stream() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| c)?;
    for level in [CompressionLevel::NoCompression, CompressionLevel::Fastest] {
        let content = Bytes::from(noise(100_000, 7));
        let chunks: Vec<std::io::Result<Bytes>> = (0..10)
            .map(|i| Ok(content.slice(i * 10_000..(i + 1) * 10_000)))
            .collect();
        let mut bulk_insert =
            store.bulk_insert_with(None, BulkInsertOptions::new().with_compression_level(level))?;
        bulk_insert
            .store_with_id(&User::new("one"), "users/1")
            .await?;
        bulk_insert
            .attachments_for("users/1")?
            .store_stream(
                "file.bin",
                StreamBody::new(stream::iter(chunks)),
                content.len() as u64,
            )
            .content_type("application/octet-stream")
            .await?;
        bulk_insert
            .store_with_id(&User::new("two"), "users/2")
            .await?;
        bulk_insert.finish().await?;

        let (content_type, stored) = attachment(&store, "users/1", "file.bin")
            .await?
            .expect("stored");
        assert_eq!(content_type.as_deref(), Some("application/octet-stream"));
        assert!(stored == content);
        assert!(raw_document(&store, "users/2").await?.is_some());
    }
    store.close().await;
    Ok(())
}

/// A streamed attachment shorter than its declared length aborts the bulk insert.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_short_attachment_stream_aborts() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("one"), "users/1")
        .await?;
    let chunks: Vec<std::io::Result<Bytes>> = vec![Ok(Bytes::from_static(b"only this"))];
    let error = bulk_insert
        .attachments_for("users/1")?
        .store_stream("file.bin", StreamBody::new(stream::iter(chunks)), 100)
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::BulkInsertAborted { .. }),
        "{error:?}"
    );
    let error = bulk_insert
        .store_with_id(&User::new("two"), "users/2")
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::BulkInsertAborted { .. }),
        "{error:?}"
    );
    assert!(bulk_insert.finish().await.is_err());
    store.close().await;
    Ok(())
}

/// A stream that was already sent is refused before anything about the attachment is
/// written (C#'s `PutAttachmentCommandHelper.ValidateStream`), so the bulk insert goes on.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_used_attachment_stream_is_refused() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let content = Bytes::from(noise(10_000, 11));
    let body = StreamBody::new(stream::iter([Ok(content.clone())]));
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("one"), "users/1")
        .await?;
    bulk_insert
        .attachments_for("users/1")?
        .store_stream("first.bin", body.clone(), content.len() as u64)
        .await?;
    assert!(body.is_consumed());
    let error = bulk_insert
        .attachments_for("users/1")?
        .store_stream("second.bin", body, content.len() as u64)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("It is forbidden to re-use the same stream"),
        "{error}"
    );
    bulk_insert
        .store_with_id(&User::new("two"), "users/2")
        .await?;
    bulk_insert.finish().await?;

    let (_, stored) = attachment(&store, "users/1", "first.bin")
        .await?
        .expect("stored");
    assert!(stored == content);
    assert!(attachment(&store, "users/1", "second.bin").await?.is_none());
    assert!(raw_document(&store, "users/2").await?.is_some());
    store.close().await;
    Ok(())
}

/// Canceling a call while it streams an attachment breaks the bulk insert: the next calls
/// and `finish` fail instead of sending a corrupt stream (or waiting forever).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_canceled_attachment_stream_breaks_the_bulk_insert() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("one"), "users/1")
        .await?;
    // One chunk, then nothing, ever.
    let chunks = stream::iter([Ok(Bytes::from_static(b"the start"))]).chain(stream::pending());
    let canceled = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        bulk_insert
            .attachments_for("users/1")?
            .store_stream("file.bin", StreamBody::new(chunks), 1000)
            .into_future(),
    )
    .await;
    assert!(canceled.is_err(), "the stream never ends");
    let error = bulk_insert
        .store_with_id(&User::new("two"), "users/2")
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::BulkInsertAborted { .. }),
        "{error:?}"
    );
    let finished =
        tokio::time::timeout(std::time::Duration::from_secs(30), bulk_insert.finish()).await?;
    assert!(
        matches!(finished, Err(Error::BulkInsertAborted { .. })),
        "{finished:?}"
    );
    store.close().await;
    Ok(())
}

/// Node.js "canHaveAttachmentBulkInsertsWithCounters" and
/// "canHaveBulkInsertWithDocumentsAndAttachmentAndCountersAndTimeSeries".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn documents_attachments_counters_and_time_series_together() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base = base_line();
    let count = 100;
    let size = 64 * 1024;
    let mut bulk_insert = store.bulk_insert_with(
        None,
        BulkInsertOptions::new().with_compression_level(CompressionLevel::Fastest),
    )?;
    for i in 0..count {
        bulk_insert
            .store_with_id(&User::new(&format!("Name_{i}")), &format!("name/{i}"))
            .await?;
    }
    for i in 0..count {
        let id = format!("name/{i}");
        let name = format!("{id}_{}", i % 7);
        bulk_insert
            .attachments_for(&id)?
            .store(name.clone(), noise(size, i))
            .await?;
        bulk_insert.counters_for(&id)?.increment(&name, 1).await?;
        bulk_insert
            .time_series_for(&id, "HeartRate")?
            .append_with_tag(base + Duration::minutes(1), 59.0, "watches/fitBit")
            .await?;
    }
    bulk_insert.finish().await?;

    for i in [0, 42, 99] {
        let id = format!("name/{i}");
        let name = format!("{id}_{}", i % 7);
        let entries = time_series(&store, &id, "HeartRate").await?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].values, [59.0]);
        assert_eq!(entries[0].tag.as_deref(), Some("watches/fitBit"));
        assert_eq!(entries[0].timestamp, base + Duration::minutes(1));
        let (_, content) = attachment(&store, &id, &name).await?.expect("stored");
        assert!(content == noise(size, i));
        assert_eq!(counter(&store, &id, &name).await?, Some(1));
    }
    store.close().await;
    Ok(())
}

/// As in C#, a time series or an attachment opening the stream doesn't count as its first
/// command (`_first` stays set), so no comma separates it from the next command. The server
/// accepts that.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_time_series_or_attachment_can_open_the_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base = base_line();

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("existing"), "users/1")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .time_series_for("users/1", "Heartrate")?
        .append(base, 1.0)
        .await?;
    bulk_insert
        .store_with_id(&User::new("after"), "users/2")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .attachments_for("users/1")?
        .store("a.txt", b"abc".to_vec())
        .await?;
    bulk_insert
        .attachments_for("users/1")?
        .store("b.txt", b"def".to_vec())
        .await?;
    bulk_insert
        .store_with_id(&User::new("after"), "users/3")
        .await?;
    bulk_insert
        .counters_for("users/3")?
        .increment("c", 3)
        .await?;
    bulk_insert.finish().await?;

    assert_eq!(time_series(&store, "users/1", "Heartrate").await?.len(), 1);
    assert_eq!(
        attachment(&store, "users/1", "a.txt").await?.map(|a| a.1),
        Some(b"abc".to_vec())
    );
    assert_eq!(
        attachment(&store, "users/1", "b.txt").await?.map(|a| a.1),
        Some(b"def".to_vec())
    );
    assert!(raw_document(&store, "users/2").await?.is_some());
    assert_eq!(counter(&store, "users/3", "c").await?, Some(3));
    store.close().await;
    Ok(())
}

/// Heartbeats keep an idle bulk insert alive and are accepted by the server.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn heartbeats_on_an_idle_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert_with(
        None,
        BulkInsertOptions::new()
            .with_compression_level(CompressionLevel::Optimal)
            .with_heartbeat_check_interval_for_tests(std::time::Duration::from_millis(400)),
    )?;
    bulk_insert
        .store_with_id(&User::new("one"), "users/1")
        .await?;
    bulk_insert
        .counters_for("users/1")?
        .increment("likes", 1)
        .await?;
    // Several heartbeats (every 100 ms), one of them ending the counters command.
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    bulk_insert
        .counters_for("users/1")?
        .increment("likes", 1)
        .await?;
    bulk_insert
        .store_with_id(&User::new("two"), "users/2")
        .await?;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    bulk_insert.finish().await?;
    assert!(raw_document(&store, "users/2").await?.is_some());
    assert_eq!(counter(&store, "users/1", "likes").await?, Some(2));
    store.close().await;
    Ok(())
}

/// Node.js `RavenDB_18643`: progress arrives while the bulk insert runs.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn progress_is_reported() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut bulk_insert = store.bulk_insert()?;
    let last_ids = Arc::new(Mutex::new(Vec::new()));
    let registration = {
        let last_ids = last_ids.clone();
        bulk_insert.on_progress(move |progress| {
            last_ids
                .lock()
                .unwrap()
                .push(progress.last_processed_id.clone());
        })
    };
    let mut i = 0;
    while last_ids.lock().unwrap().is_empty() {
        assert!(i < 300, "no progress after {i} documents");
        bulk_insert
            .store(&FooBar::new(&format!("ExampleItem/{i}")))
            .await?;
        i += 1;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    bulk_insert.finish().await?;
    registration.unregister();
    assert!(last_ids.lock().unwrap().iter().all(Option::is_some));
    store.close().await;
    Ok(())
}

/// Dropping a bulk insert without finishing it finishes it in the background.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn dropping_finishes_in_the_background() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut bulk_insert = store.bulk_insert()?;
        bulk_insert
            .store_with_id(&User::new("one"), "users/1")
            .await?;
    }
    let mut stored = false;
    for _ in 0..50 {
        if raw_document(&store, "users/1").await?.is_some() {
            stored = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(stored);
    store.close().await;
    Ok(())
}

// --- typed time series (Java `test/client/timeSeries/TypedBulkInsert.java`) -------------------

/// Java's `TimeSeriesTypedSessionTest.HeartRateMeasure`.
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct HeartRateMeasure {
    #[time_series_value(0)]
    heart_rate: f64,
}

impl HeartRateMeasure {
    fn create(heart_rate: f64) -> Self {
        Self { heart_rate }
    }
}

/// Java's `TimeSeriesTypedSessionTest.StockPrice`.
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct StockPrice {
    #[time_series_value(0)]
    open: f64,
    #[time_series_value(1)]
    close: f64,
    #[time_series_value(2)]
    high: f64,
    #[time_series_value(3)]
    low: f64,
    #[time_series_value(4)]
    volume: f64,
}

/// The typed entries of a time series, read through a session.
async fn typed_time_series<V: TimeSeriesValues + Send + 'static>(
    store: &DocumentStore,
    id: &str,
    name: Option<&str>,
) -> Result<Vec<TypedTimeSeriesEntry<V>>> {
    let mut session = store.open_session()?;
    Ok(session
        .typed_time_series_for::<V>(id, name)?
        .get()
        .await?
        .unwrap_or_default())
}

// Java TypedBulkInsert.canCreateSimpleTimeSeries and canCreateSimpleTimeSeries2.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_can_create_simple_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = base_line();
    let id = "users/ayende";

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("Oren"), id).await?;
    {
        let mut series =
            bulk_insert.typed_time_series_for::<HeartRateMeasure>(id, Some("heartrate"))?;
        let measure = TypedTimeSeriesEntry::new(baseline, HeartRateMeasure::create(59.0))
            .with_tag("watches/fitbit");
        series.append_entry(&measure).await?;
    }
    bulk_insert.finish().await?;

    let entries = typed_time_series::<HeartRateMeasure>(&store, id, Some("heartrate")).await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].value.heart_rate, 59.0);
    assert_eq!(entries[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(entries[0].timestamp, baseline);

    // Two appends at one timestamp: the last one stays.
    let mut bulk_insert = store.bulk_insert()?;
    {
        let mut series =
            bulk_insert.typed_time_series_for::<HeartRateMeasure>(id, Some("heartrate"))?;
        let at = |minutes| baseline + Duration::minutes(minutes);
        series
            .append_with_tag(at(1), &HeartRateMeasure::create(59.0), "watches/fitbit")
            .await?;
        series
            .append_with_tag(at(2), &HeartRateMeasure::create(60.0), "watches/fitbit")
            .await?;
        series
            .append_with_tag(at(2), &HeartRateMeasure::create(61.0), "watches/fitbit")
            .await?;
    }
    bulk_insert.finish().await?;
    let entries = typed_time_series::<HeartRateMeasure>(&store, id, Some("heartrate")).await?;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[2].value.heart_rate, 61.0);
    store.close().await;
    Ok(())
}

// Java TypedBulkInsert.canCreateTimeSeriesWithoutPassingName.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_names_the_time_series_after_the_type() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = base_line();
    let id = "users/ayende";

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("Oren"), id).await?;
    {
        let mut series = bulk_insert.typed_time_series_for::<StockPrice>(id, None)?;
        let price = StockPrice {
            close: 1.0,
            open: 2.0,
            high: 3.0,
            low: 4.0,
            volume: 55.0,
        };
        series
            .append_entry(&TypedTimeSeriesEntry::new(baseline, price).with_tag("tag"))
            .await?;
    }
    bulk_insert.finish().await?;

    let entries = typed_time_series::<StockPrice>(&store, id, None).await?;
    assert_eq!(entries.len(), 1);
    let value = &entries[0].value;
    assert_eq!(value.close, 1.0);
    assert_eq!(value.open, 2.0);
    assert_eq!(value.high, 3.0);
    assert_eq!(value.low, 4.0);
    assert_eq!(value.volume, 55.0);
    assert_eq!(entries[0].tag.as_deref(), Some("tag"));
    assert_eq!(entries[0].timestamp, baseline);
    // The values in index order, as the plain writer would send them.
    assert_eq!(entries[0].values, [2.0, 1.0, 3.0, 4.0, 55.0]);

    let mut session = store.open_session()?;
    let user = session.load::<User>(id).await?.ok_or("no document")?;
    assert_eq!(session.advanced().time_series_for(&user)?, ["StockPrices"]);
    store.close().await;
    Ok(())
}

// Java TypedBulkInsert.canDeleteTimestamp and usingDifferentTags.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_entries_read_as_plain_entries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = base_line();
    let at = |minutes| baseline + Duration::minutes(minutes);
    let id = "users/ayende";

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("Oren"), id).await?;
    {
        let mut series =
            bulk_insert.typed_time_series_for::<HeartRateMeasure>(id, Some("heartrate"))?;
        series
            .append_with_tag(at(1), &HeartRateMeasure::create(59.0), "watches/fitbit")
            .await?;
        series
            .append_with_tag(at(2), &HeartRateMeasure::create(69.0), "watches/apple")
            .await?;
        // Without a tag.
        series
            .append(at(3), &HeartRateMeasure::create(79.0))
            .await?;
    }
    bulk_insert.finish().await?;

    let entries = time_series(&store, id, "heartrate").await?;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].values, [59.0]);
    assert_eq!(entries[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(entries[0].timestamp, at(1));
    assert_eq!(entries[1].values, [69.0]);
    assert_eq!(entries[1].tag.as_deref(), Some("watches/apple"));
    assert_eq!(entries[2].values, [79.0]);
    assert_eq!(entries[2].tag, None);

    {
        let mut session = store.open_session()?;
        session.time_series_for(id, "heartrate")?.delete_at(at(2))?;
        session.save_changes().await?;
    }
    let entries = time_series(&store, id, "heartrate").await?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].values, [59.0]);
    assert_eq!(entries[0].timestamp, at(1));
    assert_eq!(entries[1].values, [79.0]);
    assert_eq!(entries[1].timestamp, at(3));
    store.close().await;
    Ok(())
}

// Java TypedBulkInsert.canStoreAndReadMultipleTimestamps and
// canStoreAndReadMultipleTimeseriesForDifferentDocuments.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_can_store_and_read_multiple_timestamps() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = base_line();
    let at = |minutes| baseline + Duration::minutes(minutes);
    let (ayende, grisha) = ("users/ayende", "users/grisha");

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("Oren"), ayende)
        .await?;
    bulk_insert
        .typed_time_series_for::<HeartRateMeasure>(ayende, None)?
        .append_with_tag(at(1), &HeartRateMeasure::create(59.0), "watches/fitbit")
        .await?;
    // Another document and its time series in the same bulk insert.
    bulk_insert
        .store_with_id(&User::new("Grisha"), grisha)
        .await?;
    bulk_insert
        .typed_time_series_for::<HeartRateMeasure>(grisha, None)?
        .append_with_tag(at(1), &HeartRateMeasure::create(59.0), "watches/fitbit")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    {
        let mut series = bulk_insert.typed_time_series_for::<HeartRateMeasure>(ayende, None)?;
        series
            .append_with_tag(at(2), &HeartRateMeasure::create(61.0), "watches/fitbit")
            .await?;
        series
            .append_with_tag(
                at(3),
                &HeartRateMeasure::create(62.0),
                "watches/apple-watch",
            )
            .await?;
    }
    {
        let mut series = bulk_insert.typed_time_series_for::<HeartRateMeasure>(grisha, None)?;
        let measure = TypedTimeSeriesEntry::new(at(2), HeartRateMeasure::create(61.0))
            .with_tag("watches/fitbit");
        series.append_entry(&measure).await?;
    }
    bulk_insert.finish().await?;

    let entries = typed_time_series::<HeartRateMeasure>(&store, ayende, None).await?;
    let read: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.timestamp,
                entry.value.heart_rate,
                entry.tag.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            (at(1), 59.0, Some("watches/fitbit")),
            (at(2), 61.0, Some("watches/fitbit")),
            (at(3), 62.0, Some("watches/apple-watch")),
        ]
    );
    let entries = typed_time_series::<HeartRateMeasure>(&store, grisha, None).await?;
    let rates: Vec<f64> = entries.iter().map(|entry| entry.value.heart_rate).collect();
    assert_eq!(rates, [59.0, 61.0]);
    store.close().await;
    Ok(())
}

// Java TypedBulkInsert.canGetTimeSeriesNames.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_time_series_are_named_in_the_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (karmel, ayende) = ("users/karmel", "users/ayende");
    let price = StockPrice {
        open: 7547.31,
        close: 7123.5,
        ..StockPrice::default()
    };

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("Karmel"), karmel)
        .await?;
    bulk_insert
        .typed_time_series_for::<StockPrice>(karmel, Some("nasdaq2"))?
        .append_with_tag(Utc::now(), &price, "web")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .typed_time_series_for::<HeartRateMeasure>(karmel, Some("heartrate2"))?
        .append_with_tag(Utc::now(), &HeartRateMeasure::create(76.0), "watches/apple")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("Oren"), ayende)
        .await?;
    bulk_insert
        .typed_time_series_for::<StockPrice>(ayende, Some("nasdaq"))?
        .append_with_tag(Utc::now(), &price, "web")
        .await?;
    bulk_insert.finish().await?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .typed_time_series_for::<HeartRateMeasure>(ayende, Some("heartrate"))?
        .append_with_tag(Utc::now(), &HeartRateMeasure::create(58.0), "fitbit")
        .await?;
    bulk_insert.finish().await?;

    let mut session = store.open_session()?;
    let user = session.load::<User>(ayende).await?.ok_or("no document")?;
    // sorted
    assert_eq!(
        session.advanced().time_series_for(&user)?,
        ["heartrate", "nasdaq"]
    );
    let user = session.load::<User>(karmel).await?.ok_or("no document")?;
    assert_eq!(
        session.advanced().time_series_for(&user)?,
        ["heartrate2", "nasdaq2"]
    );
    store.close().await;
    Ok(())
}

/// The typed writer checks the id and the name as the plain one does, and uses the
/// conventions' collection name for the type.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn typed_bulk_insert_checks_its_arguments_and_follows_the_conventions() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |conventions| {
        conventions.find_collection_name(|entity| {
            entity.is::<HeartRateMeasure>().then(|| "Pulse".to_owned())
        })
    })?;
    let baseline = base_line();

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&User::new("Oren"), "users/1")
        .await?;
    for (id, name) in [
        ("", Some("heartrate")),
        ("users/1", Some("")),
        ("users/1", Some("INC:heartrate")),
    ] {
        let error = bulk_insert
            .typed_time_series_for::<HeartRateMeasure>(id, name)
            .unwrap_err();
        assert!(
            matches!(error, Error::InvalidArgument { .. }),
            "{id:?} {name:?}: {error:?}"
        );
    }
    bulk_insert
        .typed_time_series_for::<HeartRateMeasure>("users/1", None)?
        .append(baseline, &HeartRateMeasure::create(60.0))
        .await?;
    bulk_insert.finish().await?;

    let entries = time_series(&store, "users/1", "Pulse").await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].values, [60.0]);
    store.close().await;
    Ok(())
}
