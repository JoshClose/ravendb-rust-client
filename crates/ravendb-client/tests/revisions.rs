//! Revisions against a live server: configuration, reading revisions (by id, change vector
//! and date), the revisions bin, deleting and reverting revisions, and the long-running
//! enforce-configuration and adopt-orphaned operations.
//!
//! Ported from the MIT clients' tests: the Node.js client's `test/Ported/RevisionsTest.ts`
//! and `test/Ported/Issues/RavenDB_14963.ts` (7.2's collection revisions statistics), and the
//! Python client's `ravendb/tests/jvm_migrated_tests/client_tests/revisions_tests/
//! test_revisions_operations.py`. Each test names its source. Documents are written with raw
//! commands until the session exists. Revisions are turned on per collection, which a server
//! without a license accepts; a test that the license refuses is skipped with a note.

use ravendb_client::documents::commands::{
    DeleteDocumentCommand, GetDocumentsCommand, GetRevisionsBinEntryCommand, GetRevisionsCommand,
    PutDocumentCommand,
};
use ravendb_client::documents::operations::GetCollectionRevisionsStatisticsOperation;
use ravendb_client::documents::operations::revisions::{
    AdoptOrphanedRevisionsOperation, AdoptOrphanedRevisionsResult,
    ConfigureRevisionsBinCleanerOperation, ConfigureRevisionsOperation, DeleteRevisionsOperation,
    EnforceConfigurationResult, EnforceRevisionsConfigurationOperation,
    EnforceRevisionsConfigurationParameters, GetRevisionsOperation, RevertRevisionsByIdOperation,
    RevisionsBinConfiguration, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Named {
    name: Option<String>,
}

/// Saves a revisions configuration. `Ok(false)` (after a note) when the server's license
/// refuses it.
async fn configure(
    store: &DocumentStore,
    configuration: RevisionsConfiguration,
) -> ravendb_client::Result<bool> {
    match store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(configuration))
        .await
    {
        Ok(result) => {
            assert!(result.raft_command_index.is_some_and(|index| index > 0));
            Ok(true)
        }
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a revisions test: the server's license refuses the configuration");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Turns revisions on for one collection, keeping `minimum` revisions (all when `None`).
async fn configure_collection(
    store: &DocumentStore,
    collection: &str,
    minimum: Option<i64>,
) -> ravendb_client::Result<bool> {
    let mut collection_configuration = RevisionsCollectionConfiguration::new();
    collection_configuration.minimum_revisions_to_keep = minimum;
    configure(
        store,
        RevisionsConfiguration::new().collection(collection, collection_configuration),
    )
    .await
}

async fn put(store: &DocumentStore, id: &str, collection: &str, name: &str) -> TestResult {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "Name": name, "@metadata": { "@collection": collection } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(())
}

async fn load_name(store: &DocumentStore, id: &str) -> ravendb_client::Result<Option<String>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next())
        .and_then(|document| document["Name"].as_str().map(str::to_owned)))
}

/// Port of Python's `_create_company_with_revisions`: one document saved `1 + updates` times.
async fn company_with_revisions(store: &DocumentStore, id: &str, updates: usize) -> TestResult {
    put(store, id, "Companies", "Company Name").await?;
    for i in 0..updates {
        put(store, id, "Companies", &format!("Company {i}")).await?;
    }
    Ok(())
}

async fn send<C: RavenCommand>(
    store: &DocumentStore,
    mut command: C,
) -> ravendb_client::Result<C::Result> {
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command.into_result())
}

/// The metadata of a document's revisions, newest first.
async fn revisions_metadata(store: &DocumentStore, id: &str) -> ravendb_client::Result<Vec<Value>> {
    let result = send(
        store,
        GetRevisionsCommand::by_id(id, None, None).metadata_only(true),
    )
    .await?;
    Ok(result
        .map(|result| {
            result
                .results
                .into_iter()
                .map(|revision| revision["@metadata"].clone())
                .collect()
        })
        .unwrap_or_default())
}

fn change_vector(metadata: &Value) -> String {
    metadata["@change-vector"]
        .as_str()
        .expect("a change vector")
        .to_owned()
}

async fn revision_count(store: &DocumentStore, id: &str) -> ravendb_client::Result<i32> {
    Ok(store
        .operations()
        .send(GetRevisionsOperation::<Value>::new(id))
        .await?
        .map_or(0, |result| result.total_results))
}

// Node RevisionsTest "can handle revisions".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_handle_revisions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Users", None).await? {
        return Ok(());
    }
    for i in 1..=4 {
        put(&store, "users/1", "Users", &format!("user{i}")).await?;
    }

    let all = store
        .operations()
        .send(GetRevisionsOperation::<Named>::new("users/1"))
        .await?
        .expect("revisions");
    assert_eq!(all.total_results, 4);
    let names: Vec<_> = all.results.iter().map(|r| r.name.as_deref()).collect();
    assert_eq!(
        names,
        [Some("user4"), Some("user3"), Some("user2"), Some("user1")]
    );

    let skip_first = store
        .operations()
        .send(GetRevisionsOperation::<Named>::new("users/1").start(1))
        .await?
        .expect("revisions");
    let names: Vec<_> = skip_first
        .results
        .iter()
        .map(|r| r.name.as_deref())
        .collect();
    assert_eq!(names, [Some("user3"), Some("user2"), Some("user1")]);

    let skip_first_take_two = store
        .operations()
        .send(
            GetRevisionsOperation::<Named>::new("users/1")
                .start(1)
                .page_size(2),
        )
        .await?
        .expect("revisions");
    let names: Vec<_> = skip_first_take_two
        .results
        .iter()
        .map(|r| r.name.as_deref())
        .collect();
    assert_eq!(names, [Some("user3"), Some("user2")]);

    let metadata = revisions_metadata(&store, "users/1").await?;
    assert_eq!(metadata.len(), 4);
    let paged = send(
        &store,
        GetRevisionsCommand::by_id("users/1", Some(1), Some(2)).metadata_only(true),
    )
    .await?
    .expect("revisions");
    assert_eq!(paged.results.len(), 2);
    assert!(paged.results[0].get("Name").is_none());

    let by_change_vector = send(
        &store,
        GetRevisionsCommand::by_change_vector(change_vector(&metadata[1])),
    )
    .await?
    .expect("a revision");
    assert_eq!(by_change_vector.results[0]["Name"], "user3");
    Ok(())
}

// Node RevisionsTest "canGetRevisionsByChangeVectors" and "canGetRevisionsByChangeVectorsNonExist".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_change_vectors() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Users", None).await? {
        return Ok(());
    }
    put(&store, "users/1", "Users", "Fitzchak").await?;
    for i in 0..10 {
        put(&store, "users/1", "Users", &format!("Fitzchak{i}")).await?;
    }

    let metadata = revisions_metadata(&store, "users/1").await?;
    assert_eq!(metadata.len(), 11);
    let mut change_vectors: Vec<String> = metadata.iter().map(change_vector).collect();
    change_vectors.push("NotExistsChangeVector".to_owned());

    let revisions = send(
        &store,
        GetRevisionsCommand::by_change_vectors(&change_vectors),
    )
    .await?
    .expect("revisions");
    assert_eq!(revisions.results.len(), 12);
    assert_eq!(revisions.results[0]["Name"], "Fitzchak9");
    assert_eq!(revisions.results[10]["Name"], "Fitzchak");
    assert!(revisions.results[11].is_null());

    let metadata_only = send(
        &store,
        GetRevisionsCommand::by_change_vectors(&change_vectors[..2]).metadata_only(true),
    )
    .await?
    .expect("revisions");
    assert_eq!(metadata_only.results.len(), 2);
    assert!(metadata_only.results[0].get("Name").is_none());
    assert_eq!(
        change_vector(&metadata_only.results[0]["@metadata"]),
        change_vectors[0]
    );

    let missing = send(
        &store,
        GetRevisionsCommand::by_change_vectors(["AB:1", "AB:2", "AB:3"]),
    )
    .await?
    .expect("revisions");
    assert_eq!(missing.results, vec![Value::Null; 3]);

    // A single change vector that matches nothing is a 404: no result.
    let missing_one = send(&store, GetRevisionsCommand::by_change_vector("AB:1")).await?;
    assert!(missing_one.is_none(), "{missing_one:?}");
    Ok(())
}

// Node RevisionsTest "canGetRevisionsByIdAndTimeLazily" (without the lazy session parts). The
// dates come from the revisions' `@last-modified`, so the client's clock doesn't matter.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_a_revision_by_date() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Users", None).await? {
        return Ok(());
    }
    put(&store, "users/1", "Users", "Omer").await?;
    for i in 0..3 {
        tokio::time::sleep(Duration::from_millis(20)).await;
        put(&store, "users/1", "Users", &format!("Omer{i}")).await?;
    }

    let metadata = revisions_metadata(&store, "users/1").await?;
    assert_eq!(metadata.len(), 4);
    let last_modified = |metadata: &Value| {
        ravendb_client::serde::parse_date_time(metadata["@last-modified"].as_str().unwrap())
            .unwrap()
    };
    let oldest = last_modified(&metadata[3]);
    let newest = last_modified(&metadata[0]);

    let first = send(&store, GetRevisionsCommand::before("users/1", oldest)).await?;
    assert_eq!(first.expect("a revision").results[0]["Name"], "Omer");

    let command = GetRevisionsCommand::before("users/1", newest + chrono::Duration::seconds(1));
    assert_eq!(
        command.before_date(),
        Some(newest + chrono::Duration::seconds(1))
    );
    let latest = send(&store, command).await?.expect("a revision");
    assert_eq!(latest.results[0]["Name"], "Omer2");
    Ok(())
}

// Node RevisionsTest "CanGetNullForNotExistsDocument".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_missing_document_has_no_revisions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Users", None).await? {
        return Ok(());
    }
    let revisions = store
        .operations()
        .send(GetRevisionsOperation::<Named>::new("users/1"))
        .await?;
    assert!(
        revisions
            .as_ref()
            .is_none_or(|revisions| revisions.results.is_empty()),
        "{revisions:?}"
    );
    assert!(revisions_metadata(&store, "users/1").await?.is_empty());
    Ok(())
}

// Node RevisionsTest "can list revisions bin".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_list_the_revisions_bin() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Users", None).await? {
        return Ok(());
    }
    put(&store, "users/1", "Users", "user1").await?;
    send(&store, DeleteDocumentCommand::new("users/1", None)).await?;

    let bin = send(&store, GetRevisionsBinEntryCommand::new(0, Some(20))).await?;
    assert_eq!(bin.results.len(), 1);
    assert_eq!(bin.results[0]["@metadata"]["@id"], "users/1");

    if let Some(token) = bin.continuation_token {
        let next = send(
            &store,
            GetRevisionsBinEntryCommand::from_continuation_token(token),
        )
        .await?;
        assert!(next.results.is_empty(), "{next:?}");
    }
    Ok(())
}

// Python test_revisions_operations "test_delete_revisions_by_document_id" and
// "test_delete_revisions_for_multiple_documents".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_revisions_by_document_id() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;
    company_with_revisions(&store, "companies/2", 4).await?;
    company_with_revisions(&store, "companies/3", 4).await?;
    assert_eq!(revision_count(&store, "companies/1").await?, 5);

    let result = store
        .maintenance()
        .send(DeleteRevisionsOperation::for_document("companies/1"))
        .await?;
    assert_eq!(result.total_deletes, 5);
    assert_eq!(revision_count(&store, "companies/1").await?, 0);

    let result = store
        .maintenance()
        .send(DeleteRevisionsOperation::new([
            "companies/2",
            "companies/3",
        ]))
        .await?;
    assert_eq!(result.total_deletes, 10);
    assert_eq!(revision_count(&store, "companies/2").await?, 0);
    assert_eq!(revision_count(&store, "companies/3").await?, 0);
    Ok(())
}

// Python test_revisions_operations "test_delete_revisions_by_change_vectors" and
// "test_delete_revisions_validation_is_client_side".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_revisions_by_change_vectors() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;
    let metadata = revisions_metadata(&store, "companies/1").await?;
    assert_eq!(metadata.len(), 5);
    let change_vectors: Vec<String> = metadata[..2].iter().map(change_vector).collect();

    let result = store
        .maintenance()
        .send(DeleteRevisionsOperation::for_document("companies/1").change_vectors(change_vectors))
        .await?;
    assert_eq!(result.total_deletes, 2);
    assert_eq!(revision_count(&store, "companies/1").await?, 3);

    // Checked before anything is sent.
    let error = store
        .maintenance()
        .send(DeleteRevisionsOperation::new(Vec::<String>::new()))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }), "{error:?}");
    let error = store
        .maintenance()
        .send(
            DeleteRevisionsOperation::for_document("companies/1")
                .change_vectors(["cv"])
                .range(Some(chrono::Utc::now()), None),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }), "{error:?}");
    Ok(())
}

// Python test_revisions_operations "test_delete_revisions_by_date_range".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_revisions_by_date_range() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;

    let year = |y| chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, y, 1, 1, 0, 0, 0).unwrap();
    // Nothing in the range: nothing deleted.
    let result = store
        .maintenance()
        .send(
            DeleteRevisionsOperation::for_document("companies/1")
                .range(Some(year(2000)), Some(year(2001))),
        )
        .await?;
    assert_eq!(result.total_deletes, 0);

    let result = store
        .maintenance()
        .send(
            DeleteRevisionsOperation::for_document("companies/1")
                .range(Some(year(2000)), Some(year(2100))),
        )
        .await?;
    assert_eq!(result.total_deletes, 5);
    assert_eq!(revision_count(&store, "companies/1").await?, 0);
    Ok(())
}

// Python test_revisions_operations "test_revert_revisions_by_id" and
// "test_revert_multiple_revisions_by_id".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_revert_documents_to_revisions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    let mut old_change_vectors = Vec::new();
    for id in ["companies/1", "companies/2", "companies/3"] {
        put(&store, id, "Companies", "Old Name").await?;
        put(&store, id, "Companies", "New Name").await?;
        let metadata = revisions_metadata(&store, id).await?;
        assert_eq!(metadata.len(), 2);
        // Newest first: the original revision is last.
        old_change_vectors.push((id, change_vector(&metadata[1])));
    }

    let (id, change_vector) = old_change_vectors[0].clone();
    store
        .operations()
        .send(RevertRevisionsByIdOperation::for_document(
            id,
            change_vector,
        ))
        .await?;
    assert_eq!(
        load_name(&store, "companies/1").await?.as_deref(),
        Some("Old Name")
    );
    assert_eq!(
        load_name(&store, "companies/2").await?.as_deref(),
        Some("New Name")
    );

    store
        .operations()
        .send(RevertRevisionsByIdOperation::new(
            old_change_vectors[1..].iter().cloned(),
        ))
        .await?;
    for id in ["companies/2", "companies/3"] {
        assert_eq!(load_name(&store, id).await?.as_deref(), Some("Old Name"));
    }
    Ok(())
}

// Python test_revisions_operations "test_enforce_revisions_configuration_purges_excess_revisions".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn enforcing_the_configuration_purges_excess_revisions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;
    assert_eq!(revision_count(&store, "companies/1").await?, 5);

    // Tightening the configuration affects only future changes...
    if !configure_collection(&store, "Companies", Some(2)).await? {
        return Ok(());
    }
    assert_eq!(revision_count(&store, "companies/1").await?, 5);

    // ...until it is enforced on the existing revisions.
    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::new())
        .await?;
    let result = operation.wait_for_completion().await?.expect("a result");
    let result = EnforceConfigurationResult::try_from(result)?;
    assert_eq!(result.removed_revisions, 3);
    assert!(result.scanned_documents >= 1);
    assert!(result.scanned_revisions >= 5);
    assert_eq!(revision_count(&store, "companies/1").await?, 2);
    Ok(())
}

// Python test_revisions_operations "test_enforce_revisions_configuration_with_parameters".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_enforce_the_configuration_with_parameters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;
    if !configure_collection(&store, "Companies", Some(1)).await? {
        return Ok(());
    }

    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new()
                .include_force_created(true)
                .collections(["Companies"]),
        ))
        .await?;
    let result = EnforceConfigurationResult::try_from(
        operation.wait_for_completion().await?.expect("a result"),
    )?;
    assert_eq!(result.removed_revisions, 4);
    assert_eq!(revision_count(&store, "companies/1").await?, 1);
    Ok(())
}

// Python test_revisions_operations "test_adopt_orphaned_revisions_completes".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn adopting_orphaned_revisions_completes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    put(&store, "companies/1", "Companies", "Company Name").await?;
    send(&store, DeleteDocumentCommand::new("companies/1", None)).await?;

    // Nothing is orphaned (the delete created its revision); the run must still complete.
    let operation = store
        .operations()
        .start(AdoptOrphanedRevisionsOperation::new())
        .await?;
    let result = AdoptOrphanedRevisionsResult::try_from(
        operation.wait_for_completion().await?.expect("a result"),
    )?;
    assert_eq!(result.adopted_count, 0);
    Ok(())
}

// Python test_revisions_operations "test_configure_revisions_bin_cleaner" and
// "test_configure_revisions_bin_cleaner_disabled".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_the_revisions_bin_cleaner() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let result = store
        .maintenance()
        .send(ConfigureRevisionsBinCleanerOperation::new(
            RevisionsBinConfiguration::new()
                .minimum_entries_age_to_keep_in_min(10)
                .cleaner_frequency_in_sec(100),
        ))
        .await?;
    assert!(result.raft_command_index.is_some_and(|index| index > 0));

    let result = store
        .maintenance()
        .send(ConfigureRevisionsBinCleanerOperation::new(
            RevisionsBinConfiguration::new().disabled(true),
        ))
        .await?;
    assert!(result.raft_command_index.is_some_and(|index| index > 0));
    Ok(())
}

// Node RevisionsTest "collectionCaseSensitiveTest1" and "collectionCaseSensitiveTest3".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn collection_names_ignore_case() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure(
        &store,
        RevisionsConfiguration::new().collection("uSErs", RevisionsCollectionConfiguration::new()),
    )
    .await?
    {
        return Ok(());
    }
    put(&store, "user/1", "Users", "raven").await?;
    for i in 0..10 {
        put(&store, "user/1", "Users", &format!("raven{i}")).await?;
    }
    assert_eq!(revisions_metadata(&store, "user/1").await?.len(), 11);

    let duplicate = store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new()
                .collection("users", RevisionsCollectionConfiguration::new())
                .collection("USERS", RevisionsCollectionConfiguration::new()),
        ))
        .await;
    assert!(duplicate.is_err(), "{duplicate:?}");
    Ok(())
}

// Node RavenDB_14963 "getCollectionRevisionsStatistics" (7.2).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_the_revisions_statistics_of_each_collection() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure(
        &store,
        RevisionsConfiguration::new()
            .collection("Users", RevisionsCollectionConfiguration::new())
            .collection("Companies", RevisionsCollectionConfiguration::new()),
    )
    .await?
    {
        return Ok(());
    }
    for (id, collection, name, new_name) in [
        ("Users/1", "Users", "1", "11"),
        ("Users/2", "Users", "2", "22"),
        ("Company/1", "Companies", "1", "11"),
        ("Company/2", "Companies", "2", "22"),
        ("Company/11", "Companies", "11", "1111"),
    ] {
        put(&store, id, collection, name).await?;
        put(&store, id, collection, new_name).await?;
    }

    let stats = store
        .maintenance()
        .send(GetCollectionRevisionsStatisticsOperation::new())
        .await?;
    assert_eq!(stats.count_of_revisions, 10);
    assert_eq!(stats.collections.len(), 2);
    assert_eq!(stats.collections["Users"], 4);
    assert_eq!(stats.collections["Companies"], 6);
    Ok(())
}

// 7.2's MaxOpsPerSecond, on the enforce test above (Python "test_enforce_revisions_
// configuration_with_parameters"): the server takes the throttle and still purges.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_enforce_the_configuration_with_a_throttle() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure_collection(&store, "Companies", None).await? {
        return Ok(());
    }
    company_with_revisions(&store, "companies/1", 4).await?;
    if !configure_collection(&store, "Companies", Some(1)).await? {
        return Ok(());
    }

    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new()
                .collections(["Companies"])
                .max_ops_per_second(Some(1000))?,
        ))
        .await?;
    let result = EnforceConfigurationResult::try_from(
        operation.wait_for_completion().await?.expect("a result"),
    )?;
    assert_eq!(result.removed_revisions, 4);
    assert_eq!(revision_count(&store, "companies/1").await?, 1);
    Ok(())
}
