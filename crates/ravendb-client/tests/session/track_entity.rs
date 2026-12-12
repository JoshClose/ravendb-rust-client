//! Ported from the Node.js client's test/Ported/TrackEntityTest.ts (MIT).
//!
//! Not ported: test/Documents/Session/DocumentsByIdTest.ts (a unit test of the internal
//! `DocumentsById.getTrackedEntities`; its case-insensitive lookup shows through `load`, see
//! scenario s03) and test/Documents/Session/DeletedEntitiesHolderTest.ts (a JavaScript `this`
//! binding bug, no observable session behavior).

use super::common::*;
use ravendb_client::prelude::*;

// Not ported: getTrackedEntities (needs get_tracked_entities and lazy load_starting_with, not
// in the Rust API).

/// Node deletes a `new User()`; a Rust handle always comes from a session, so the untracked
/// handle here comes from another session.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deleting_entity_that_is_not_tracked_should_throw() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut other = store.open_session()?;
    let user = other.store(Person::named("John")).await?;

    let mut session = store.open_session()?;
    let err = session.delete(&user).expect_err("not tracked here");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    assert!(
        err.to_string()
            .contains("is not associated with the session, cannot delete unknown entity instance"),
        "{err}"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn loading_deleted_document_should_return_null() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "John")).await?;
        session
            .store(Person::with_id("users/2", "Jonathan"))
            .await?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session.delete_by_id("users/1")?;
        session.delete_by_id("users/2")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert!(session.load::<Person>("users/1").await?.is_none());
    assert!(session.load::<Person>("users/2").await?.is_none());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn storing_document_with_the_same_id_in_the_same_session_should_throw() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "User1")).await?;
    session.save_changes().await?;

    let err = session
        .store(Person::with_id("users/1", "User2"))
        .await
        .expect_err("not unique");
    assert!(matches!(err, Error::NonUniqueObject { .. }), "{err}");
    assert!(
        err.to_string()
            .contains("Attempted to associate a different object with id 'users/1'"),
        "{err}"
    );
    store.close().await;
    Ok(())
}
