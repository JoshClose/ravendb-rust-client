//! The other raw document commands (HEAD, conditional GET, identities, operation ids) against
//! a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Core/Commands/Documents.ts`
//! ("can put get update and delete document"), `test/Documents/Commands/
//! GetNextOperationIdCommandTests.ts` and `test/Ported/NextAndSeedIdentitiesTest.ts`, and from
//! the Java client's `ConditionalLoadTest.java` (MIT). Sessions are replaced by raw commands,
//! to test the command layer itself.

use ravendb_client::documents::commands::{
    ConditionalGetDocumentsCommand, DeleteDocumentCommand, GetDocumentsCommand,
    GetNextOperationIdCommand, HeadDocumentCommand, KillOperationCommand, NextIdentityForCommand,
    PutDocumentCommand, SeedIdentityForCommand,
};
use ravendb_client::prelude::*;
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn get_by_id(
    executor: &RequestExecutor,
    id: &str,
    metadata_only: bool,
) -> ravendb_client::Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id).metadata_only(metadata_only);
    executor.execute(&mut command, None).await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next()))
}

async fn put(
    executor: &RequestExecutor,
    id: &str,
    document: &Value,
) -> ravendb_client::Result<String> {
    let mut command = PutDocumentCommand::new(id, None, document)?;
    executor.execute(&mut command, None).await?;
    Ok(command.into_result().change_vector.unwrap_or_default())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_get_update_and_delete_document() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let company = json!({
        "name": "testname",
        "phone": 1,
        "contacts": [{}, {}],
        "address1": "To be removed.",
        "address2": "Address2",
        "@metadata": { "SomeMetadataKey": "SomeMetadataValue" }
    });
    let change_vector = put(&executor, "companies/1", &company).await?;
    assert!(get_by_id(&executor, "companies/1", false).await?.is_some());
    put(&executor, "users/2", &json!({ "name": "testname2" })).await?;
    assert!(get_by_id(&executor, "users/2", false).await?.is_some());

    let mut page = GetDocumentsCommand::page(0, 25);
    executor.execute(&mut page, None).await?;
    assert_eq!(page.into_result().expect("a page").results.len(), 2);

    let mut head = HeadDocumentCommand::new("companies/1", None);
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result().as_deref(), Some(change_vector.as_str()));

    let document = get_by_id(&executor, "companies/1", true)
        .await?
        .expect("companies/1 exists");
    assert_eq!(document.as_object().map(|o| o.len()), Some(1));
    assert_eq!(
        document["@metadata"]["SomeMetadataKey"],
        "SomeMetadataValue"
    );

    let mut delete = DeleteDocumentCommand::new("companies/1", Some(&change_vector));
    executor.execute(&mut delete, None).await?;
    assert!(get_by_id(&executor, "companies/1", false).await?.is_none());
    let mut delete = DeleteDocumentCommand::new("users/2", None);
    executor.execute(&mut delete, None).await?;
    assert!(get_by_id(&executor, "users/2", false).await?.is_none());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn head_document_reports_changes_and_missing_documents() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let change_vector = put(&executor, "users/1", &json!({ "Name": "John" })).await?;

    // Not modified: the server answers 304, which the request executor handles before the
    // command sees it, so the result is None, as in C#.
    let mut head = HeadDocumentCommand::new("users/1", Some(&change_vector));
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result(), None);

    // Modified since: the new change vector.
    let updated = put(&executor, "users/1", &json!({ "Name": "Jane" })).await?;
    let mut head = HeadDocumentCommand::new("users/1", Some(&change_vector));
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result().as_deref(), Some(updated.as_str()));

    let mut head = HeadDocumentCommand::new("users/404", None);
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result(), None);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Java ConditionalLoadTest.conditionalLoad_CanGetDocumentById, with raw commands.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conditional_get_returns_the_document_only_when_it_changed() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let change_vector = put(&executor, "users/1", &json!({ "Name": "RavenDB" })).await?;

    let mut get = ConditionalGetDocumentsCommand::new("users/1", change_vector.clone());
    executor.execute(&mut get, None).await?;
    assert_eq!(get.into_result(), None, "not modified");

    let updated = put(&executor, "users/1", &json!({ "Name": "RavenDB 6.2" })).await?;
    let mut get = ConditionalGetDocumentsCommand::new("users/1", change_vector);
    executor.execute(&mut get, None).await?;
    let result = get.into_result().expect("modified");
    assert_eq!(result.results[0]["Name"], "RavenDB 6.2");
    assert_eq!(
        result.change_vector.as_deref(),
        Some(format!("\"{updated}\"").as_str())
    );

    // A missing document: the server answers 404.
    let mut get = ConditionalGetDocumentsCommand::new("users/404", "A:1-x");
    executor.execute(&mut get, None).await?;
    assert_eq!(get.into_result(), None);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_next_operation_id_and_kill_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut next = GetNextOperationIdCommand::new();
    executor.execute(&mut next, None).await?;
    let node_tag = next.node_tag().map(str::to_owned);
    let id = next.into_result();
    assert!(id > 0);
    assert!(node_tag.is_some());

    // The operation doesn't run, so killing it fails on the server.
    let mut kill = KillOperationCommand::new(id, node_tag.as_deref());
    assert!(executor.execute(&mut kill, None).await.is_err());

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node NextAndSeedIdentitiesTest, with raw commands.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn next_and_seed_identities() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut next = NextIdentityForCommand::new("users");
    executor.execute(&mut next, None).await?;
    assert_eq!(next.into_result(), 1);
    let mut next = NextIdentityForCommand::new("users");
    executor.execute(&mut next, None).await?;
    assert_eq!(next.into_result(), 2);

    let mut seed = SeedIdentityForCommand::new("users", 1990, false);
    executor.execute(&mut seed, None).await?;
    assert_eq!(seed.into_result(), 1990);
    // Without force the server only raises the value.
    let mut seed = SeedIdentityForCommand::new("users", 1975, false);
    executor.execute(&mut seed, None).await?;
    assert_eq!(seed.into_result(), 1990);
    let mut seed = SeedIdentityForCommand::new("users", 1975, true);
    executor.execute(&mut seed, None).await?;
    assert_eq!(seed.into_result(), 1975);

    // A document stored with a `users|` id takes the next value.
    let mut put = PutDocumentCommand::new("users|", None, &json!({ "Name": "Avivi" }))?;
    executor.execute(&mut put, None).await?;
    assert_eq!(put.into_result().id, "users/1976");

    store.close().await;
    db.delete().await?;
    Ok(())
}
