//! Operations and long-running operation handles against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Documents/Operations/
//! DeleteByQueryTest.ts` ("can delete by query"), `test/Documents/Commands/
//! GetStatisticsCommandTests.ts` ("canGetStatsForCountersAndTimeSeries") and
//! `test/Ported/NextAndSeedIdentitiesTest.ts`. Documents are written with raw commands, so
//! these tests depend only on the operations.

use ravendb_client::documents::commands::batches::{
    CommandData, CountersBatchCommandData, PutCommandData, SingleNodeBatchCommand,
    TimeSeriesBatchCommandData,
};
use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::counters::CounterOperation;
use ravendb_client::documents::operations::identities::{
    GetIdentitiesOperation, NextIdentityForOperation, SeedIdentityForOperation,
};
use ravendb_client::documents::operations::time_series::AppendOperation;
use ravendb_client::documents::operations::{
    BulkOperationDetails, DeleteByQueryOperation, GetOperationStateOperation,
    GetStatisticsOperation, OperationResult, OperationStatus, PatchByQueryOperation, PatchStatus,
};
use ravendb_client::documents::queries::{IndexQuery, QueryOperationOptions};
use ravendb_client::prelude::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put_users(store: &DocumentStore, ages: &[i64]) -> ravendb_client::Result<()> {
    let commands: Vec<Box<dyn CommandData>> = ages
        .iter()
        .enumerate()
        .map(|(i, age)| -> Box<dyn CommandData> {
            Box::new(
                PutCommandData::new(
                    format!("users/{}", i + 1),
                    None,
                    &json!({ "age": age, "@metadata": { "@collection": "Users" } }),
                )
                .expect("a JSON document"),
            )
        })
        .collect();
    let mut batch = SingleNodeBatchCommand::new(store.conventions(), commands);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await
}

async fn load_all(store: &DocumentStore) -> ravendb_client::Result<Vec<Value>> {
    let mut page = GetDocumentsCommand::page(0, 1024);
    store
        .request_executor(None)?
        .execute(&mut page, None)
        .await?;
    Ok(page.into_result().map(|r| r.results).unwrap_or_default())
}

// Node DeleteByQueryTest "can delete by query".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_by_query() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_users(&store, &[5, 10]).await?;

    let operation = store
        .operations()
        .start(
            DeleteByQueryOperation::new("from users where age == 5")
                .options(QueryOperationOptions::new().retrieve_details(true)),
        )
        .await?;
    assert!(operation.id() > 0);
    let result = operation.wait_for_completion().await?;
    let bulk = result
        .as_ref()
        .and_then(OperationResult::as_bulk)
        .expect("a bulk operation result");
    assert_eq!(bulk.total, 1);
    let [BulkOperationDetails::Delete(deleted)] = bulk.details.as_slice() else {
        panic!("expected one delete detail: {:?}", bulk.details);
    };
    assert!(deleted.id.starts_with("users/"), "{deleted:?}");

    let users = load_all(&store).await?;
    assert_eq!(users.len(), 1);
    assert_eq!(users[0]["age"], 10);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_patch_by_query_with_parameters_and_options() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_users(&store, &[5, 10, 15]).await?;

    let progress = Arc::new(AtomicUsize::new(0));
    let seen = progress.clone();
    let operation = store
        .operations()
        .start(
            PatchByQueryOperation::new(
                IndexQuery::new("from Users where age > $min update { this.adult = true; }")
                    .with_parameter("min", 7)?,
            )
            .options(
                QueryOperationOptions::new()
                    .retrieve_details(true)
                    .stale_timeout(Duration::from_secs(10)),
            ),
        )
        .await?
        .on_progress(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
    let result = operation
        .wait_for_completion_with_timeout(Duration::from_secs(30))
        .await?;
    let bulk = result
        .as_ref()
        .and_then(OperationResult::as_bulk)
        .expect("a bulk operation result");
    assert_eq!(bulk.total, 2);
    assert_eq!(bulk.details.len(), 2, "details were requested");
    for details in &bulk.details {
        let BulkOperationDetails::Patch(patch) = details else {
            panic!("expected patch details: {details:?}");
        };
        assert_eq!(patch.status, PatchStatus::Patched);
        assert!(patch.change_vector.is_some(), "{patch:?}");
    }

    let mut adults: Vec<_> = load_all(&store)
        .await?
        .into_iter()
        .filter(|u| u["adult"] == true)
        .map(|u| u["age"].as_i64().unwrap())
        .collect();
    adults.sort_unstable();
    assert_eq!(adults, [10, 15]);

    // The state of a finished operation can be read directly.
    let state = store
        .maintenance()
        .send(GetOperationStateOperation::new(operation.id(), None))
        .await?
        .expect("the operation's state");
    assert_eq!(state.status, OperationStatus::Completed);

    // A missing operation has no state.
    let state = store
        .maintenance()
        .send(GetOperationStateOperation::new(999_999, None))
        .await?;
    assert!(state.is_none());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn failed_operations_report_the_server_error() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_users(&store, &[5]).await?;

    // The script throws on the server, so the operation faults.
    let operation = store
        .operations()
        .start(PatchByQueryOperation::new(
            "from Users update { throw 'boom'; }",
        ))
        .await?;
    let error = operation.wait_for_completion().await.unwrap_err();
    assert!(error.to_string().contains("boom"), "{error:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node GetStatisticsCommandTests "canGetStatsForCountersAndTimeSeries", with a batch.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_stats_for_counters_and_time_series() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let now = chrono::Utc::now();

    let mut batch = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![
            Box::new(PutCommandData::new("users/1", None, &json!({}))?),
            Box::new(CountersBatchCommandData::new(
                "users/1",
                vec![
                    CounterOperation::increment("c1", 1),
                    CounterOperation::increment("c2", 1),
                ],
            )?),
            Box::new(TimeSeriesBatchCommandData::new(
                "users/1",
                "Heartrate",
                vec![
                    AppendOperation::new(now, vec![70.0]),
                    AppendOperation::new(now + chrono::Duration::minutes(1), vec![20.0]),
                ],
                Vec::new(),
            )?),
        ],
    );
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;

    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(statistics.count_of_documents, 1);
    assert_eq!(statistics.count_of_counter_entries, 1);
    assert_eq!(statistics.count_of_time_series_segments, 1);
    assert!(statistics.last_doc_etag.is_some_and(|etag| etag > 0));
    assert!(statistics.database_change_vector.is_some());
    assert!(statistics.database_id.is_some());
    assert!(statistics.size_on_disk.is_some_and(|s| s.size_in_bytes > 0));

    // Statistics of another database through for_database.
    let other = store
        .maintenance()
        .for_database(db.name())
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(other.database_id, statistics.database_id);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node NextAndSeedIdentitiesTest, with raw commands for the documents.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn next_and_seed_identity_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut put = PutDocumentCommand::new("users|", None, &json!({ "lastName": "Adi" }))?;
    executor.execute(&mut put, None).await?;
    assert_eq!(put.into_result().id, "users/1");

    assert_eq!(
        store
            .maintenance()
            .send(NextIdentityForOperation::new("users")?)
            .await?,
        2
    );
    let mut put = PutDocumentCommand::new("users|", None, &json!({ "lastName": "Avivi" }))?;
    executor.execute(&mut put, None).await?;
    assert_eq!(put.into_result().id, "users/3");

    let identities = store
        .maintenance()
        .send(GetIdentitiesOperation::new())
        .await?;
    assert_eq!(identities.len(), 1);
    assert_eq!(identities["users|"], 3);

    let maintenance = store.maintenance();
    assert_eq!(
        maintenance
            .send(SeedIdentityForOperation::new("users", 1990, false)?)
            .await?,
        1990
    );
    assert_eq!(
        maintenance
            .send(SeedIdentityForOperation::new("users", 1975, false)?)
            .await?,
        1990
    );
    assert_eq!(
        maintenance
            .send(SeedIdentityForOperation::new("users", 1975, true)?)
            .await?,
        1975
    );

    // nextIdentityForOperationShouldCreateANewIdentityIfThereIsNone
    assert_eq!(
        maintenance
            .send(NextIdentityForOperation::new("person|")?)
            .await?,
        1
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}
