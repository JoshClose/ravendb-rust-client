//! Ported from the Node.js client's test/Ported/Client/OptimisticConcurrency.ts and
//! test/Documents/Session/OptimisticConcurrencyModeTest.ts (MIT).

use super::common::*;
use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::commands::batches::PatchCommandData;
use ravendb_client::documents::conventions::EntityType;
use ravendb_client::documents::operations::{GetStatisticsOperation, PatchRequest};
use ravendb_client::documents::session::TransactionMode;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Foo {
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct TestObj {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    prop: Option<String>,
}

const FOO_ID: &str = "Foos/1";

async fn store_foo_one(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(Foo { name: "One".into() }, FOO_ID)?;
    session.save_changes().await?;
    Ok(())
}

/// The server's message for a document that has another change vector.
fn assert_concurrency_on_foo(result: Result<(), Error>) {
    let err = result.expect_err("a concurrency conflict");
    assert!(
        matches!(&err, Error::Concurrency { message, .. }
            if message.starts_with("Document Foos/1 has change vector A:1-")),
        "{err:?}"
    );
}

fn assert_concurrency(result: Result<(), Error>) {
    let err = result.expect_err("a concurrency conflict");
    assert!(matches!(err, Error::Concurrency { .. }), "{err:?}");
}

// --- Client/OptimisticConcurrency.ts ----------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_should_throw_exception_if_doc_exists_and_optimistic_concurrency_is_enabled()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_foo_one(&store).await?;

    let mut session = store.open_session()?;
    session.advanced().set_use_optimistic_concurrency(true);
    session.store_with_id(Foo { name: "Two".into() }, FOO_ID)?;
    assert_concurrency_on_foo(session.save_changes().await);
    store.close().await;
    Ok(())
}

async fn store_with_invalid_change_vector(change_vector: &str) -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_foo_one(&store).await?;

    let mut session = store.open_session()?;
    session.advanced().set_use_optimistic_concurrency(true);
    session.store_with_change_vector(Foo { name: "Two".into() }, FOO_ID, Some(change_vector))?;
    assert_concurrency_on_foo(session.save_changes().await);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_should_throw_exception_if_doc_exists_and_optimistic_concurrency_is_enabled_with_empty_change_vector()
-> TestResult {
    store_with_invalid_change_vector("").await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_should_throw_exception_if_doc_exists_and_optimistic_concurrency_is_enabled_with_invalid_change_vector()
-> TestResult {
    store_with_invalid_change_vector("A:1-dummyDbId").await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_should_throw_exception_if_doc_exists_and_optimistic_concurrency_is_enabled()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_foo_one(&store).await?;

    let mut session = store.open_session()?;
    session.advanced().set_use_optimistic_concurrency(true);
    session.delete_by_id_with_change_vector(FOO_ID, "A:1-dummy")?;
    assert_concurrency_on_foo(session.save_changes().await);
    store.close().await;
    Ok(())
}

// "with tombstone cleanup disabled": Node creates the database with
// `Tombstones.CleanupIntervalInMin` at its maximum. The test driver creates databases with the
// default settings, where the cleaner first runs five minutes after the database starts, long
// after these tests are done.

const TEST_OBJ_ID: &str = "TestObjs/1";

/// A store with optimistic concurrency on, and TestObjs/1 stored and deleted (a tombstone).
async fn store_with_tombstone(
    db: &ravendb_test_driver::TestDatabase,
) -> Result<DocumentStore, Box<dyn std::error::Error>> {
    #[allow(deprecated)]
    let store = store_with(db, |c| c.use_optimistic_concurrency(true))?;
    let mut session = store.open_session()?;
    session.store_with_id(TestObj::default(), TEST_OBJ_ID)?;
    session.save_changes().await?;
    session.delete_by_id(TEST_OBJ_ID)?;
    session.save_changes().await?;
    Ok(store)
}

async fn count_of_tombstones(store: &DocumentStore) -> ravendb_client::Result<i64> {
    Ok(store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?
        .count_of_tombstones)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn merged_batch_command_put_when_document_already_deleted_and_fail_on_concurrency_should_not_delete_tombstone()
-> TestResult {
    let db = database().await?;
    let store = store_with_tombstone(&db).await?;
    assert!(count_of_tombstones(&store).await? > 0);

    let mut session = store.open_session()?;
    session.store_with_change_vector(
        TestObj::default(),
        TEST_OBJ_ID,
        Some("someConflictedChangeVector"),
    )?;
    assert_concurrency(session.save_changes().await);
    assert!(count_of_tombstones(&store).await? > 0);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn merged_batch_command_patch_when_document_already_deleted_and_fail_on_concurrency_should_not_delete_tombstone()
-> TestResult {
    let db = database().await?;
    let store = store_with_tombstone(&db).await?;
    assert!(count_of_tombstones(&store).await? > 0);

    let mut session = store.open_session()?;
    session.advanced().defer(PatchCommandData::new(
        TEST_OBJ_ID,
        Some("someConflictedChangeVector"),
        PatchRequest::new("this.Prop = Changed"),
    ));
    assert_concurrency(session.save_changes().await);
    assert!(count_of_tombstones(&store).await? > 0);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn merged_put_command_when_document_already_deleted_and_fail_on_concurrency_should_not_delete_tombstone()
-> TestResult {
    let db = database().await?;
    let store = store_with_tombstone(&db).await?;
    assert!(count_of_tombstones(&store).await? > 0);

    let collection = store
        .conventions()
        .collection_name(&EntityType::of::<TestObj>())?
        .expect("a collection");
    let mut put = PutDocumentCommand::new(
        TEST_OBJ_ID,
        Some("someConflictedChangeVector"),
        &json!({ "@metadata": { "@collection": collection } }),
    )?;
    assert_concurrency(store.request_executor(None)?.execute(&mut put, None).await);
    assert!(count_of_tombstones(&store).await? > 0);
    store.close().await;
    Ok(())
}

// Not ported: the ClusterWide variant of "trx merger when merge trx of success put following by
// any failing command should return the right change vector for put" (needs cluster-wide
// transactions).

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a RavenDB server"]
async fn trx_merger_when_merge_trx_of_success_put_following_by_any_failing_command_should_return_the_right_change_vector_for_put_single_node()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let concurrency_failed_id = "TestObj/concurrencyFailed";
    let checked_id = "TestObj/checked";
    let single_node = || SessionOptions::new().transaction_mode(TransactionMode::SingleNode);

    for _ in 0..10 {
        {
            let mut session = store.open_session()?;
            session.store_with_id(TestObj::default(), concurrency_failed_id)?;
            session.save_changes().await?;
        }

        let mut failing = store.open_session()?;
        failing.advanced().set_use_optimistic_concurrency(true);
        failing.store_with_change_vector(
            TestObj::default(),
            concurrency_failed_id,
            Some("wrongChangedVector"),
        )?;

        let mut checked = store.open_session_with(single_node())?;
        let checked_entity = checked.store_with_id(TestObj::default(), checked_id)?;

        let (failed, succeeded) = tokio::join!(failing.save_changes(), checked.save_changes());
        assert_concurrency(failed);
        succeeded?;

        let mut session2 = store.open_session_with(single_node())?;
        let loaded = session2.load::<TestObj>(checked_id).await?.expect("exists");
        assert_eq!(
            session2.advanced().change_vector_for(&loaded)?,
            checked.advanced().change_vector_for(&checked_entity)?
        );

        let mut cleanup = store.open_session_with(single_node())?;
        cleanup.delete_by_id(concurrency_failed_id)?;
        cleanup.delete_by_id(checked_id)?;
        cleanup.save_changes().await?;
    }
    store.close().await;
    Ok(())
}

// --- Documents/Session/OptimisticConcurrencyModeTest.ts ---------------------------------------

// Not ported (need optimistic_concurrency_mode, which RavenDB.Client 6.2 doesn't have):
// modeSetter_updatesUseOptimisticConcurrencyField_whenCalledAfterSessionOptions,
// modeSetter_updatesUseOptimisticConcurrencyField, useOptimisticConcurrency_mapsCorrectly,
// canConfigureOptimisticConcurrencyModeForSessions,
// conventions_mutualExclusion_modeFirst_thenUseOptimistic_shouldThrow,
// conventions_mutualExclusion_useOptimisticFirst_thenMode_shouldThrow,
// conventions_setWritesAndReads_roundTrips,
// useOptimisticConcurrency_afterSessionOptionsOptimisticConcurrencyMode_shouldThrow,
// useOptimisticConcurrency_afterOptimisticConcurrencyMode_shouldThrow,
// optimisticConcurrencyMode_afterUseOptimisticConcurrency_shouldThrow,
// optimisticConcurrencyMode_{Writes,WritesAndReads}_withClusterWide_shouldThrow,
// optimisticConcurrencyMode_{Writes,WritesAndReads}_withNoTracking_shouldThrow,
// noTracking_withOptimisticConcurrencyMode_{Writes,WritesAndReads}_fromConventions_shouldThrow,
// optimisticConcurrencyMode_None_withClusterWide_shouldNotThrow,
// optimisticConcurrencyMode_withSingleNode_shouldNotThrow,
// optimisticConcurrencyMode_None_withNoTracking_shouldNotThrow.
// Not ported: the registerForConcurrencyCheck tests (a RavenDB 7.2 feature).

/// useOptimisticConcurrency_whenInheritedFromConventions_shouldNotThrow, with the boolean
/// this client has instead of Node's mode: the session starts with the conventions' value and
/// can turn it off.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn use_optimistic_concurrency_when_inherited_from_conventions() -> TestResult {
    let db = database().await?;
    #[allow(deprecated)]
    let store = store_with(&db, |c| c.use_optimistic_concurrency(true))?;
    let mut session = store.open_session()?;
    assert!(session.advanced().use_optimistic_concurrency());

    session.advanced().set_use_optimistic_concurrency(false);
    assert!(!session.advanced().use_optimistic_concurrency());

    let default_store = db.store()?;
    assert!(
        !default_store
            .open_session()?
            .advanced()
            .use_optimistic_concurrency()
    );
    default_store.close().await;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_no_tracking_for_sessions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut tracking = store.open_session_with(SessionOptions::new().no_tracking(false))?;
    assert!(tracking.advanced().is_tracking());

    let mut no_tracking = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    assert!(!no_tracking.advanced().is_tracking());
    store.close().await;
    Ok(())
}
