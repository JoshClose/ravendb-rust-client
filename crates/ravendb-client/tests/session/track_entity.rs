//! Ported from the Node.js client's test/Ported/TrackEntityTest.ts (MIT).
//!
//! Not ported: test/Documents/Session/DocumentsByIdTest.ts (a unit test of the internal
//! `DocumentsById.getTrackedEntities`; its case-insensitive lookup shows through `load`, see
//! scenario s03) and test/Documents/Session/DeletedEntitiesHolderTest.ts (a JavaScript `this`
//! binding bug, no observable session behavior).

use super::common::*;
use ravendb_client::documents::session::EntityInfo;
use ravendb_client::prelude::*;
use std::collections::HashMap;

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

/// The entry for `id`, ignoring case: ids known to be missing come back lowercase (the session
/// keeps them so); the tracked ones keep their case.
fn info<'a>(tracked: &'a HashMap<String, EntityInfo>, id: &str) -> &'a EntityInfo {
    tracked
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(id))
        .map(|(_, info)| info)
        .unwrap_or_else(|| panic!("{id} is not tracked: {tracked:?}"))
}

/// Node's `getTrackedEntities`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_tracked_entities() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (user_id, company_id) = {
        let mut session = store.open_session()?;
        let user = session.store(Person::named("Grisha")).await?;
        let company = session
            .store(Company {
                name: "Hibernating Rhinos".to_owned(),
                ..Company::default()
            })
            .await?;
        let user_id = user.id().expect("generated");
        let company_id = company.id().expect("generated");
        let order = session
            .store(User {
                name: "order".to_owned(),
                company_id: Some(company_id.clone()),
                ..User::default()
            })
            .await?;
        let order_id = order.id().expect("generated");

        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 3);
        assert_eq!(tracked[&user_id].id, user_id);
        assert!(!tracked[&user_id].is_deleted);
        assert_eq!(tracked[&company_id].id, company_id);
        assert_eq!(tracked[&order_id].id, order_id);
        session.save_changes().await?;
        (user_id, company_id)
    };
    {
        let mut session = store.open_session()?;
        session.delete_by_id(&user_id)?;
        session.delete_by_id(&company_id)?;
        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 2);
        assert!(info(&tracked, &user_id).is_deleted);
        assert!(info(&tracked, &company_id).is_deleted);
    }
    {
        let mut session = store.open_session()?;
        session.delete_by_id(&user_id)?;
        session.delete_by_id(&company_id)?;
        // The Node test uses the prefix "u"; here the order is a `User` too (users/2-A), so
        // the prefix is the deleted user's id.
        let users = session
            .advanced()
            .lazily()
            .load_starting_with::<Person>(user_id.as_str())
            .lazily()
            .value(&mut session)
            .await?;
        assert!(users.values().all(Option::is_none), "{users:?}");
        assert!(session.load::<Company>(&company_id).await?.is_none());
        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 2);
        assert!(info(&tracked, &user_id).is_deleted);
        assert!(info(&tracked, &company_id).is_deleted);
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>(&user_id).await?.expect("stored");
        session.delete_by_id(&user.id().expect("loaded"))?;
        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 1);
        assert!(info(&tracked, &user_id).id.eq_ignore_ascii_case(&user_id));
    }
    {
        let mut session = store.open_session()?;
        session.load::<Person>(&user_id).await?.expect("stored");
        session.delete_by_id(&user_id.to_uppercase())?;
        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 1);
        let info = tracked.values().next().unwrap();
        assert_eq!(info.id.to_lowercase(), user_id.to_lowercase());
        assert!(info.is_deleted);
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>(&user_id).await?.expect("stored");
        session.delete(&user)?;
        let tracked = session.advanced().tracked_entities();
        assert_eq!(tracked.len(), 1);
        let info = tracked.values().next().unwrap();
        assert_eq!(info.id.to_lowercase(), user_id.to_lowercase());
        assert!(info.is_deleted);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn external_state_is_kept_with_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session
        .advanced()
        .external_state()
        .insert("tenant".to_owned(), Box::new("acme".to_owned()));
    session.store(Person::named("John")).await?;
    session.save_changes().await?;
    let tenant = session.advanced().external_state()["tenant"]
        .downcast_ref::<String>()
        .cloned();
    assert_eq!(tenant.as_deref(), Some("acme"));
    Ok(())
}
