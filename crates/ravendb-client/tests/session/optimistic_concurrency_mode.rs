//! Ported from the Node.js client's test/Documents/Session/OptimisticConcurrencyModeTest.ts
//! (MIT): the `registerForConcurrencyCheck` cases that need a server (RavenDB 7.2). The
//! client-side cases (the mode, its checks, an empty id, no-tracking and cluster-wide
//! sessions, a disabled registration sending nothing) are unit tests in
//! `src/documents/session/document_session.rs` and `session_options.rs`.

use super::common::*;
use ravendb_client::documents::session::OptimisticConcurrencyMode;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct SimpleDoc {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

/// A change vector no document has.
const UNKNOWN_CHANGE_VECTOR: &str = "A:1-aaaaaaaaaaaaaaaaaaaaaa";

fn session_with(
    store: &DocumentStore,
    mode: OptimisticConcurrencyMode,
) -> ravendb_client::Result<DocumentSession> {
    store.open_session_with(SessionOptions::new().optimistic_concurrency_mode(mode))
}

async fn store_docs(store: &DocumentStore, docs: &[(&str, &str)]) -> ravendb_client::Result<()> {
    let mut session = store.open_session()?;
    for (id, name) in docs {
        session.store_with_id(
            SimpleDoc {
                id: None,
                name: (*name).to_owned(),
            },
            *id,
        )?;
    }
    session.save_changes().await
}

async fn rename_in_background(
    store: &DocumentStore,
    id: &str,
    name: &str,
) -> ravendb_client::Result<()> {
    let mut session = store.open_session()?;
    rename(&mut session, id, name).await?;
    session.save_changes().await
}

async fn rename(session: &mut DocumentSession, id: &str, name: &str) -> ravendb_client::Result<()> {
    let doc = session.load::<SimpleDoc>(id).await?.expect("exists");
    doc.modify(|d| d.name = name.to_owned());
    Ok(())
}

async fn assert_name(
    store: &DocumentStore,
    id: &str,
    expected: &str,
) -> ravendb_client::Result<()> {
    let mut session = store.open_session()?;
    let doc = session.load::<SimpleDoc>(id).await?.expect("exists");
    assert_eq!(doc.read().name, expected, "{id}");
    Ok(())
}

async fn assert_concurrency_error(session: &mut DocumentSession, id: &str) {
    match session.save_changes().await {
        Err(Error::Concurrency { message, .. }) => {
            assert!(message.contains(id), "{message}");
        }
        other => panic!("expected a concurrency error on {id}, got {other:?}"),
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn throws_when_the_registered_document_was_modified() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;
    let change_vector = change_vector(&store, "docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;

    // The default mode (None): the registered check is honored in every mode.
    let mut session = store.open_session()?;
    rename(&mut session, "docs/other", "Edited").await?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&change_vector))?;
    assert_concurrency_error(&mut session, "docs/watched").await;

    assert_name(&store, "docs/other", "Other").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn succeeds_when_the_registered_document_is_unchanged() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;
    let change_vector = change_vector(&store, "docs/watched").await?;

    let mut session = store.open_session()?;
    rename(&mut session, "docs/other", "Edited").await?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&change_vector))?;
    session.save_changes().await?;

    assert_name(&store, "docs/other", "Edited").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_empty_change_vector_asserts_that_the_document_does_not_exist() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(&store, &[("docs/other", "Other")]).await?;
    store_docs(&store, &[("docs/watched", "Now exists")]).await?;

    let mut session = store.open_session()?;
    rename(&mut session, "docs/other", "Edited").await?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(""))?;
    assert_concurrency_error(&mut session, "docs/watched").await;

    // emptyChangeVectorSucceedsWhenDocumentStillAbsent
    let mut session = store.open_session()?;
    rename(&mut session, "docs/other", "Edited").await?;
    session
        .advanced()
        .register_for_concurrency_check("docs/missing", Some(""))?;
    session.save_changes().await?;
    assert_name(&store, "docs/other", "Edited").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn no_change_vector_turns_the_check_off_for_the_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;

    let mut session = session_with(&store, OptimisticConcurrencyMode::WritesAndReads)?;
    session.load::<SimpleDoc>("docs/watched").await?;
    rename(&mut session, "docs/other", "Edited").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;

    session
        .advanced()
        .register_for_concurrency_check("docs/watched", None)?;
    session.save_changes().await?;

    assert_name(&store, "docs/other", "Edited").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn is_consumed_by_a_successful_save_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;

    // isConsumedByASuccessfulSaveChanges_afterModify
    let mut session = store.open_session()?;
    let watched = session
        .load::<SimpleDoc>("docs/watched")
        .await?
        .expect("exists");
    let change_vector = session.advanced().change_vector_for(&watched)?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", change_vector.as_deref())?;
    watched.modify(|d| d.name = "Changed".into());
    session.save_changes().await?;

    // Must not check the change vector this session replaced.
    rename(&mut session, "docs/other", "Edited").await?;
    session.save_changes().await?;
    assert_name(&store, "docs/watched", "Changed").await?;
    assert_name(&store, "docs/other", "Edited").await?;

    // isConsumedByASuccessfulSaveChanges_afterDelete
    let mut session = store.open_session()?;
    let watched = session
        .load::<SimpleDoc>("docs/watched")
        .await?
        .expect("exists");
    let change_vector = session.advanced().change_vector_for(&watched)?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", change_vector.as_deref())?;
    session.delete(&watched)?;
    session.save_changes().await?;

    // Must not check the old change vector against this session's own tombstone.
    rename(&mut session, "docs/other", "Edited again").await?;
    session.save_changes().await?;
    assert_name(&store, "docs/other", "Edited again").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn is_kept_when_save_changes_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;
    let stale = change_vector(&store, "docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;

    let mut session = store.open_session()?;
    rename(&mut session, "docs/other", "Edited").await?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&stale))?;
    assert_concurrency_error(&mut session, "docs/watched").await;
    assert_concurrency_error(&mut session, "docs/watched").await;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_registration_is_not_overwritten_by_a_later_load() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;
    let stale = change_vector(&store, "docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;

    // explicitChangeVector_isNotOverwrittenByALaterLoad
    let mut session = session_with(&store, OptimisticConcurrencyMode::WritesAndReads)?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&stale))?;
    session.load::<SimpleDoc>("docs/watched").await?;
    rename(&mut session, "docs/other", "Edited").await?;
    assert_concurrency_error(&mut session, "docs/watched").await;

    // disabledCheck_survivesALaterLoad
    let mut session = session_with(&store, OptimisticConcurrencyMode::WritesAndReads)?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", None)?;
    session.load::<SimpleDoc>("docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed again").await?;
    rename(&mut session, "docs/other", "Edited").await?;
    session.save_changes().await?;
    assert_name(&store, "docs/other", "Edited").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn is_honored_when_the_document_is_also_written_with_its_own_check() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(&store, &[("docs/watched", "Original")]).await?;
    let stale = change_vector(&store, "docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;

    let mut session = session_with(&store, OptimisticConcurrencyMode::Writes)?;
    let watched = session
        .load::<SimpleDoc>("docs/watched")
        .await?
        .expect("exists");
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&stale))?;
    watched.modify(|d| d.name = "Edited".into());

    // The put carries the current change vector and would pass: only the registration fails.
    assert_concurrency_error(&mut session, "docs/watched").await;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn updates_the_session_state_of_documents_written_in_the_same_batch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(&store, &[("docs/watched", "Original")]).await?;
    let change_vector = change_vector(&store, "docs/watched").await?;

    let mut session = store.open_session()?;
    let created = session.store_with_id(
        SimpleDoc {
            id: None,
            name: "Created".into(),
        },
        "docs/created",
    )?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&change_vector))?;
    session.save_changes().await?;

    assert!(session.advanced().change_vector_for(&created)?.is_some());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_last_registration_for_an_id_wins_and_clear_drops_them() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(
        &store,
        &[("docs/watched", "Original"), ("docs/other", "Other")],
    )
    .await?;

    // lastRegistrationForAnIdWins
    let mut session = store.open_session()?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(UNKNOWN_CHANGE_VECTOR))?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", None)?;
    rename(&mut session, "docs/other", "Edited").await?;
    session.save_changes().await?;
    assert_name(&store, "docs/other", "Edited").await?;

    // isClearedByAdvancedClear
    let stale = change_vector(&store, "docs/watched").await?;
    rename_in_background(&store, "docs/watched", "Changed").await?;
    let mut session = store.open_session()?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&stale))?;
    session.advanced().clear();
    rename(&mut session, "docs/other", "Edited again").await?;
    session.save_changes().await?;
    assert_name(&store, "docs/other", "Edited again").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_registration_on_its_own_sends_exactly_one_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_docs(&store, &[("docs/watched", "Original")]).await?;
    let change_vector = change_vector(&store, "docs/watched").await?;

    let mut session = store.open_session()?;
    session
        .advanced()
        .register_for_concurrency_check("docs/watched", Some(&change_vector))?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}
