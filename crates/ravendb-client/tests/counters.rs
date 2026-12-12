//! Counter operations against a live server.
//!
//! Ported from the Node.js client's `test/Ported/Counters/CountersSingleNodeTest.ts` (MIT):
//! the tests that use `CounterBatchOperation` and `GetCountersOperation`. Documents are
//! written with raw commands until the session exists.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::counters::{
    CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
    GetCountersOperation,
};
use ravendb_client::prelude::*;
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put_user(store: &DocumentStore, id: &str, name: &str) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "name": name, "@metadata": { "@collection": "Users" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn metadata(store: &DocumentStore, id: &str) -> ravendb_client::Result<Value> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let result = command.into_result().expect("the document");
    Ok(result.results[0]["@metadata"].clone())
}

async fn batch(
    store: &DocumentStore,
    documents: Vec<DocumentCountersOperation>,
) -> ravendb_client::Result<Option<ravendb_client::documents::operations::counters::CountersDetail>>
{
    store
        .operations()
        .send(CounterBatchOperation::new(CounterBatch::new(documents)))
        .await
}

async fn total(
    store: &DocumentStore,
    id: &str,
    counter: &str,
) -> ravendb_client::Result<Option<i64>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::new(id, [counter]))
        .await?
        .expect("counters");
    assert_eq!(detail.counters.len(), 1);
    Ok(detail.counters[0].as_ref().map(|c| c.total_value))
}

// CountersSingleNodeTest: can increment counter
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increments_counters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A", "Aviv").await?;

    for (delta, expected) in [(0, 0), (10, 10), (-3, 7)] {
        batch(
            &store,
            vec![DocumentCountersOperation::new(
                "users/1-A",
                vec![CounterOperation::increment("likes", delta)],
            )],
        )
        .await?;
        assert_eq!(total(&store, "users/1-A", "likes").await?, Some(expected));
    }
    Ok(())
}

// CountersSingleNodeTest: can get counter value, getCounterValueUsingPOST
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_counter_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A", "Aviv").await?;

    for delta in [5, 10] {
        batch(
            &store,
            vec![DocumentCountersOperation::new(
                "users/1-A",
                vec![CounterOperation::increment("likes", delta)],
            )],
        )
        .await?;
    }
    assert_eq!(total(&store, "users/1-A", "likes").await?, Some(15));

    // Names longer than 1024 characters in total make the client POST the request (a
    // counter name has at most 512 bytes).
    let long_names = ["a".repeat(500), "b".repeat(500), "c".repeat(100)];
    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            long_names
                .iter()
                .zip([5, 6, 7])
                .map(|(name, delta)| CounterOperation::increment(name.clone(), delta))
                .collect(),
        )],
    )
    .await?;
    let mut names: Vec<String> = long_names.to_vec();
    names.push("no_such".into());
    let detail = store
        .operations()
        .send(GetCountersOperation::new("users/1-A", names).return_full_results(true))
        .await?
        .expect("counters");
    assert_eq!(detail.counters.len(), 4);
    assert!(detail.counters[3].is_none());
    let found: Vec<_> = detail.counters.iter().flatten().collect();
    assert_eq!(found.len(), 3);
    assert_eq!(
        found[0].counter_name.as_deref(),
        Some(long_names[0].as_str())
    );
    assert_eq!(found[0].total_value, 5);
    assert_eq!(found[2].total_value, 7);
    assert!(
        found[0]
            .counter_values
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    );

    let all = store
        .operations()
        .send(GetCountersOperation::all("users/1-A"))
        .await?
        .expect("counters");
    assert_eq!(all.counters.iter().flatten().count(), 4);
    let one = store
        .operations()
        .send(GetCountersOperation::single("users/1-A", "likes").return_full_results(true))
        .await?
        .expect("counters");
    let likes = one.counters[0].as_ref().expect("likes");
    assert_eq!(likes.total_value, 15);
    assert_eq!(likes.document_id.as_deref(), Some("users/1-A"));
    assert!(likes.counter_values.is_some());
    Ok(())
}

// CountersSingleNodeTest: can delete counter, deleteCreateWithSameNameDeleteAgain
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deletes_counters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A", "Aviv1").await?;
    put_user(&store, "users/2-A", "Aviv2").await?;

    batch(
        &store,
        vec![
            DocumentCountersOperation::new(
                "users/1-A",
                vec![CounterOperation::increment("likes", 10)],
            ),
            DocumentCountersOperation::new(
                "users/2-A",
                vec![CounterOperation::increment("likes", 20)],
            ),
        ],
    )
    .await?;
    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::delete("likes")],
        )],
    )
    .await?;
    assert_eq!(total(&store, "users/1-A", "likes").await?, None);
    assert_eq!(total(&store, "users/2-A", "likes").await?, Some(20));

    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::increment("likes", 20)],
        )],
    )
    .await?;
    assert_eq!(total(&store, "users/1-A", "likes").await?, Some(20));
    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::delete("likes")],
        )],
    )
    .await?;
    assert_eq!(total(&store, "users/1-A", "likes").await?, None);
    Ok(())
}

// CountersSingleNodeTest: multi get, multiSetAndGetViaBatch
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn sets_and_reads_several_counters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A", "Aviv1").await?;
    put_user(&store, "users/2-A", "Aviv2").await?;

    batch(
        &store,
        vec![
            DocumentCountersOperation::new(
                "users/1-A",
                vec![
                    CounterOperation::increment("likes", 5),
                    CounterOperation::increment("dislikes", 10),
                ],
            ),
            DocumentCountersOperation::new(
                "users/2-A",
                vec![CounterOperation::increment("rank", 20)],
            ),
        ],
    )
    .await?;

    let detail = store
        .operations()
        .send(GetCountersOperation::new(
            "users/1-A",
            ["likes", "dislikes"],
        ))
        .await?
        .expect("counters");
    assert_eq!(detail.counters.len(), 2);
    let value = |name: &str| {
        detail
            .counters
            .iter()
            .flatten()
            .find(|c| c.counter_name.as_deref() == Some(name))
            .map(|c| c.total_value)
    };
    assert_eq!(value("likes"), Some(5));
    assert_eq!(value("dislikes"), Some(10));

    let read = batch(
        &store,
        vec![
            DocumentCountersOperation::new(
                "users/1-A",
                vec![
                    CounterOperation::get("likes"),
                    CounterOperation::get("dislikes"),
                ],
            ),
            DocumentCountersOperation::new("users/2-A", vec![CounterOperation::get("rank")]),
        ],
    )
    .await?
    .expect("counters");
    let read: Vec<_> = read.counters.into_iter().flatten().collect();
    assert_eq!(read.len(), 3);
    assert_eq!(read[0].counter_name.as_deref(), Some("likes"));
    assert_eq!(read[0].document_id.as_deref(), Some("users/1-A"));
    assert_eq!(read[0].total_value, 5);
    assert_eq!(read[1].counter_name.as_deref(), Some("dislikes"));
    assert_eq!(read[1].total_value, 10);
    assert_eq!(read[2].counter_name.as_deref(), Some("rank"));
    assert_eq!(read[2].document_id.as_deref(), Some("users/2-A"));
    assert_eq!(read[2].total_value, 20);
    Ok(())
}

// CountersSingleNodeTest: incrementAndDeleteShouldChangeDocumentMetadata
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn counters_change_the_document_metadata() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A", "Aviv").await?;

    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::increment("likes", 10)],
        )],
    )
    .await?;
    assert_eq!(
        metadata(&store, "users/1-A").await?["@counters"],
        json!(["likes"])
    );

    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::increment("votes", 50)],
        )],
    )
    .await?;
    let counters = metadata(&store, "users/1-A").await?["@counters"].clone();
    assert_eq!(counters.as_array().map(Vec::len), Some(2));

    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::delete("likes")],
        )],
    )
    .await?;
    assert_eq!(
        metadata(&store, "users/1-A").await?["@counters"],
        json!(["votes"])
    );

    batch(
        &store,
        vec![DocumentCountersOperation::new(
            "users/1-A",
            vec![CounterOperation::delete("votes")],
        )],
    )
    .await?;
    assert!(
        metadata(&store, "users/1-A")
            .await?
            .get("@counters")
            .is_none()
    );
    Ok(())
}

// CountersSingleNodeTest: counters of a missing document
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn missing_documents_have_no_counters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let detail = store
        .operations()
        .send(GetCountersOperation::all("users/404"))
        .await?;
    assert!(detail.is_none_or(|d| d.counters.iter().flatten().count() == 0));
    Ok(())
}
