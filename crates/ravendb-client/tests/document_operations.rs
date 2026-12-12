//! Statistics, patching and the other document commands against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/PatchTest.ts` ("can patch
//! single document"), `test/Ported/JsonPatchTests.ts`, `test/Ported/Core/Commands/Other.ts`
//! ("canGetDatabaseStatistics", the detailed counts) and `test/Ported/UniqueValuesTest.ts`
//! (the compare exchange count). Documents are written with raw commands until the session
//! exists.

use ravendb_client::documents::commands::batches::JsonPatchDocument;
use ravendb_client::documents::commands::{
    GetCollectionFieldsCommand, GetConflictsCommand, GetDocumentSizeCommand, GetDocumentsCommand,
    GetNextServerOperationIdCommand, PreviewCollectionCommand, PutDocumentCommand,
};
use ravendb_client::documents::operations::compare_exchange::PutCompareExchangeValueOperation;
use ravendb_client::documents::operations::{
    GetCollectionStatisticsOperation, GetDetailedCollectionStatisticsOperation,
    GetDetailedStatisticsOperation, GetEssentialStatisticsOperation, JsonPatchOperation,
    PatchOperation, PatchRequest, PatchStatus,
};
use ravendb_client::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put(store: &DocumentStore, id: &str, document: Value) -> ravendb_client::Result<String> {
    let mut command = PutDocumentCommand::new(id, None, &document)?;
    let executor = store.request_executor(None)?;
    executor.execute(&mut command, None).await?;
    Ok(command.into_result().change_vector.unwrap_or_default())
}

async fn put_user(store: &DocumentStore, id: &str, name: &str) -> ravendb_client::Result<String> {
    put(
        store,
        id,
        json!({ "name": name, "@metadata": { "@collection": "Users" } }),
    )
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

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_essential_and_detailed_statistics() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    for i in 1..=3 {
        put_user(&store, &format!("users/{i}"), "Jane").await?;
    }
    put(
        &store,
        "orders/1",
        json!({ "@metadata": { "@collection": "Orders" } }),
    )
    .await?;
    store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "users/1",
            "Raven".to_owned(),
            0,
        ))
        .await?;

    let essential = store
        .maintenance()
        .send(GetEssentialStatisticsOperation::new())
        .await?;
    assert_eq!(essential.count_of_documents, 4);
    assert_eq!(essential.count_of_indexes, 0);
    assert!(essential.indexes.is_empty());

    let detailed = store
        .maintenance()
        .send(GetDetailedStatisticsOperation::new())
        .await?;
    assert_eq!(detailed.count_of_documents, 4);
    assert_eq!(detailed.count_of_compare_exchange, 1);
    assert_eq!(detailed.count_of_compare_exchange_tombstones, 0);
    assert!(detailed.database_id.is_some());

    let collections = store
        .maintenance()
        .send(GetCollectionStatisticsOperation::new())
        .await?;
    assert_eq!(collections.count_of_documents, 4);
    assert_eq!(collections.collections["Users"], 3);
    assert_eq!(collections.collections["Orders"], 1);

    let detailed_collections = store
        .maintenance()
        .send(GetDetailedCollectionStatisticsOperation::new())
        .await?;
    let users = &detailed_collections.collections["Users"];
    assert_eq!(users.name, "Users");
    assert_eq!(users.count_of_documents, 3);
    assert!(users.size.is_some_and(|s| s.size_in_bytes > 0));
    Ok(())
}

#[derive(Debug, Deserialize)]
struct User {
    name: String,
}

// PatchTest: can patch single document
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn patches_a_document() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "RavenDB").await?;

    let status = store
        .operations()
        .send_patch(PatchOperation::new(
            "users/1",
            PatchRequest::new("this.name = \"Patched\""),
        )?)
        .await?;
    assert_eq!(status, PatchStatus::Patched);
    assert_eq!(load(&store, "users/1").await?.unwrap()["name"], "Patched");

    let typed = store
        .operations()
        .send_patch_for::<User>(PatchOperation::new(
            "users/1",
            PatchRequest::new("this.name = args.name;").with_value("name", "Typed"),
        )?)
        .await?;
    assert_eq!(typed.status, PatchStatus::Patched);
    assert_eq!(typed.document.unwrap().name, "Typed");

    let result = store
        .operations()
        .send(PatchOperation::new(
            "users/1",
            PatchRequest::new("this.age = 30"),
        )?)
        .await?
        .expect("a patch result");
    assert_eq!(result.status, PatchStatus::Patched);
    assert_eq!(result.modified_document.unwrap()["age"], 30);
    assert_eq!(result.collection.as_deref(), Some("Users"));
    assert!(result.change_vector.is_some());
    assert!(result.last_modified.is_some());
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reports_every_patch_status() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let change_vector = put_user(&store, "users/1", "RavenDB").await?;

    // No change: the server answers 304.
    let status = store
        .operations()
        .send_patch(PatchOperation::new(
            "users/1",
            PatchRequest::new("this.name = 'RavenDB'"),
        )?)
        .await?;
    assert_eq!(status, PatchStatus::NotModified);

    let status = store
        .operations()
        .send_patch(PatchOperation::new(
            "users/404",
            PatchRequest::new("this.name = 'x'"),
        )?)
        .await?;
    assert_eq!(status, PatchStatus::DocumentDoesNotExist);
    let missing = store
        .operations()
        .send(PatchOperation::new(
            "users/404",
            PatchRequest::new("this.name = 'x'"),
        )?)
        .await?;
    assert!(missing.is_none());

    let created = store
        .operations()
        .send_patch_for::<User>(
            PatchOperation::new("users/2", PatchRequest::new("this.name = 'x'"))?.patch_if_missing(
                PatchRequest::new(
                    "this.name = 'Created'; this['@metadata'] = { '@collection': 'Users' };",
                ),
            ),
        )
        .await?;
    assert_eq!(created.status, PatchStatus::Created);
    assert_eq!(created.document.unwrap().name, "Created");

    let skipped = store
        .operations()
        .send_patch(
            PatchOperation::new("users/1", PatchRequest::new("this.name = 'Skipped'"))?
                .change_vector("A:1-AAAAAAAAAAAAAAAAAAAAAA")
                .skip_patch_if_change_vector_mismatch(true),
        )
        .await?;
    // The server answers a skipped patch with 304 Not Modified, which C#'s executor (and
    // this one) reports as `NotModified`.
    assert_eq!(skipped, PatchStatus::NotModified);
    assert_eq!(load(&store, "users/1").await?.unwrap()["name"], "RavenDB");

    let mismatch = store
        .operations()
        .send_patch(
            PatchOperation::new("users/1", PatchRequest::new("this.name = 'Conflict'"))?
                .change_vector("A:1-AAAAAAAAAAAAAAAAAAAAAA"),
        )
        .await;
    assert!(
        matches!(mismatch, Err(Error::Concurrency { .. })),
        "{mismatch:?}"
    );

    let matching = store
        .operations()
        .send_patch(
            PatchOperation::new("users/1", PatchRequest::new("this.name = 'Matched'"))?
                .change_vector(change_vector),
        )
        .await?;
    assert_eq!(matching, PatchStatus::Patched);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_debug_information_and_tests_patches() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "RavenDB").await?;

    let result = store
        .operations()
        .send(
            PatchOperation::new(
                "users/1",
                PatchRequest::new("output('changing'); this.name = 'Tested';"),
            )?
            .return_debug_information(true)
            .test(true),
        )
        .await?
        .expect("a patch result");
    assert_eq!(result.status, PatchStatus::Patched);
    assert_eq!(result.original_document.unwrap()["name"], "RavenDB");
    assert_eq!(result.modified_document.unwrap()["name"], "Tested");
    let debug = result.debug.expect("debug output");
    assert!(debug.to_string().contains("changing"), "{debug}");
    // A test patch is not saved.
    assert_eq!(load(&store, "users/1").await?.unwrap()["name"], "RavenDB");
    Ok(())
}

// JsonPatchTests: patchingWithAdd, patchingWithAddToArrayAtIndex,
// patchingWithAddNonExistentDocId, patchingWithEscaping
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn applies_json_patches() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(
        &store,
        "docs/1",
        json!({ "Name": "The Wall", "MyArray": [1, 2, 4], "~": "~", "/": "/" }),
    )
    .await?;

    let result = store
        .operations()
        .send(JsonPatchOperation::new(
            "docs/1",
            JsonPatchDocument::new()
                .add("/Name", "Hibernating Rhinos")?
                .add("/MyArray/2", &3)?
                .add("/~0", "Hibernating Rhinos1")?
                .replace("/~1", "Hibernating Rhinos2")?,
        ))
        .await?
        .expect("a patch result");
    assert_eq!(result.status, PatchStatus::Patched);
    let document = load(&store, "docs/1").await?.unwrap();
    assert_eq!(document["Name"], "Hibernating Rhinos");
    assert_eq!(document["MyArray"], json!([1, 2, 3, 4]));
    assert_eq!(document["~"], "Hibernating Rhinos1");
    assert_eq!(document["/"], "Hibernating Rhinos2");

    let missing = store
        .operations()
        .send(JsonPatchOperation::new(
            "docs/11",
            JsonPatchDocument::new().add("/Name", "Hibernating Rhinos")?,
        ))
        .await;
    let error = missing.expect_err("the document doesn't exist");
    assert!(
        error
            .to_string()
            .contains("Cannot apply json patch because the document docs/11 does not exist"),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_document_details() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(
        &store,
        "users/1",
        json!({ "name": "Jane", "address": { "city": "Hadera" }, "@metadata": { "@collection": "Users" } }),
    )
    .await?;
    let executor = store.request_executor(None)?;

    let mut size = GetDocumentSizeCommand::new("users/1");
    executor.execute(&mut size, None).await?;
    let size = size.into_result().expect("the size");
    assert_eq!(size.doc_id.as_deref(), Some("users/1"));
    assert!(size.actual_size > 0);
    assert!(size.allocated_size >= size.actual_size);
    assert!(size.humane_actual_size.is_some());

    let mut missing = GetDocumentSizeCommand::new("users/404");
    executor.execute(&mut missing, None).await?;
    assert!(missing.into_result().is_none());

    let mut conflicts = GetConflictsCommand::new("users/1");
    executor.execute(&mut conflicts, None).await?;
    let conflicts = conflicts.into_result();
    assert!(conflicts.results.is_empty());

    let mut fields = GetCollectionFieldsCommand::new(Some("Users".into()), None);
    executor.execute(&mut fields, None).await?;
    let fields = fields.into_result().expect("the fields");
    assert!(fields.to_string().contains("name"), "{fields}");

    let mut nested = GetCollectionFieldsCommand::new(Some("Users".into()), Some("address".into()));
    executor.execute(&mut nested, None).await?;
    let nested = nested.into_result().expect("the fields");
    assert!(nested.to_string().contains("city"), "{nested}");

    let mut preview = PreviewCollectionCommand::new(Some("Users".into()));
    executor.execute(&mut preview, None).await?;
    let preview = preview.into_result().expect("the preview");
    assert!(preview.to_string().contains("Jane"), "{preview}");

    let mut all = PreviewCollectionCommand::new(None);
    executor.execute(&mut all, None).await?;
    assert!(all.into_result().is_some());

    let mut next = GetNextServerOperationIdCommand::new();
    executor.execute(&mut next, None).await?;
    let first = next.into_result();
    let mut next = GetNextServerOperationIdCommand::new();
    executor.execute(&mut next, None).await?;
    assert!(next.into_result() > first);
    Ok(())
}
