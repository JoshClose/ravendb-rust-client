//! Ported from the Node.js client's test/Ported/Client/Events.ts and the session-event tests
//! test/Ported/Issues/RavenDB_15492.ts, test/Issues/RavenDB_10566.ts,
//! test/Ported/Issues/RavenDB_9889.ts, test/Ported/Issues/RavenDB_10977.ts,
//! test/Ported/Issues/RavenDB_16537.ts, test/Ported/Issues/RavenDB_17154.ts and
//! test/Ported/Issues/RavenDB_13906.ts, and from the Python client's
//! ravendb/tests/session_tests/test_session_events.py (all MIT). The before-query tests
//! are ported from the Node.js client's test/Ported/MailingList/NoTrackingTest.ts and
//! test/Ported/QueryTest.ts and from the Python file above.
//!
//! Entity event handlers get the entity and its metadata, not the session (they run while
//! the session is busy), so Node tests whose handlers call the session are adapted or
//! skipped. Before-query handlers do get the session, read-only.

use super::common::*;
use futures_util::TryStreamExt;
use ravendb_client::documents::commands::batches::{
    CommandData, CommandType, DeleteCommandData, DeletePrefixedCommandData, PatchCommandData,
};
use ravendb_client::documents::operations::{PatchByQueryOperation, PatchRequest};
use ravendb_client::documents::queries::IndexQuery;
use ravendb_client::documents::session::AdvancedSessionOperations;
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

// --- MailingList/NoTrackingTest.ts ------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct A {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    bs: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct B {
    #[serde(default)]
    id: Option<String>,
}

/// canLoadEntitiesWithNoTracking: a before-query handler turns tracking off for the
/// session's queries, so a changed result isn't a change of the session.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_load_entities_with_no_tracking() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            A {
                id: None,
                bs: vec!["b/1".into()],
            },
            "a/1",
        )?;
        session.store_with_id(B::default(), "b/1")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let _handler = session.advanced().on_before_query(|event| {
            event.query_customization().no_tracking();
        });
        let result = session.query::<A>().include("Bs").await?;
        assert_eq!(result.len(), 1);
        result[0].modify(|a| a.bs.clear());
        // Since no tracking is turned on.
        assert!(!session.advanced().has_changed(&result[0]));
        assert!(!session.advanced().has_changes());
        assert!(!session.advanced().is_loaded("a/1"));
    }
    {
        // Without the handler the same query tracks its result.
        let mut session = store.open_session()?;
        let result = session.query::<A>().include("Bs").await?;
        result[0].modify(|a| a.bs.clear());
        assert!(session.advanced().has_changed(&result[0]));
    }
    store.close().await;
    Ok(())
}

// --- QueryTest.ts ------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Article {
    #[serde(default)]
    id: Option<String>,
    title: String,
    description: String,
    is_deleted: bool,
}

async fn store_articles(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    for (id, is_deleted) in [("articles/1", false), ("articles/2", true)] {
        session.store_with_id(
            Article {
                id: None,
                title: "foo".into(),
                description: "bar".into(),
                is_deleted,
            },
            id,
        )?;
    }
    session.save_changes().await?;
    Ok(())
}

/// query_CreateClausesForQueryDynamicallyWithOnBeforeQueryEvent. Node's handler adds a
/// where clause through the customization's `getQuery()` (C# casts the customization to the
/// query); `DocumentQueryCustomization` has no query builder, so the handler here narrows
/// the query in a `before_query_executed` callback, and waits for the auto index.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_create_clauses_for_query_dynamically_with_on_before_query_event() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_articles(&store).await?;

    let mut session = store.open_session()?;
    let sent = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&sent);
    let _handler = session.advanced().on_before_query(move |event| {
        let seen = Arc::clone(&seen);
        event
            .query_customization()
            .wait_for_non_stale_results(None)
            .before_query_executed(|index_query| {
                index_query.query = format!(
                    "{}) and IsDeleted = true",
                    index_query.query.replacen(" where ", " where (", 1)
                );
            })
            // Callbacks run in the order they were added: this one sees the query as sent.
            .before_query_executed(move |index_query| {
                *seen.lock().unwrap() = Some(index_query.clone());
            });
    });
    let result = session
        .query::<Article>()
        .search("Title", "foo")
        .search("Description", "bar")
        .await?;
    let sent = sent.lock().unwrap().take().expect("the query ran");
    assert_eq!(
        sent.query,
        "from 'Articles' where (search(Title, $p0) or search(Description, $p1)) and IsDeleted = true"
    );
    assert!(sent.wait_for_non_stale_results);
    assert_eq!(result.len(), 1);
    assert!(result[0].read().is_deleted);
    assert_eq!(result[0].id().as_deref(), Some("articles/2"));
    store.close().await;
    Ok(())
}

// --- Python session_tests/test_session_events.py (before query) -------------------------------

/// test_before_query_event_args_session_returns_session: the handler runs once for a query
/// and sees the session that runs it.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_query_event_has_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Carol"]).await?;

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut session = store.open_session()?;
    let log = Arc::clone(&seen);
    let _handler = session.advanced().on_before_query(move |event| {
        let session = event.session();
        log.lock().unwrap().push((
            session.database_name().to_owned(),
            session.store_identifier(),
            session.number_of_requests(),
        ));
    });
    let users = session.query::<Person>().await?;
    assert_eq!(users.len(), 1);

    let expected = format!("{};{}", store.identifier(), db.name());
    assert_eq!(session.advanced().store_identifier(), expected);
    assert_eq!(
        *seen.lock().unwrap(),
        [(db.name().to_owned(), expected, 0)],
        "the handler ran once, before the request"
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

// --- OnBeforeQuery: where it is raised --------------------------------------------------------

/// A store-level handler reaches every session opened afterwards and runs once for each
/// query C# initializes a query operation for: executed, counted, lazy and streamed
/// queries, but not `stream_into` (C#'s `StreamIntoAsync` builds the index query only) and
/// not loads.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_query_runs_for_every_kind_of_query() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Alice", "Bob", "Carol"]).await?;

    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let registration = store.on_before_query(move |event| {
        counter.fetch_add(1, Ordering::SeqCst);
        // Proof that the customization reaches each query: the cache is skipped.
        event.query_customization().no_caching();
    });
    let count = || calls.load(Ordering::SeqCst);
    let mut session = store.open_session()?;

    assert_eq!(session.query::<Person>().await?.len(), 3);
    assert_eq!(count(), 1);
    assert_eq!(session.query::<Person>().count().await?, 3);
    assert_eq!(session.query::<Person>().long_count().await?, 3);
    assert!(session.query::<Person>().any().await?);
    session.query::<Person>().first().await?;
    assert_eq!(count(), 5);
    assert_eq!(session.raw_query::<Person>("from Users").await?.len(), 3);
    assert_eq!(count(), 6);

    // Lazy queries raise it when they are queued, not when they run.
    let lazy = session.query::<Person>().lazily();
    let lazy_count = session.raw_query::<Person>("from Users").count_lazily();
    assert_eq!(count(), 8);
    assert_eq!(lazy.value(&mut session).await?.len(), 3);
    assert_eq!(lazy_count.value(&mut session).await?, 3);
    assert_eq!(count(), 8);

    // Streams of a query, a raw query, RQL and an IndexQuery.
    let streamed: Vec<_> = session
        .query::<Person>()
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 3);
    let streamed: Vec<_> = session
        .raw_query::<Person>("from Users")
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 3);
    assert_eq!(count(), 10);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    let session_level = session.advanced().on_before_query(move |event| {
        let seen = Arc::clone(&seen);
        event
            .query_customization()
            .before_query_executed(move |index_query| {
                seen.lock().unwrap().push(index_query.clone());
            });
    });
    let streamed: Vec<_> = session
        .advanced()
        .stream_raw_query::<Person>("from Users")
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 3);
    let streamed: Vec<_> = session
        .advanced()
        .stream_query::<Person>(IndexQuery::new("from Users"))
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 3);
    assert_eq!(count(), 12);
    // The handlers' customization was applied to the IndexQuery that was streamed.
    {
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(
            sent.iter()
                .all(|q| q.query == "from Users" && q.disable_caching)
        );
    }
    session_level.unregister();

    // StreamIntoAsync doesn't raise it; neither does a load.
    let mut output: Vec<u8> = Vec::new();
    session.query::<Person>().stream_into(&mut output).await?;
    let mut output: Vec<u8> = Vec::new();
    session
        .advanced()
        .stream_into(IndexQuery::new("from Users"), &mut output)
        .await?;
    session.load::<Person>("users/1").await?;
    assert_eq!(count(), 12);

    // An unregistered handler no longer reaches new sessions; this one keeps its copy.
    registration.unregister();
    session.query::<Person>().await?;
    assert_eq!(count(), 13);
    let mut other = store.open_session()?;
    other.query::<Person>().await?;
    assert_eq!(count(), 13);
    store.close().await;
    Ok(())
}

// --- ICommandData.OnBeforeSaveChanges ---------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct ReviewedUser {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    reviewed: bool,
}

/// A custom batch command with an `on_before_save_changes`: a patch that asks for the
/// patched document only when the session has the document loaded.
#[derive(Debug)]
struct MarkReviewed {
    id: String,
    return_document: bool,
    calls: Arc<AtomicUsize>,
}

impl CommandData for MarkReviewed {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn command_type(&self) -> CommandType {
        CommandType::Patch
    }

    fn to_json(
        &self,
        _conventions: &DocumentConventions,
    ) -> ravendb_client::Result<Box<serde_json::value::RawValue>> {
        let json = json!({
            "Id": self.id,
            "ChangeVector": null,
            "Patch": { "Script": "this.Reviewed = true;", "Values": {} },
            "Type": "PATCH",
            "ReturnDocument": self.return_document,
        });
        Ok(serde_json::value::to_raw_value(&json).expect("valid JSON"))
    }

    fn on_before_save_changes(
        &mut self,
        session: &AdvancedSessionOperations,
    ) -> ravendb_client::Result<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.return_document = session.is_loaded(&self.id);
        Ok(())
    }
}

/// The session calls a custom deferred command's `on_before_save_changes` once per
/// `save_changes`, before the batch is written, and the command is sent as it left the
/// call: with `ReturnDocument` the server returns the patched document and the session
/// updates the entity it tracks.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn custom_deferred_commands_get_on_before_save_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Alice", "Bob"]).await?;

    let calls = Arc::new(AtomicUsize::new(0));
    let mut session = store.open_session()?;
    let alice = session
        .load::<ReviewedUser>("users/1")
        .await?
        .expect("exists");
    assert!(!alice.read().reviewed);
    for id in ["users/1", "users/2"] {
        session.advanced().defer(MarkReviewed {
            id: id.to_owned(),
            return_document: false,
            calls: Arc::clone(&calls),
        });
    }
    session.save_changes().await?;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // users/1 was loaded: the command asked for the patched document, and the session
    // updated the tracked entity from it without another request.
    let requests = session.advanced().number_of_requests();
    assert!(alice.read().reviewed);
    assert!(!session.advanced().has_changed(&alice));
    assert_eq!(session.advanced().number_of_requests(), requests);
    // users/2 wasn't: it was patched on the server all the same.
    for id in ["users/1", "users/2"] {
        let document = raw(&store, id).await?.expect("exists");
        assert_eq!(document["Reviewed"], true, "{id}");
    }
    // Nothing is deferred any more, so the next save calls nothing.
    session.save_changes().await?;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    store.close().await;
    Ok(())
}

/// `DeleteCommandData.OnBeforeSaveChanges` raises the before-delete event for a deferred
/// delete (with the id and no entity), and `DeletePrefixedCommandData` inherits it.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deferred_delete_commands_raise_before_delete() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, &["Alice", "Bob", "Carol"]).await?;
    put_raw(
        &store,
        "companies/1",
        "Companies",
        json!({ "Name": "Acme" }),
    )
    .await?;

    let deleted = Arc::new(Mutex::new(Vec::new()));
    let mut session = store.open_session()?;
    let log = Arc::clone(&deleted);
    let _handler = session.advanced().on_before_delete(move |event| {
        log.lock().unwrap().push((
            event.document_id().to_owned(),
            event.entity::<Person>().is_some(),
            event.metadata().is_some(),
        ));
    });
    session
        .advanced()
        .defer(DeleteCommandData::new("companies/1", None));
    session
        .advanced()
        .defer(DeletePrefixedCommandData::new("users/"));
    session.save_changes().await?;

    assert_eq!(
        *deleted.lock().unwrap(),
        [
            ("companies/1".to_owned(), false, false),
            ("users/".to_owned(), false, false)
        ]
    );
    for id in ["companies/1", "users/1", "users/2", "users/3"] {
        assert!(raw(&store, id).await?.is_none(), "{id}");
    }
    store.close().await;
    Ok(())
}
