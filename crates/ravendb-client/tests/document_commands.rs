//! Raw document commands against a live server.
//!
//! Ported from the Node.js client's tests (MIT):
//! `test/Documents/Commands/PutDocumentCommandTests.ts`,
//! `test/Documents/Commands/GetDocumentCommandTests.ts` and
//! `test/Documents/Commands/DeleteDocumentCommandTest.ts`. The session parts of those tests
//! are replaced by raw commands until the session exists (Phase 2).

use ravendb_client::documents::commands::{
    DeleteDocumentCommand, GetDocumentsCommand, PutDocumentCommand,
};
use ravendb_client::prelude::*;
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn load(executor: &RequestExecutor, id: &str) -> ravendb_client::Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id);
    executor.execute(&mut command, None).await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next()))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_document_using_command() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut put = PutDocumentCommand::new(
        "users/1",
        None,
        &json!({ "name": "Marcin", "age": 30, "@metadata": { "@collection": "Users" } }),
    )?;
    executor.execute(&mut put, None).await?;
    let result = put.into_result();
    assert_eq!(result.id, "users/1");
    assert!(result.change_vector.is_some_and(|cv| !cv.is_empty()));

    let loaded = load(&executor, "users/1").await?.expect("users/1 exists");
    assert_eq!(loaded["name"], "Marcin");
    assert_eq!(loaded["age"], 30);
    assert_eq!(loaded["@metadata"]["@collection"], "Users");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_document_using_command_with_surrogate_pairs() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let name_with_emojis = "Marcin \u{1F621}\u{1F621}\u{1F92C}\u{1F600}😡😡🤬😀";
    let mut put = PutDocumentCommand::new(
        "users/2",
        None,
        &json!({ "name": name_with_emojis, "age": 31 }),
    )?;
    executor.execute(&mut put, None).await?;
    assert_eq!(put.into_result().id, "users/2");

    let loaded = load(&executor, "users/2").await?.expect("users/2 exists");
    assert_eq!(loaded["name"], name_with_emojis);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn loading_a_missing_document_returns_none() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut get = GetDocumentsCommand::new("users/404");
    executor.execute(&mut get, None).await?;
    assert_eq!(get.into_result(), None);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn gets_documents_with_includes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    for (id, doc) in [
        (
            "users/1",
            json!({ "Name": "Marcin", "Age": 30, "Pet": "users/4" }),
        ),
        ("users/4", json!({ "Name": "Dumbo" })),
    ] {
        let mut put = PutDocumentCommand::new(id, None, &doc)?;
        executor.execute(&mut put, None).await?;
    }

    let mut get = GetDocumentsCommand::new("users/1").includes(["Pet"]);
    executor.execute(&mut get, None).await?;
    let result = get.into_result().expect("users/1 exists");
    assert_eq!(result.results.len(), 1);
    assert_eq!(result.results[0]["Age"], 30);
    assert_eq!(result.includes.len(), 1);
    assert_eq!(result.includes["users/4"]["Name"], "Dumbo");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_document() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "name": "Marcin" }))?;
    executor.execute(&mut put, None).await?;

    let mut delete = DeleteDocumentCommand::new("users/1", None);
    executor.execute(&mut delete, None).await?;
    assert!(load(&executor, "users/1").await?.is_none());

    // Deleting a document that doesn't exist succeeds.
    let mut delete = DeleteDocumentCommand::new("users/1", None);
    executor.execute(&mut delete, None).await?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_document_by_etag() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "name": "Marcin" }))?;
    executor.execute(&mut put, None).await?;
    let change_vector = put.into_result().change_vector.expect("a change vector");

    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "name": "Marcin", "age": 5 }))?;
    executor.execute(&mut put, None).await?;

    let mut delete = DeleteDocumentCommand::new("users/1", Some(&change_vector));
    let error = executor
        .execute(&mut delete, None)
        .await
        .expect_err("it should have failed with a concurrency error");
    assert!(error.is_conflict());
    match error {
        Error::Concurrency {
            expected_change_vector,
            ..
        } => assert_eq!(
            expected_change_vector.as_deref(),
            Some(change_vector.as_str())
        ),
        other => panic!("expected a concurrency error, got {other:?}"),
    }

    // A put with a stale change vector fails the same way.
    let mut put = PutDocumentCommand::new("users/1", Some(&change_vector), &json!({}))?;
    assert!(matches!(
        executor.execute(&mut put, None).await,
        Err(Error::Concurrency { .. })
    ));

    store.close().await;
    db.delete().await?;
    Ok(())
}
