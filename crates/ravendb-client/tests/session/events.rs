//! Ported from the Node.js client's test/Ported/Client/Events.ts and the session-event tests
//! test/Ported/Issues/RavenDB_15492.ts, test/Issues/RavenDB_10566.ts,
//! test/Ported/Issues/RavenDB_9889.ts, test/Ported/Issues/RavenDB_10977.ts,
//! test/Ported/Issues/RavenDB_16537.ts, test/Ported/Issues/RavenDB_17154.ts and
//! test/Ported/Issues/RavenDB_13906.ts, and from the Python client's
//! ravendb/tests/session_tests/test_session_events.py (all MIT).
//!
//! Event handlers get the entity and its metadata, not the session (they run while the
//! session is busy), so Node tests whose handlers call the session are adapted or skipped.

use super::common::*;
use ravendb_client::documents::commands::batches::PatchCommandData;
use ravendb_client::documents::operations::{PatchByQueryOperation, PatchRequest};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Item {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    before: bool,
    #[serde(default)]
    after: bool,
}

async fn store_users(store: &DocumentStore, names: &[&str]) -> TestResult {
    let mut session = store.open_session()?;
    for (i, name) in names.iter().enumerate() {
        session
            .store(Person::with_id(&format!("users/{}", i + 1), name))
            .await?;
    }
    session.save_changes().await?;
    Ok(())
}

// --- Client/Events.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_store_listener() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let _store_handler = store.on_before_store(|event| {
        if let Some(user) = event.entity_mut::<Person>() {
            user.count = 1000;
        }
        event.metadata_mut().insert("Nice".into(), json!("true"));
    });
    {
        let mut session = store.open_session()?;
        session
            .store(Person {
                count: 1,
                ..Person::with_id("users/1", "Toli")
            })
            .await?;
        let _session_handler = session.advanced().on_before_store(|event| {
            if let Some(user) = event.entity_mut::<Person>() {
                user.last_name = Some("ravendb".into());
            }
        });
        assert_eq!(session.advanced().what_changed()?.len(), 1);
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("exists");
        assert_eq!(user.read().count, 1000);
        assert_eq!(user.read().last_name.as_deref(), Some("ravendb"));
        assert_eq!(
            session.advanced().metadata_for(&user)?.get_string("Nice"),
            Some("true")
        );
        user.modify(|u| u.age = 3);
        session.save_changes().await?;
    }
    store.close().await;
    Ok(())
}

/// The handler changes another tracked entity, which the same `save_changes` then writes.
/// Node's handler sets `user1.name` on every call; here it changes users/1 through its handle,
/// except when the event is for users/1 itself: the session holds that entity's lock while
/// the handler runs, so it goes through the event instead.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_store_session_listener_with_change_inside() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Foo"]).await?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/2", "Bar")).await?;
        let user1 = session.load::<Person>("users/1").await?.expect("exists");

        let _handler = session.advanced().on_before_store(move |event| {
            if event.document_id() == "users/1" {
                if let Some(user) = event.entity_mut::<Person>() {
                    user.name = Some("Grisha".into());
                }
            } else {
                user1.modify(|u| u.name = Some("Grisha".into()));
            }
        });
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user1 = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user1.read().name.as_deref(), Some("Grisha"));
    let user2 = session.load::<Person>("users/2").await?.expect("exists");
    assert_eq!(user2.read().name.as_deref(), Some("Bar"));
    store.close().await;
    Ok(())
}

// Not ported: before delete session listener with delete inside (the handler deletes through
// the session; handlers don't get the session in this client).

// --- Python session_tests/test_session_events.py ----------------------------------------------

// Not ported: test_before_delete_handler_can_cascade_delete_via_args_session,
// test_before_store_event_args_session_property_works (handlers don't get the session),
// test_before_query_event_args_session_returns_session (needs queries).

/// What a before-delete handler saw: the id, the entity's name, whether it had metadata.
type DeleteEvent = (String, Option<String>, bool);

/// test_before_delete_event_args_session_returns_session: the handler runs once; the event
/// carries the entity and its metadata instead of the session.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_delete_event_has_the_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Alice"]).await?;
    let seen: Arc<Mutex<Vec<DeleteEvent>>> = Arc::default();

    let mut session = store.open_session()?;
    let captured = Arc::clone(&seen);
    let _handler = session.advanced().on_before_delete(move |event| {
        captured.lock().expect("lock").push((
            event.document_id().to_owned(),
            event.entity::<Person>().and_then(|u| u.name.clone()),
            event.metadata().is_some(),
        ));
    });
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.delete(&user)?;
    session.save_changes().await?;

    let seen = seen.lock().expect("lock").clone();
    assert_eq!(
        seen,
        [("users/1".to_owned(), Some("Alice".to_owned()), true)]
    );
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_15492.ts ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn will_call_on_before_delete_when_calling_delete_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let called = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&called);
    let _handler = session.advanced().on_before_delete(move |event| {
        flag.store(event.document_id() == "users/1", Ordering::SeqCst);
    });

    session.delete_by_id("users/1")?;
    session.save_changes().await?;
    assert!(called.load(Ordering::SeqCst));
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_10566.ts ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_save_changes_metadata_should_be_available() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name: Arc<Mutex<Option<Value>>> = Arc::default();
    let captured = Arc::clone(&name);
    let _handler = store.on_after_save_changes(move |event| {
        *captured.lock().expect("lock") = event.metadata().get("Name").cloned();
    });

    let mut session = store.open_session()?;
    let user = session.store_with_id(Person::named("Oren"), "users/oren")?;
    session
        .advanced()
        .metadata_for(&user)?
        .insert("Name".into(), json!("FooBar"));
    session.save_changes().await?;

    assert_eq!(*name.lock().expect("lock"), Some(json!("FooBar")));
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_9889.ts -------------------------------------------------------------------

/// Node's handlers set `before` and `after` on the entity. Here the before-conversion event
/// sees the entity read-only, so the test checks it ran; the after-conversion event changes
/// the JSON, as Node's does.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_to_document_conversion_events() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let before_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&before_calls);
    let _before = store.on_before_conversion_to_document(move |event| {
        if event.entity::<Item>().is_some() {
            assert_eq!(event.id(), "items/1");
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let _after = store.on_after_conversion_to_document(|event| {
        if event.entity::<Item>().is_some() {
            event.document_mut()["After"] = json!(true);
        }
    });
    {
        let mut session = store.open_session()?;
        session.store_with_id(Item::default(), "items/1")?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);

        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    assert!(before_calls.load(Ordering::SeqCst) > 0);

    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    assert!(item.read().after);
    assert_eq!(
        raw(&store, "items/1").await?.expect("stored")["After"],
        true
    );
    store.close().await;
    Ok(())
}

// Not ported: the query and projection parts of canUseToEntityConversionEvents (need queries).

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_to_entity_conversion_events() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let _before = store.on_before_conversion_to_entity(|event| {
        event.document_mut()["Before"] = json!(true);
    });
    let _after = store.on_after_conversion_to_entity(|event| {
        if let Some(item) = event.entity_mut::<Item>() {
            item.after = true;
        }
    });
    {
        let mut session = store.open_session()?;
        session.store_with_id(Item::default(), "items/1")?;
        session.store_with_id(Item::default(), "items/2")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    assert!(item.read().before);
    assert!(item.read().after);
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_10977.ts ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn on_session_created_event_works() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let _handler = store.on_session_created(|event| {
        event
            .session()
            .advanced()
            .set_max_number_of_requests_per_session(999);
    });
    let mut session = store.open_session()?;
    assert_eq!(session.advanced().max_number_of_requests_per_session(), 999);
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_16537.ts ------------------------------------------------------------------

/// Node registers the first handler on the session; this client has the disposing event on
/// the store only, so the test checks that sessions dropped before the store-level handler
/// was registered don't count.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_on_session_disposing_event() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let counter = Arc::new(AtomicUsize::new(0));
    drop(store.open_session()?);
    assert_eq!(counter.load(Ordering::SeqCst), 0);

    let count = Arc::clone(&counter);
    let _handler = store.on_session_disposing(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    drop(store.open_session()?);
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_17154.ts ------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Entity {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

/// Node's handlers also read the entity's metadata through the session; handlers here don't
/// get the session, so the test counts the store-level and session-level calls.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invoke_on_after_conversion_to_entity_after_tracking_entity_in_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let listener_one = Arc::new(AtomicUsize::new(0));
    let listener_two = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&listener_one);
    let _store_handler = store.on_after_conversion_to_entity(move |event| {
        if event.entity::<Entity>().is_some() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    {
        let mut session = store.open_session()?;
        session
            .store(Entity {
                id: Some("bob".into()),
                name: "bob".into(),
            })
            .await?;
        session.save_changes().await?;
    }
    for _ in 0..2 {
        let mut session = store.open_session()?;
        let count = Arc::clone(&listener_two);
        let _session_handler = session
            .advanced()
            .on_after_conversion_to_entity(move |event| {
                if event.entity::<Entity>().is_some() {
                    count.fetch_add(1, Ordering::SeqCst);
                }
            });
        let entity = session.load::<Entity>("bob").await?.expect("exists");
        assert_eq!(entity.read().id.as_deref(), Some("bob"));
    }
    assert_eq!(listener_one.load(Ordering::SeqCst), 2);
    assert_eq!(listener_two.load(Ordering::SeqCst), 2);
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_13906.ts ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum Status {
    #[default]
    None,
    Good,
    Bad,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct StatusUser {
    #[serde(default)]
    id: Option<String>,
    name: String,
    status: Status,
}

/// Node patches with `session.advanced.patch`; the deferred `PatchCommandData` here is what
/// that helper sends.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn on_after_save_changes_on_patch_should_work() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = {
        let mut session = store.open_session()?;
        let entity = session
            .store(StatusUser {
                id: None,
                name: "Egor".into(),
                status: Status::Bad,
            })
            .await?;
        session.save_changes().await?;
        session.advanced().get_document_id(&entity).expect("saved")
    };
    let condition = Arc::new(AtomicBool::new(false));
    {
        let mut session = store.open_session()?;
        let flag = Arc::clone(&condition);
        let _handler = session
            .advanced()
            .on_after_save_changes(move |_| flag.store(true, Ordering::SeqCst));
        let user = session.load::<StatusUser>(&id).await?.expect("exists");
        session.advanced().defer(PatchCommandData::new(
            &id,
            None,
            PatchRequest::new("this.Status = args.val").with_value("val", "Good"),
        ));
        session.save_changes().await?;

        assert!(condition.load(Ordering::SeqCst));
        assert_eq!(user.read().status, Status::Good);
        let again = session.load::<StatusUser>(&id).await?.expect("exists");
        assert_eq!(again.read().status, Status::Good);
    }
    condition.store(false, Ordering::SeqCst);
    {
        let mut session = store.open_session()?;
        let flag = Arc::clone(&condition);
        let _handler = session
            .advanced()
            .on_after_save_changes(move |_| flag.store(true, Ordering::SeqCst));
        store
            .operations()
            .start(PatchByQueryOperation::new(
                "from Users update { this.Name = this.Name + '_J'; }",
            ))
            .await?
            .wait_for_completion()
            .await?;
        session.save_changes().await?;

        assert!(!condition.load(Ordering::SeqCst));
        let user = session.load::<StatusUser>(&id).await?.expect("exists");
        assert_eq!(user.read().name, "Egor_J");
    }
    store.close().await;
    Ok(())
}
