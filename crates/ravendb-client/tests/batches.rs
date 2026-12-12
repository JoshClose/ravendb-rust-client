//! Batches (`SingleNodeBatchCommand`) with each command type against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Core/Commands/Batches.ts`,
//! `test/Documents/Commands/DeletePrefixedCommandDataTest.ts` and
//! `test/Documents/Commands/BatchPatchCommandDataTest.ts`, with raw commands where those
//! use a session, to test the command layer itself. The other command types follow the same
//! pattern (write in a batch, check the document's metadata).

use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::commands::batches::{
    BatchOptions, BatchPatchCommandData, CommandData, CopyAttachmentCommandData,
    CountersBatchCommandData, DeleteAttachmentCommandData, DeleteCommandData,
    DeleteCompareExchangeCommandData, DeletePrefixedCommandData, ForceRevisionCommandData,
    IncrementalTimeSeriesBatchCommandData, IndexBatchOptions, JsonPatchCommandData,
    JsonPatchDocument, MoveAttachmentCommandData, PatchCommandData, PutAttachmentCommandData,
    PutCommandData, PutCompareExchangeCommandData, SingleNodeBatchCommand,
    TimeSeriesBatchCommandData,
};
use ravendb_client::documents::operations::PatchRequest;
use ravendb_client::documents::operations::counters::CounterOperation;
use ravendb_client::documents::operations::time_series::{AppendOperation, IncrementOperation};
use ravendb_client::documents::session::TransactionMode;
use ravendb_client::prelude::*;
use serde_json::{Value, json};
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn run(
    store: &DocumentStore,
    commands: Vec<Box<dyn CommandData>>,
) -> ravendb_client::Result<Vec<Value>> {
    let mut batch = SingleNodeBatchCommand::new(store.conventions(), commands);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;
    Ok(batch.into_result().results)
}

async fn load(store: &DocumentStore, ids: &[&str]) -> ravendb_client::Result<Vec<Value>> {
    let mut get = GetDocumentsCommand::with_ids(ids.iter().copied())?;
    store
        .request_executor(None)?
        .execute(&mut get, None)
        .await?;
    Ok(get.into_result().map(|r| r.results).unwrap_or_default())
}

async fn load_one(store: &DocumentStore, id: &str) -> ravendb_client::Result<Value> {
    Ok(load(store, &[id]).await?.remove(0))
}

fn put(id: &str, document: Value) -> Box<dyn CommandData> {
    Box::new(PutCommandData::new(id, None, &document).expect("a JSON document"))
}

fn name_update(id: &str) -> Box<dyn CommandData> {
    Box::new(PatchCommandData::new(
        id,
        None,
        PatchRequest::new("this.name = 'Nhoj';"),
    ))
}

// Node Batches.ts "can do batch operations".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_do_batch_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(
        &store,
        vec![
            put("users/1-A", json!({ "name": "John" })),
            put("users/2-A", json!({ "name": "Dave" })),
        ],
    )
    .await?;
    let results = run(
        &store,
        vec![
            put("users/3", json!({ "name": "James" })),
            name_update("users/1-A"),
            Box::new(DeleteCommandData::new("users/2-A", None)),
        ],
    )
    .await?;
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["Type"], "PUT");
    assert_eq!(results[1]["Type"], "PATCH");
    assert_eq!(results[2]["Type"], "DELETE");

    let users = load(&store, &["users/1-A", "users/2-A", "users/3"]).await?;
    assert_eq!(users.len(), 3);
    assert_eq!(users[0]["name"], "Nhoj");
    assert!(users[1].is_null());
    assert_eq!(users[2]["name"], "James");

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node Batches.ts "can do batch operations with batch identity request".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_do_batch_operations_with_batch_identity_request() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(
        &store,
        vec![
            put("users|", json!({ "name": "James1" })),
            put("users|", json!({ "name": "James2" })),
            put("users/123", json!({ "name": "James123" })),
            name_update("users/1-A"),
            Box::new(DeleteCommandData::new("users/2-A", None)),
            put("users|", json!({ "name": "James3" })),
            put("users|", json!({ "name": "James4" })),
        ],
    )
    .await?;

    let mut page = GetDocumentsCommand::page(0, 25);
    store
        .request_executor(None)?
        .execute(&mut page, None)
        .await?;
    assert_eq!(page.into_result().expect("a page").results.len(), 5);

    let users = load(
        &store,
        &["users/1", "users/2", "users/3", "users/4", "users/123"],
    )
    .await?;
    let names: Vec<_> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["James1", "James2", "James3", "James4", "James123"]);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node DeletePrefixedCommandDataTest "deletes every document whose id starts with the prefix".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_prefixed_deletes_every_document_whose_id_starts_with_the_prefix() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(
        &store,
        vec![
            put("users/1", json!({ "name": "John" })),
            put("users/2", json!({ "name": "Jane" })),
            put("users-archive/1", json!({ "name": "Bob" })),
        ],
    )
    .await?;
    run(
        &store,
        vec![Box::new(DeletePrefixedCommandData::new("users/"))],
    )
    .await?;

    let users = load(&store, &["users/1", "users/2", "users-archive/1"]).await?;
    assert!(users[0].is_null());
    assert!(users[1].is_null());
    assert_eq!(users[2]["name"], "Bob");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn patches_create_missing_documents_and_patch_many() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(
        &store,
        vec![
            put("companies/1", json!({ "name": "A" })),
            put("companies/2", json!({ "name": "B" })),
        ],
    )
    .await?;
    run(
        &store,
        vec![
            Box::new(BatchPatchCommandData::new(
                ["companies/1", "companies/2"],
                PatchRequest::new("this.name = args.name;").with_value("name", "Patched"),
                None,
            )?),
            Box::new(
                PatchCommandData::new(
                    "companies/3",
                    None,
                    PatchRequest::new("this.name = 'never';"),
                )
                .patch_if_missing(PatchRequest::new("this.name = 'Created';")),
            ),
        ],
    )
    .await?;
    let companies = load(&store, &["companies/1", "companies/2", "companies/3"]).await?;
    assert_eq!(companies[0]["name"], "Patched");
    assert_eq!(companies[1]["name"], "Patched");
    assert_eq!(companies[2]["name"], "Created");

    // Node BatchPatchCommandDataTest: duplicate ids are rejected, case-insensitively.
    let error = BatchPatchCommandData::new(
        ["companies/1", "Companies/1"],
        PatchRequest::new("this.name = 'test';"),
        None,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("item with the same ID was already added")
    );

    // JSON Patch.
    run(
        &store,
        vec![Box::new(JsonPatchCommandData::new(
            "companies/1",
            JsonPatchDocument::new()
                .replace("/name", "Json")?
                .add("/tags", &["a"])?,
        ))],
    )
    .await?;
    let company = load_one(&store, "companies/1").await?;
    assert_eq!(company["name"], "Json");
    assert_eq!(company["tags"], json!(["a"]));

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn attachments_in_batches() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(
        &store,
        vec![
            put("users/1", json!({ "name": "John" })),
            Box::new(PutAttachmentCommandData::new(
                "users/1",
                "photo.png",
                vec![1u8, 2, 3, 4],
                Some("image/png"),
                None,
            )?),
            Box::new(PutAttachmentCommandData::new(
                "users/1",
                "notes.txt",
                "hello",
                None,
                None,
            )?),
            put("users/2", json!({ "name": "Jane" })),
        ],
    )
    .await?;
    let attachments = |user: &Value| -> Vec<String> {
        let mut names: Vec<String> = user["@metadata"]["@attachments"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|a| a["Name"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    };
    let user = load_one(&store, "users/1").await?;
    assert_eq!(attachments(&user), ["notes.txt", "photo.png"]);
    let photo = user["@metadata"]["@attachments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["Name"] == "photo.png")
        .unwrap();
    assert_eq!(photo["Size"], 4);
    assert_eq!(photo["ContentType"], "image/png");

    run(
        &store,
        vec![
            Box::new(CopyAttachmentCommandData::new(
                "users/1",
                "photo.png",
                "users/2",
                "copy.png",
                None,
            )?),
            Box::new(MoveAttachmentCommandData::new(
                "users/1",
                "notes.txt",
                "users/2",
                "moved.txt",
                None,
            )?),
            Box::new(DeleteAttachmentCommandData::new(
                "users/1",
                "photo.png",
                None,
            )?),
        ],
    )
    .await?;
    let users = load(&store, &["users/1", "users/2"]).await?;
    assert!(attachments(&users[0]).is_empty());
    assert_eq!(attachments(&users[1]), ["copy.png", "moved.txt"]);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn counters_and_time_series_in_batches() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let now = chrono::Utc::now();

    run(
        &store,
        vec![
            put("users/1", json!({ "name": "John" })),
            Box::new(CountersBatchCommandData::new(
                "users/1",
                vec![
                    CounterOperation::increment("likes", 5),
                    CounterOperation::increment("dislikes", 1),
                ],
            )?),
            Box::new(TimeSeriesBatchCommandData::new(
                "users/1",
                "Heartrate",
                vec![
                    AppendOperation::new(now, vec![70.0]).with_tag("watches/fitbit"),
                    AppendOperation::new(now + chrono::Duration::minutes(1), vec![20.0]),
                ],
                Vec::new(),
            )?),
            Box::new(IncrementalTimeSeriesBatchCommandData::new(
                "users/1",
                "INC:Downloads",
                vec![IncrementOperation::new(now, vec![1.0])],
            )?),
        ],
    )
    .await?;
    let user = load_one(&store, "users/1").await?;
    let metadata = &user["@metadata"];
    let mut counters: Vec<_> = metadata["@counters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    counters.sort_unstable();
    assert_eq!(counters, ["dislikes", "likes"]);
    let mut series: Vec<_> = metadata["@timeseries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    series.sort_unstable();
    assert_eq!(series, ["Heartrate", "INC:Downloads"]);

    // The counter values, through the counter includes of GetDocuments.
    let mut get = GetDocumentsCommand::with_ids(["users/1"])?.counter_includes(["likes"]);
    store
        .request_executor(None)?
        .execute(&mut get, None)
        .await?;
    let includes = get.into_result().unwrap().counter_includes.unwrap();
    assert_eq!(includes["users/1"][0]["TotalValue"], 5);

    // Deleting a counter removes it from the metadata.
    run(
        &store,
        vec![Box::new(CountersBatchCommandData::new(
            "users/1",
            vec![CounterOperation::delete("dislikes")],
        )?)],
    )
    .await?;
    let user = load_one(&store, "users/1").await?;
    assert_eq!(user["@metadata"]["@counters"], json!(["likes"]));

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    run(&store, vec![put("users/1", json!({ "name": "John" }))]).await?;
    let results = run(
        &store,
        vec![Box::new(ForceRevisionCommandData::new("users/1"))],
    )
    .await?;
    assert_eq!(results[0]["Type"], "ForceRevisionCreation");
    let user = load_one(&store, "users/1").await?;
    assert!(
        user["@metadata"]["@flags"]
            .as_str()
            .is_some_and(|flags| flags.contains("HasRevisions")),
        "{user}"
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cluster_wide_batches_write_compare_exchange_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut batch = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![
            put("users/1", json!({ "name": "John" })),
            Box::new(PutCompareExchangeCommandData::new(
                "emails/john@example.com",
                &json!({ "Object": "users/1" }),
                0,
            )?),
        ],
    )
    .transaction_mode(TransactionMode::ClusterWide);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;
    let result = batch.into_result();
    assert!(result.transaction_index.is_some_and(|i| i > 0));
    let compare_exchange = result
        .results
        .iter()
        .find(|r| r["Type"] == "CompareExchangePUT")
        .expect("a compare exchange result");
    let index = compare_exchange["Index"].as_i64().unwrap();

    // Deleting with a stale index fails; with the right one it succeeds.
    let mut stale = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![Box::new(DeleteCompareExchangeCommandData::new(
            "emails/john@example.com",
            index + 100,
        ))],
    )
    .transaction_mode(TransactionMode::ClusterWide);
    assert!(
        store
            .request_executor(None)?
            .execute(&mut stale, None)
            .await
            .is_err()
    );
    let mut delete = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![Box::new(DeleteCompareExchangeCommandData::new(
            "emails/john@example.com",
            index,
        ))],
    )
    .transaction_mode(TransactionMode::ClusterWide);
    store
        .request_executor(None)?
        .execute(&mut delete, None)
        .await?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_options_are_sent() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    // No indexes exist, so waiting for them returns at once.
    let mut batch = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![put("users/1", json!({ "name": "John" }))],
    )
    .options(
        BatchOptions::new()
            .with_request_timeout(Duration::from_secs(30))
            .with_indexes(IndexBatchOptions::new(Duration::from_secs(5)).throw_on_timeout(true)),
    );
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;
    assert_eq!(batch.into_result().results.len(), 1);

    store.close().await;
    db.delete().await?;
    Ok(())
}
