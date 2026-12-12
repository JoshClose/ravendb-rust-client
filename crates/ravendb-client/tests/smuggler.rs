//! Exports and imports (`store.smuggler()`) against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/SmugglerTest.ts`,
//! `test/Documents/Smuggler/SmugglerStreamsTest.ts` and `test/Ported/Issues/RavenDB_10581.ts`,
//! `RavenDB_13491.ts` and `RavenDB_20656.ts`; from the Java client's `SmugglerTest.java` (MIT)
//! and from the Python client's `ravendb/tests/documents_tests/test_smuggler.py` (MIT). Each
//! test names its source.

use bytes::Bytes;
use chrono::Utc;
use futures_util::stream;
use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::commands::batches::ForceRevisionCommandData;
use ravendb_client::documents::indexes::{IndexDefinition, IndexState};
use ravendb_client::documents::operations::attachments::PutAttachmentOperation;
use ravendb_client::documents::operations::configuration::{
    ClientConfiguration, PutClientConfigurationOperation,
};
use ravendb_client::documents::operations::counters::{
    CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
};
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::operations::time_series::{
    AppendOperation, TimeSeriesBatchOperation, TimeSeriesOperation,
};
use ravendb_client::documents::operations::{
    DatabaseStatistics, GetStatisticsOperation, OperationProgress, OperationResult,
};
use ravendb_client::documents::smuggler::{
    DatabaseItemType, DatabaseRecordItemType, DatabaseSmugglerExportOptions,
    DatabaseSmugglerImportOptions, ExportCompressionAlgorithm, SmugglerResult,
};
use ravendb_client::http::HttpCompressionAlgorithm;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(60);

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
    fn new(name: &str, age: i32) -> Self {
        User {
            id: None,
            name: name.to_owned(),
            age,
        }
    }
}

/// At most this many test databases are created at once: a freshly started server times out
/// (`408`) on many simultaneous database creations.
static CREATING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

async fn database() -> ravendb_test_driver::Result<ravendb_test_driver::TestDatabase> {
    let _permit = CREATING.acquire().await;
    let mut attempts = 0;
    loop {
        match ravendb_test_driver::database().await {
            Err(ravendb_test_driver::Error::Server { status: 408, .. }) if attempts < 3 => {
                attempts += 1;
            }
            result => return result,
        }
    }
}

/// A scratch directory under the system temp directory, removed when dropped (Node's
/// `TemporaryDirContext`).
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "phase6b-smuggler-{test}-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&path).expect("a scratch directory");
        TempDir(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn statistics(store: &DocumentStore) -> ravendb_client::Result<DatabaseStatistics> {
    store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await
}

async fn wait_for_indexing(store: &DocumentStore) -> ravendb_client::Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let stats = statistics(store).await?;
        if let Some(errored) = stats.indexes.iter().find(|i| i.state == IndexState::Error) {
            panic!("index {} is in the error state", errored.name);
        }
        if stats.indexes.iter().all(|i| !i.is_stale) {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "indexes still stale");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn increment(
    store: &DocumentStore,
    id: &str,
    counter: &str,
    delta: i64,
) -> ravendb_client::Result<()> {
    store
        .operations()
        .send(CounterBatchOperation::new(CounterBatch::new(vec![
            DocumentCountersOperation::new(id, vec![CounterOperation::increment(counter, delta)]),
        ])))
        .await?;
    Ok(())
}

async fn append(
    store: &DocumentStore,
    id: &str,
    name: &str,
    value: f64,
) -> ravendb_client::Result<()> {
    let mut operation = TimeSeriesOperation::new(name);
    operation.append(AppendOperation::new(Utc::now(), [value]));
    store
        .operations()
        .send(TimeSeriesBatchOperation::new(id, operation))
        .await
}

/// Port of `addUsers` (SmugglerTest.ts): three users, a counter, a time series entry and an
/// index.
async fn add_users(store: &DocumentStore) -> ravendb_client::Result<()> {
    let mut session = store.open_session()?;
    session.store_with_id(User::new("John", 3), "users/1")?;
    session.store_with_id(User::new("Jane", 5), "users/2")?;
    session.store_with_id(User::new("Tarzan", 2), "users/3")?;
    session.save_changes().await?;

    increment(store, "users/1", "stars", 1).await?;
    append(store, "users/1", "Stars", 5.0).await?;

    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "Users/ByName",
        )
        .map("from u in docs.Users select new { u.Name }")
        .build()?]))
        .await?;
    wait_for_indexing(store).await
}

async fn store_users(store: &DocumentStore, count: usize) -> ravendb_client::Result<()> {
    let mut session = store.open_session()?;
    for i in 0..count {
        session.store_with_id(User::new(&format!("user-{i}"), 0), format!("users/{i}"))?;
    }
    session.save_changes().await
}

async fn load_user(store: &DocumentStore, id: &str) -> ravendb_client::Result<Option<User>> {
    let mut session = store.open_session()?;
    Ok(session.load::<User>(id).await?.map(|doc| doc.get()))
}

fn smuggler_result(result: Option<OperationResult>) -> SmugglerResult {
    match result {
        Some(OperationResult::Smuggler(result)) => *result,
        other => panic!("expected a smuggler result, got {other:?}"),
    }
}

async fn export_file(
    store: &DocumentStore,
    options: &DatabaseSmugglerExportOptions,
    file: &Path,
) -> ravendb_client::Result<SmugglerResult> {
    let operation = store.smuggler().export(options, file).await?;
    Ok(smuggler_result(
        operation.wait_for_completion_with_timeout(TIMEOUT).await?,
    ))
}

async fn import_file(
    store: &DocumentStore,
    options: &DatabaseSmugglerImportOptions,
    file: &Path,
) -> ravendb_client::Result<SmugglerResult> {
    let operation = store.smuggler().import(options, file).await?;
    Ok(smuggler_result(
        operation.wait_for_completion_with_timeout(TIMEOUT).await?,
    ))
}

/// Exports into memory through a duplex pipe, reading the other end while the export runs.
async fn export_to_bytes(
    store: &DocumentStore,
    options: &DatabaseSmugglerExportOptions,
) -> ravendb_client::Result<(Vec<u8>, SmugglerResult)> {
    let (writer, mut reader) = tokio::io::duplex(64 * 1024);
    let operation = store.smuggler().export_to_writer(options, writer).await?;
    let read = tokio::spawn(async move {
        let mut buffer = Vec::new();
        reader.read_to_end(&mut buffer).await.map(|_| buffer)
    });
    let result = smuggler_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?);
    let buffer = read.await.expect("the reader task").expect("the export");
    Ok((buffer, result))
}

// SmugglerTest.ts: can export database (also SmugglerTest.java canExportDatabase)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_export_database() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let dir = TempDir::new("export");
    let file = dir.file("exported-db.ravendb-full-backup");

    let progress = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&progress);
    let operation = store
        .smuggler()
        .export(&DatabaseSmugglerExportOptions::new(), &file)
        .await?
        .on_progress(move |p| seen.lock().unwrap().push(p.clone()));
    assert!(operation.id() > 0);
    let result = smuggler_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?);

    assert!(std::fs::metadata(&file)?.len() > 0);
    assert_eq!(result.documents.read_count, 3);
    assert_eq!(result.indexes.read_count, 1);
    assert_eq!(result.counters.read_count, 1);
    assert_eq!(result.time_series.read_count, 1);
    assert!(result.documents.start_time.is_some());
    assert!(result.last_etag() > 0);
    assert!(!result.messages.is_empty());
    // Whatever progress was reported is typed.
    for progress in progress.lock().unwrap().iter() {
        assert!(
            matches!(progress, OperationProgress::Smuggler(_)),
            "{progress:?}"
        );
    }
    store.close().await;
    Ok(())
}

// SmugglerTest.ts: can import exported database (also SmugglerTest.java)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_import_exported_database() -> TestResult {
    let dir = TempDir::new("import");
    let file = dir.file("exported-db-2.ravendb-full-backup");
    let source = database().await?;
    let source_store = source.store()?;
    add_users(&source_store).await?;
    export_file(&source_store, &DatabaseSmugglerExportOptions::new(), &file).await?;
    source_store.close().await;

    let target = database().await?;
    let store = target.store()?;
    let result = import_file(&store, &DatabaseSmugglerImportOptions::new(), &file).await?;
    assert_eq!(result.documents.read_count, 3);
    assert!(!result.messages.is_empty());

    let stats = statistics(&store).await?;
    assert_eq!(stats.count_of_indexes, 1);
    assert_eq!(stats.count_of_documents, 3);
    assert_eq!(stats.count_of_time_series_segments, 1);
    assert_eq!(stats.count_of_counter_entries, 1);
    assert_eq!(load_user(&store, "users/2").await?.unwrap().name, "Jane");
    store.close().await;
    Ok(())
}

// SmugglerTest.ts: can export and import with maxReadOpsPerSecond, skipCorruptedData and
// timeSeriesDeletedRanges
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_export_and_import_with_read_limits_and_skip_corrupted_data() -> TestResult {
    let dir = TempDir::new("limits");
    let file = dir.file("exported-db-3.ravendb-full-backup");
    let source = database().await?;
    let source_store = source.store()?;
    add_users(&source_store).await?;
    let options = DatabaseSmugglerExportOptions::new()
        .max_read_ops_per_second(1000)
        .skip_corrupted_data(true);
    assert!(
        options
            .operate_on_types
            .contains(DatabaseItemType::TIME_SERIES_DELETED_RANGES)
    );
    export_file(&source_store, &options, &file).await?;
    source_store.close().await;

    let target = database().await?;
    let store = target.store()?;
    let options = DatabaseSmugglerImportOptions::new()
        .max_read_ops_per_second(1000)
        .skip_corrupted_data(true);
    import_file(&store, &options, &file).await?;
    assert_eq!(statistics(&store).await?.count_of_documents, 3);
    store.close().await;
    Ok(())
}

// SmugglerTest.ts: exports only the selected database record types
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exports_only_the_selected_database_record_types() -> TestResult {
    let dir = TempDir::new("record-types");
    let file = dir.file("exported-db-4.ravendb-full-backup");
    let source = database().await?;
    let source_store = source.store()?;
    let revisions = source_store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new().default_config(RevisionsCollectionConfiguration::new()),
        ))
        .await;
    let mut client = ClientConfiguration::default();
    client.max_number_of_requests_per_session = Some(80);
    let client = source_store
        .maintenance()
        .send(PutClientConfigurationOperation::new(client))
        .await;
    if matches!(revisions, Err(Error::LicenseLimit { .. }))
        || matches!(client, Err(Error::LicenseLimit { .. }))
    {
        eprintln!("skipping: the server's license refuses revisions or client configuration");
        return Ok(());
    }
    revisions?;
    client?;

    let options = DatabaseSmugglerExportOptions::new().operate_on_database_record_types(
        DatabaseRecordItemType::CLIENT
            | DatabaseRecordItemType::QUEUE_ETLS
            | DatabaseRecordItemType::POSTGRE_SQL_INTEGRATION,
    );
    export_file(&source_store, &options, &file).await?;
    source_store.close().await;

    let target = database().await?;
    let store = target.store()?;
    let result = import_file(&store, &DatabaseSmugglerImportOptions::new(), &file).await?;
    assert!(result.database_record.client_configuration_updated);
    assert!(!result.database_record.revisions_configuration_updated);
    assert!(result.database_record.to_string().contains("- Client"));
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(target.name()))
        .await?
        .expect("the database record");
    assert_eq!(
        record
            .client
            .as_ref()
            .expect("a client configuration")
            .max_number_of_requests_per_session,
        Some(80)
    );
    assert!(record.revisions.is_none());
    store.close().await;
    Ok(())
}

// SmugglerTest.ts: imports a single file even when a .part1 file exists next to it (also
// SmugglerTest.java importFromFileIgnoresSiblingPartFiles)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn imports_a_single_file_even_when_a_part_file_exists_next_to_it() -> TestResult {
    let dir = TempDir::new("part-files");
    let file = dir.file("exported-db-5.ravendb-full-backup");
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    export_file(&store, &DatabaseSmugglerExportOptions::new(), &file).await?;
    let mut part = file.clone().into_os_string();
    part.push(".part1");
    std::fs::write(&part, "not a ravendb dump")?;

    let target = database().await?;
    let target_store = target.store()?;
    import_file(&target_store, &DatabaseSmugglerImportOptions::new(), &file).await?;
    assert_eq!(statistics(&target_store).await?.count_of_documents, 3);
    store.close().await;
    target_store.close().await;
    Ok(())
}

/// Port of SmugglerStreamsTest.ts's `beforeEach`: ten users and an attachment.
async fn add_users_with_attachment(store: &DocumentStore) -> ravendb_client::Result<()> {
    store_users(store, 10).await?;
    store
        .operations()
        .send(PutAttachmentOperation::new(
            "users/0",
            "photo.jpg",
            b"123".to_vec(),
        ))
        .await?;
    Ok(())
}

// SmugglerStreamsTest.ts: exports to a stream; imports from a stream (also the Python
// client's test_exports_into_a_stream and SmugglerTest.java
// importFromStreamLeavesCallerStreamOpen)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exports_to_a_writer_and_imports_from_a_reader() -> TestResult {
    let source = database().await?;
    let source_store = source.store()?;
    add_users_with_attachment(&source_store).await?;
    let (dump, exported) =
        export_to_bytes(&source_store, &DatabaseSmugglerExportOptions::new()).await?;
    assert!(!dump.is_empty());
    assert_eq!(exported.documents.read_count, 10);
    assert_eq!(exported.documents.attachments.read_count, 1);
    assert!(exported.elapsed > Duration::ZERO);

    let target = database().await?;
    let store = target.store()?;
    let operation = store
        .smuggler()
        .import_from_reader(
            &DatabaseSmugglerImportOptions::new(),
            std::io::Cursor::new(dump),
        )
        .await?;
    let imported = smuggler_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?);
    assert_eq!(imported.documents.read_count, 10);
    let stats = statistics(&store).await?;
    assert_eq!(stats.count_of_documents, 10);
    assert_eq!(stats.count_of_attachments, 1);
    source_store.close().await;
    store.close().await;
    Ok(())
}

// SmugglerStreamsTest.ts: imports from a stream that arrives in small chunks
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn imports_from_a_stream_that_arrives_in_small_chunks() -> TestResult {
    let source = database().await?;
    let source_store = source.store()?;
    add_users_with_attachment(&source_store).await?;
    let (dump, _) = export_to_bytes(&source_store, &DatabaseSmugglerExportOptions::new()).await?;
    let chunks: Vec<std::io::Result<Bytes>> = dump
        .chunks(64)
        .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
        .collect();

    let target = database().await?;
    let store = target.store()?;
    let operation = store
        .smuggler()
        .import_from_stream(&DatabaseSmugglerImportOptions::new(), stream::iter(chunks))
        .await?;
    operation.wait_for_completion_with_timeout(TIMEOUT).await?;
    assert_eq!(statistics(&store).await?.count_of_documents, 10);
    source_store.close().await;
    store.close().await;
    Ok(())
}

// SmugglerStreamsTest.ts: exports straight into another database
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exports_straight_into_another_database() -> TestResult {
    let source = database().await?;
    let source_store = source.store()?;
    add_users_with_attachment(&source_store).await?;
    let target = database().await?;
    let target_store = target.store()?;

    let operation = source_store
        .smuggler()
        .export_to_database(
            &DatabaseSmugglerExportOptions::new(),
            &target_store.smuggler(),
        )
        .await?;
    let result = smuggler_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?);
    assert_eq!(result.documents.read_count, 10);

    let stats = statistics(&target_store).await?;
    assert_eq!(stats.count_of_documents, 10);
    assert_eq!(stats.count_of_attachments, 1);
    source_store.close().await;
    target_store.close().await;
    Ok(())
}

// SmugglerTest.java: canUseBetweenOption
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exports_only_the_selected_types_into_another_database() -> TestResult {
    let source = database().await?;
    let source_store = source.store()?;
    add_users(&source_store).await?;
    let target = database().await?;
    let target_store = target.store()?;

    let options =
        DatabaseSmugglerExportOptions::new().operate_on_types(DatabaseItemType::DOCUMENTS);
    source_store
        .smuggler()
        .export_to_database(&options, &target_store.smuggler())
        .await?
        .wait_for_completion_with_timeout(TIMEOUT)
        .await?;

    let stats = statistics(&target_store).await?;
    // Indexes weren't asked for.
    assert_eq!(stats.count_of_indexes, 0);
    assert_eq!(stats.count_of_documents, 3);
    source_store.close().await;
    target_store.close().await;
    Ok(())
}

async fn put_raw(store: &DocumentStore, id: &str, name: &str) -> ravendb_client::Result<String> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "name": name, "@metadata": { "@collection": "Users" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command.into_result().id)
}

// RavenDB_10581.ts: shouldWork (the target's identities move past the imported ids)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exports_identities_into_another_database() -> TestResult {
    let source = database().await?;
    let store1 = source.store()?;
    let target = database().await?;
    let store2 = target.store()?;
    let first = put_raw(&store1, "users|", "John").await?;
    put_raw(&store1, &first, "Doe").await?;
    put_raw(&store1, "users|", "Bob").await?;

    let operation = store1
        .smuggler()
        .export_to_database(&DatabaseSmugglerExportOptions::new(), &store2.smuggler())
        .await?;
    let result = smuggler_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?);
    assert_eq!(result.identities.read_count, 1);

    assert_eq!(put_raw(&store2, "users|", "Bob").await?, "users/3");
    store1.close().await;
    store2.close().await;
    Ok(())
}

// RavenDB_13491.ts: should_report_errors_on_attempt_to_import_counter_of_non_existing_document
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reports_counters_of_missing_documents_as_errors() -> TestResult {
    let dir = TempDir::new("missing-documents");
    let file = dir.file("export.ravendbdump");
    let source = database().await?;
    let store1 = source.store()?;
    let target = database().await?;
    let store2 = target.store()?;
    store_users(&store1, 2).await?;
    increment(&store1, "users/0", "downloads", 100).await?;
    increment(&store1, "users/1", "downloads", 200).await?;

    let mut options = DatabaseSmugglerExportOptions::new();
    options.operate_on_types -= DatabaseItemType::DOCUMENTS;
    let exported = export_file(&store1, &options, &file).await?;
    assert_eq!(exported.documents.read_count, 0);
    assert_eq!(exported.counters.read_count, 2);

    let imported = import_file(&store2, &DatabaseSmugglerImportOptions::new(), &file).await?;
    assert_eq!(imported.documents.read_count, 0);
    assert_eq!(imported.counters.read_count, 2);
    assert_eq!(imported.counters.errored_count, 2);
    for id in ["users/0", "users/1"] {
        let expected = format!(
            "Document '{id}' does not exist. Cannot operate on counters of a missing document"
        );
        assert!(
            imported.messages.iter().any(|m| m.contains(&expected)),
            "{:?}",
            imported.messages
        );
    }
    let stats = statistics(&store2).await?;
    assert_eq!(stats.count_of_documents, 0);
    assert_eq!(stats.count_of_counter_entries, 0);
    store1.close().await;
    store2.close().await;
    Ok(())
}

fn assert_counts(result: &SmugglerResult, skipped: i64) {
    assert_eq!(result.documents.read_count, 2);
    assert_eq!(result.documents.skipped_count, skipped);
    assert_eq!(result.documents.errored_count, 0);
    assert_eq!(result.documents.attachments.read_count, 2);
    assert_eq!(result.documents.attachments.errored_count, 0);
    assert_eq!(result.revision_documents.read_count, 2);
    assert_eq!(result.revision_documents.skipped_count, skipped);
    assert_eq!(result.revision_documents.errored_count, 0);
    assert_eq!(result.revision_documents.attachments.read_count, 2);
    assert_eq!(result.revision_documents.attachments.errored_count, 0);
    assert_eq!(result.counters.read_count, 2);
    assert_eq!(result.counters.skipped_count, skipped);
    assert_eq!(result.counters.errored_count, 0);
    assert_eq!(result.time_series.read_count, 2);
    assert_eq!(result.time_series.skipped_count, skipped);
    assert_eq!(result.time_series.errored_count, 0);
}

// RavenDB_20656.ts: should_Not_Export_TimeSeries_Counters_Attachments_Revisions_Of_Skipped_Document
// (the transform script)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_transform_script_skips_the_items_of_skipped_documents() -> TestResult {
    let dir = TempDir::new("transform");
    let file1 = dir.file("export1.ravendbdump");
    let file2 = dir.file("export2.ravendbdump");
    let source = database().await?;
    let store = source.store()?;
    let mut session = store.open_session()?;
    session.store_with_id(User::new("HR", 0), "users/1")?;
    session.store_with_id(User::new("CF", 0), "users/2")?;
    session.save_changes().await?;
    for (id, series, attachment, delta) in [
        ("users/1", "HR_TS", vec![1u8, 2, 3], 6),
        ("users/2", "CF_TS", vec![3u8, 2, 1], 3),
    ] {
        append(&store, id, series, 3.0).await?;
        store
            .operations()
            .send(PutAttachmentOperation::new(id, "A1", attachment))
            .await?;
        increment(&store, id, "C1", delta).await?;
    }
    let mut session = store.open_session()?;
    session
        .advanced()
        .defer(ForceRevisionCommandData::new("users/1"));
    session
        .advanced()
        .defer(ForceRevisionCommandData::new("users/2"));
    session.save_changes().await?;

    let result = export_file(&store, &DatabaseSmugglerExportOptions::new(), &file1).await?;
    assert_counts(&result, 0);

    let skip = DatabaseSmugglerExportOptions::new()
        .transform_script("var name = this.Name;\nif (name == 'CF')\n   throw 'skip';\n");
    let result = export_file(&store, &skip, &file2).await?;
    assert_counts(&result, 1);
    assert!(
        result
            .documents
            .to_string()
            .starts_with("Skipped: 1. Read: 2.")
    );
    store.close().await;

    let target = database().await?;
    let store = target.store()?;
    let result = import_file(&store, &DatabaseSmugglerImportOptions::new(), &file1).await?;
    assert_counts(&result, 0);
    store.close().await;
    Ok(())
}

// test_smuggler.py: test_an_export_narrowed_to_one_collection_leaves_the_rest_behind
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_export_narrowed_to_one_collection_leaves_the_rest_behind() -> TestResult {
    let dir = TempDir::new("collections");
    let file = dir.file("users-only.ravendbdump");
    let source = database().await?;
    let source_store = source.store()?;
    store_users(&source_store, 3).await?;
    let mut command = PutDocumentCommand::new(
        "orders/1",
        None,
        &json!({ "Name": "an order", "@metadata": { "@collection": "Orders" } }),
    )?;
    source_store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;

    let options = DatabaseSmugglerExportOptions::new()
        .operate_on_types(DatabaseItemType::DOCUMENTS)
        .collections(["Users"]);
    let exported = export_file(&source_store, &options, &file).await?;
    assert_eq!(exported.documents.read_count, 3);

    let target = database().await?;
    let store = target.store()?;
    import_file(&store, &DatabaseSmugglerImportOptions::new(), &file).await?;
    assert!(load_user(&store, "users/0").await?.is_some());
    let stats = statistics(&store).await?;
    assert_eq!(stats.count_of_documents, 3);
    source_store.close().await;
    store.close().await;
    Ok(())
}

// test_smuggler.py: test_export_creates_the_target_directory
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn export_creates_the_target_directory() -> TestResult {
    let dir = TempDir::new("nested");
    let file = dir
        .0
        .join("nested")
        .join("deeper")
        .join("export.ravendbdump");
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 1).await?;
    export_file(&store, &DatabaseSmugglerExportOptions::new(), &file).await?;
    assert!(file.is_file());
    store.close().await;
    Ok(())
}

// test_smuggler.py: test_for_database_targets_another_database_on_the_same_store
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn for_database_targets_another_database_of_the_same_store() -> TestResult {
    let dir = TempDir::new("for-database");
    let file = dir.file("export.ravendbdump");
    let source = database().await?;
    let store = source.store()?;
    let target = database().await?;
    store_users(&store, 2).await?;

    let smuggler = store.smuggler();
    assert_eq!(
        smuggler.for_database(source.name()).database(),
        Some(source.name())
    );
    smuggler
        .export(&DatabaseSmugglerExportOptions::new(), &file)
        .await?
        .wait_for_completion_with_timeout(TIMEOUT)
        .await?;
    smuggler
        .for_database(target.name())
        .import(&DatabaseSmugglerImportOptions::new(), &file)
        .await?
        .wait_for_completion_with_timeout(TIMEOUT)
        .await?;

    let target_store = target.store()?;
    assert_eq!(
        load_user(&target_store, "users/1").await?.unwrap().name,
        "user-1"
    );
    store.close().await;
    target_store.close().await;
    Ok(())
}

// The import's options part is compressed as the conventions say (C#'s
// BlittableJsonContent); exports can ask for gzip or zstd dumps.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn imports_with_each_http_compression_and_exports_with_each_dump_compression() -> TestResult {
    let source = database().await?;
    let source_store = source.store()?;
    store_users(&source_store, 4).await?;

    for algorithm in [
        ExportCompressionAlgorithm::Gzip,
        ExportCompressionAlgorithm::Zstd,
    ] {
        let options = DatabaseSmugglerExportOptions::new().compression_algorithm(algorithm);
        let (dump, _) = export_to_bytes(&source_store, &options).await?;
        match algorithm {
            ExportCompressionAlgorithm::Gzip => assert_eq!(&dump[..2], &[0x1f, 0x8b]),
            _ => assert_eq!(&dump[..4], &[0x28, 0xb5, 0x2f, 0xfd]),
        }

        for conventions in [
            DocumentConventions::builder()
                .http_compression_algorithm(HttpCompressionAlgorithm::Zstd)
                .build()?,
            DocumentConventions::builder()
                .use_http_compression(false)
                .build()?,
            DocumentConventions::default(),
        ] {
            let target = database().await?;
            let store = target
                .store_builder()?
                .conventions(conventions)
                .initialize()?;
            // The options say to skip everything but documents of the Users collection.
            let import = DatabaseSmugglerImportOptions::new()
                .operate_on_types(DatabaseItemType::DOCUMENTS)
                .transform_script("if (this.Name == 'user-0') throw 'skip';");
            let result = smuggler_result(
                store
                    .smuggler()
                    .import_from_reader(&import, std::io::Cursor::new(dump.clone()))
                    .await?
                    .wait_for_completion_with_timeout(TIMEOUT)
                    .await?,
            );
            assert_eq!(result.documents.read_count, 4);
            assert_eq!(result.documents.skipped_count, 1);
            assert_eq!(statistics(&store).await?.count_of_documents, 3);
            store.close().await;
        }
    }
    source_store.close().await;
    Ok(())
}

// ImportIncrementalAsync: a full backup and its incremental backup, imported in order.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn imports_a_full_backup_and_its_incrementals_in_order() -> TestResult {
    let dir = TempDir::new("incremental");
    let source = database().await?;
    let source_store = source.store()?;
    add_users(&source_store).await?;
    export_file(
        &source_store,
        &DatabaseSmugglerExportOptions::new(),
        &dir.file("2018-11-08-10-46.ravendb-full-backup"),
    )
    .await?;
    let mut session = source_store.open_session()?;
    session.store_with_id(User::new("Cheeta", 7), "users/4")?;
    session.save_changes().await?;
    // An incremental backup holds what changed since the previous one; a full export works
    // as well for this test.
    export_file(
        &source_store,
        &DatabaseSmugglerExportOptions::new(),
        &dir.file("2018-11-08-10-47.ravendb-incremental-backup"),
    )
    .await?;
    std::fs::write(dir.file("notes.txt"), "not a backup")?;
    source_store.close().await;

    let target = database().await?;
    let store = target.store()?;
    store
        .smuggler()
        .import_incremental(&DatabaseSmugglerImportOptions::new(), &dir.0)
        .await?;
    let stats = statistics(&store).await?;
    assert_eq!(stats.count_of_documents, 4);
    assert_eq!(stats.count_of_indexes, 1);
    assert_eq!(load_user(&store, "users/4").await?.unwrap().name, "Cheeta");
    store.close().await;
    Ok(())
}

// Failures: a file that can't be opened, a destination that can't be written and a dump the
// server rejects.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reports_files_that_cannot_be_read_or_written_and_rejected_dumps() -> TestResult {
    let dir = TempDir::new("failures");
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 1).await?;

    let missing = store
        .smuggler()
        .import(
            &DatabaseSmugglerImportOptions::new(),
            dir.file("missing.ravendbdump"),
        )
        .await;
    assert!(
        matches!(missing, Err(Error::InvalidOperation { .. })),
        "{missing:?}"
    );

    // A directory where the file should go.
    let blocked = dir.file("blocked");
    std::fs::create_dir_all(blocked.join("child"))?;
    let failed = match store
        .smuggler()
        .export(&DatabaseSmugglerExportOptions::new(), &blocked)
        .await
    {
        Ok(operation) => operation
            .wait_for_completion_with_timeout(TIMEOUT)
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    };
    match failed {
        Err(Error::InvalidOperation { message, .. }) => {
            assert!(
                message.starts_with("Cannot export to selected path"),
                "{message}"
            );
        }
        other => panic!("expected the export to fail, got {other:?}"),
    }

    let garbage = store
        .smuggler()
        .import_from_reader(
            &DatabaseSmugglerImportOptions::new(),
            &b"this is not a ravendb dump"[..],
        )
        .await;
    let outcome = match garbage {
        Ok(operation) => operation
            .wait_for_completion_with_timeout(TIMEOUT)
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    };
    assert!(outcome.is_err(), "{outcome:?}");
    store.close().await;
    Ok(())
}
