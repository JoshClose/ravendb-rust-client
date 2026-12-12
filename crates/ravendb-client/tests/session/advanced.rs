//! Ported from the Node.js client's test/Ported/Core/Session/Advanced.ts and
//! test/Ported/Session/AdvancedTest.ts (MIT).

use super::common::*;
use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::commands::batches::{DeleteCommandData, PutCommandData};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Node's `Company`, reduced to what the tests read; every field may be missing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

async fn store_john(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "John")).await?;
    session.save_changes().await?;
    Ok(())
}

async fn put_document(
    store: &DocumentStore,
    id: &str,
    document: serde_json::Value,
) -> ravendb_client::Result<()> {
    let mut put = PutDocumentCommand::new(id, None, &document)?;
    store.request_executor(None)?.execute(&mut put, None).await
}

// --- Core/Session/Advanced.ts -----------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_evict() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john(&store).await?;

    let mut session = store.open_session()?;
    assert_eq!(session.advanced().number_of_requests(), 0);
    session.load::<Person>("users/1").await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);

    session.advanced().evict(&user);
    session.load::<Person>("users/1").await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_clear() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john(&store).await?;

    let mut session = store.open_session()?;
    assert_eq!(session.advanced().number_of_requests(), 0);
    session.load::<Person>("users/1").await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    session.load::<Person>("users/1").await?;
    assert_eq!(session.advanced().number_of_requests(), 1);

    session.advanced().clear();
    session.load::<Person>("users/1").await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_is_loaded() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john(&store).await?;

    let mut session = store.open_session()?;
    assert!(!session.advanced().is_loaded("users/1"));
    session.load::<Person>("users/1").await?;
    assert!(session.advanced().is_loaded("users/1"));
    assert!(!session.advanced().is_loaded("users/2"));

    session.advanced().clear();
    assert!(!session.advanced().is_loaded("users/1"));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_document_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (attr_key, attr_val) = ("SetDocumentMetadataTestKey", "SetDocumentMetadataTestValue");
    put_document(
        &store,
        "companies/1",
        json!({ "@metadata": { attr_key: attr_val } }),
    )
    .await?;

    let mut session = store.open_session()?;
    let company = session
        .load::<Company>("companies/1")
        .await?
        .expect("exists");
    let metadata = session.advanced().metadata_for(&company)?;
    assert_eq!(metadata.get_string(attr_key), Some(attr_val));
    store.close().await;
    Ok(())
}

/// Node stores the same instance again before each save; a Rust session tracks the handle,
/// so changing it is enough.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_max_number_of_requests_per_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.advanced().set_max_number_of_requests_per_session(2);

    let company = session.store(Company::default()).await?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 1);

    company.modify(|c| c.name = Some("1".into()));
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);

    company.modify(|c| c.name = Some("2".into()));
    let err = session.save_changes().await.expect_err("over the limit");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    assert!(
        session.advanced().has_changes(),
        "the refused save leaves the change pending"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_etag_for() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_document(&store, "companies/1", json!({})).await?;

    let mut session = store.open_session()?;
    let company = session
        .load::<Company>("companies/1")
        .await?
        .expect("exists");
    let change_vector = session
        .advanced()
        .change_vector_for(&company)?
        .expect("loaded");
    let first_entry = change_vector.split(',').next().expect("an entry");
    let etag = first_entry
        .split(':')
        .nth(1)
        .and_then(|rest| rest.split('-').next())
        .expect("an etag");
    assert_eq!(etag, "1", "{change_vector}");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_defer() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.advanced().defer(PutCommandData::new(
        "company1",
        None,
        &json!({ "Name": "company 1" }),
    )?);
    session.advanced().defer(PutCommandData::new(
        "company2",
        None,
        &json!({ "Name": "company 2" }),
    )?);
    session
        .advanced()
        .defer(DeleteCommandData::new("company1", None));

    session.save_changes().await?;

    assert!(session.load::<Company>("company1").await?.is_none());
    let company2 = session.load::<Company>("company2").await?.expect("exists");
    assert_eq!(company2.read().name.as_deref(), Some("company 2"));
    store.close().await;
    Ok(())
}

// --- Session/AdvancedTest.ts ------------------------------------------------------------------

// Not ported: canAggressivelyCacheFor (needs aggressively_cache_for, not implemented).
// Not ported: canAggressivelyCacheAfterModification (needs aggressively_cache_for, not
// implemented).
