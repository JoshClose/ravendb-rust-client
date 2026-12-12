//! Ported from the Node.js client's test/Ported/CrudTest.ts, test/Ported/Core/Session/Crud.ts,
//! test/Ported/StoreTest.ts and test/Ported/DeleteTest.ts (MIT).

use super::common::*;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Family {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    names: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Poc {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    obj: Option<Value>,
}

// --- CrudTest.ts ------------------------------------------------------------------------------

// Not ported: saves entities using lowercase (needs queries; the casing is Node's).

async fn crud_operations(use_compression: bool) -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.use_http_compression(use_compression)
            .use_http_decompression(use_compression)
    })?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "user1")).await?;
    let user2 = session
        .store(Person {
            age: 1,
            ..Person::with_id("users/2", "user2")
        })
        .await?;
    let user3 = session
        .store(Person {
            age: 1,
            ..Person::with_id("users/3", "user3")
        })
        .await?;
    session.store(Person::with_id("users/4", "user4")).await?;

    session.delete(&user2)?;
    user3.modify(|u| u.age = 3);
    session.save_changes().await?;

    assert!(session.load::<Person>("users/2").await?.is_none());
    let temp = session.load::<Person>("users/3").await?.expect("exists");
    assert_eq!(temp.read().age, 3);
    let user1 = session.load::<Person>("users/1").await?.expect("exists");
    let user4 = session.load::<Person>("users/4").await?.expect("exists");

    session.delete(&user4)?;
    user1.modify(|u| u.age = 10);
    session.save_changes().await?;

    assert!(session.load::<Person>("users/4").await?.is_none());
    let temp = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(temp.read().age, 10);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_operations_with_compression() -> TestResult {
    crud_operations(true).await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_operations_without_compression() -> TestResult {
    crud_operations(false).await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_operations_with_what_changed() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "user1")).await?;
    let user2 = session
        .store(Person {
            age: 1,
            ..Person::with_id("users/2", "user2")
        })
        .await?;
    let user3 = session
        .store(Person {
            age: 1,
            ..Person::with_id("users/3", "user3")
        })
        .await?;
    session.store(Person::with_id("users/4", "user4")).await?;

    session.delete(&user2)?;
    user3.modify(|u| u.age = 3);
    assert_eq!(session.advanced().what_changed()?.len(), 4);
    session.save_changes().await?;

    assert!(session.load::<Person>("users/2").await?.is_none());
    let temp = session.load::<Person>("users/3").await?.expect("exists");
    assert_eq!(temp.read().age, 3);
    let user1 = session.load::<Person>("users/1").await?.expect("exists");
    let user4 = session.load::<Person>("users/4").await?.expect("exists");

    session.delete(&user4)?;
    user1.modify(|u| u.age = 10);
    assert_eq!(session.advanced().what_changed()?.len(), 2);
    session.save_changes().await?;

    assert!(session.load::<Person>("users/4").await?.is_none());
    let temp = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(temp.read().age, 10);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_operations_with_array_in_object_2() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let names = || vec!["Hibernating Rhinos".to_owned(), "RavenDB".to_owned()];
    session.store_with_id(
        Family {
            id: None,
            names: names(),
        },
        "family/1",
    )?;
    session.save_changes().await?;

    let family = session.load::<Family>("family/1").await?.expect("exists");
    family.modify(|f| f.names = names());
    assert_eq!(session.advanced().what_changed()?.len(), 0);
    family.modify(|f| f.names = vec!["RavenDB".into(), "Hibernating Rhinos".into()]);
    assert_eq!(session.advanced().what_changed()?.len(), 1);
    session.save_changes().await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_operations_with_null() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store_with_id(Person::default(), "users/1")?;
    session.save_changes().await?;

    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(session.advanced().what_changed()?.len(), 0);
    user.modify(|u| u.age = 3);
    assert_eq!(session.advanced().what_changed()?.len(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_can_update_property_to_null() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "user1")).await?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("exists");
        user.modify(|u| u.name = None);
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user.read().name, None);
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["Name"],
        Value::Null
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn crud_can_update_property_from_null_to_object() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Poc {
                id: None,
                name: "aviv".into(),
                obj: None,
            },
            "pocs/1",
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let poc = session.load::<Poc>("pocs/1").await?.expect("exists");
        assert_eq!(poc.read().obj, None);
        poc.modify(|p| p.obj = Some(json!({ "a": 1, "b": "2" })));
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let poc = session.load::<Poc>("pocs/1").await?.expect("exists");
    assert_eq!(poc.read().obj, Some(json!({ "a": 1, "b": "2" })));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_when_document_not_found_should_track() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (missing1, missing2) = ("notExistId1", "notExistId2");
    let user_id = {
        let mut session = store.open_session()?;
        let user = session.store(Person::default()).await?;
        session.save_changes().await?;
        user.id().expect("a HiLo id")
    };
    {
        let mut session = store.open_session()?;
        session.load::<Person>(missing1).await?;
        assert!(session.advanced().is_loaded(missing1));
        session.load::<Person>(missing1).await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    {
        let mut session = store.open_session()?;
        session
            .load_many::<Person, _, _>([missing1, missing2])
            .await?;
        assert!(session.advanced().is_loaded(missing1));
        assert!(session.advanced().is_loaded(missing2));
        session
            .load_many::<Person, _, _>([missing1, missing2])
            .await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    {
        let mut session = store.open_session()?;
        session
            .load_many::<Person, _, _>([user_id.as_str(), missing1])
            .await?;
        assert!(session.advanced().is_loaded(&user_id));
        assert!(session.advanced().is_loaded(missing1));
        session.load::<Person>(missing1).await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    store.close().await;
    Ok(())
}

// --- Core/Session/Crud.ts ---------------------------------------------------------------------

/// Node's `findCollectionNameForObjectLiteral` and `findJsTypeName` are
/// `find_collection_name_for_dynamic` and `find_rust_type_name`; dynamic documents are
/// `serde_json::Value`, and the type goes to `Raven-Rust-Type`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_dynamic_when_provide_delegate_for_dynamic_collection_and_type_should_use_it()
-> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.find_collection_name_for_dynamic(|_| Some("CustomCollection".to_owned()))
            .find_rust_type_name(|_| Some("CustomType".to_owned()))
    })?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(json!({ "heading": "Hello, world ⭐️" }), "o/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let d = session.load::<Value>("o/1").await?.expect("exists");
    assert_eq!(d.read()["heading"], "Hello, world ⭐️");
    let metadata = session.advanced().metadata_for(&d)?;
    assert_eq!(metadata.get_string("@collection"), Some("CustomCollection"));
    assert_eq!(metadata.get_string("Raven-Rust-Type"), Some("CustomType"));
    store.close().await;
    Ok(())
}

// --- StoreTest.ts -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn refresh_test() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let user = session.store(Person::with_id("users/1", "RavenDB")).await?;
    session.save_changes().await?;
    {
        let mut inner = store.open_session()?;
        let inner_user = inner.load::<Person>("users/1").await?.expect("exists");
        inner_user.modify(|u| u.name = Some("RavenDB 4.0".into()));
        inner.save_changes().await?;
    }
    session.advanced().refresh(&user).await?;
    assert_eq!(user.read().name.as_deref(), Some("RavenDB 4.0"));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "RavenDB")).await?;
    session.save_changes().await?;

    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user.read().name.as_deref(), Some("RavenDB"));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn store_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "RavenDB")).await?;
    session
        .store(Person::with_id("users/2", "Hibernating Rhinos"))
        .await?;
    session.save_changes().await?;

    let users = session
        .load_many::<Person, _, _>(["users/1", "users/2"])
        .await?;
    assert_eq!(users.len(), 2);
    assert!(users.values().all(Option::is_some));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn notify_after_store() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let store_level: Arc<Mutex<Option<Map<String, Value>>>> = Arc::default();
    let session_level: Arc<Mutex<Option<Map<String, Value>>>> = Arc::default();

    let captured = Arc::clone(&store_level);
    let _store_handler = store.on_after_save_changes(move |event| {
        *captured.lock().expect("lock") = Some(event.metadata().clone());
    });
    {
        let mut session = store.open_session()?;
        let captured = Arc::clone(&session_level);
        let _session_handler = session.advanced().on_after_save_changes(move |event| {
            *captured.lock().expect("lock") = Some(event.metadata().clone());
        });

        let user1 = session.store(Person::with_id("users/1", "RavenDB")).await?;
        session.save_changes().await?;

        assert!(session.advanced().is_loaded("users/1"));
        assert!(session.advanced().change_vector_for(&user1)?.is_some());
        assert!(session.advanced().last_modified_for(&user1)?.is_some());
    }

    let store_level = store_level.lock().expect("lock").clone();
    let session_level = session_level.lock().expect("lock").clone();
    assert!(store_level.is_some());
    assert_eq!(store_level, session_level);

    let metadata = session_level.expect("the session handler ran");
    assert!(!metadata.is_empty());
    for (key, value) in &metadata {
        assert!(!key.is_empty());
        assert!(
            !value.is_null() && value.as_str() != Some(""),
            "{key}: {value}"
        );
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn refresh_stored_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut outer = store.open_session()?;
    let user = outer.store(Person::with_id("users/1", "RavenDB")).await?;
    outer.save_changes().await?;

    let change_vector = outer.advanced().change_vector_for(&user)?.expect("saved");
    let last_modified = outer.advanced().last_modified_for(&user)?.expect("saved");
    {
        let mut inner = store.open_session()?;
        let loaded = inner.load::<Person>("users/1").await?.expect("exists");
        loaded.modify(|u| u.age = 10);
        inner.save_changes().await?;
    }

    outer.advanced().refresh(&user).await?;

    let refreshed_change_vector = outer.advanced().change_vector_for(&user)?.expect("saved");
    let refreshed_last_modified = outer.advanced().last_modified_for(&user)?.expect("saved");
    assert_ne!(refreshed_change_vector, change_vector);
    assert_ne!(refreshed_last_modified, last_modified);
    assert_eq!(user.read().age, 10);
    assert_eq!(
        outer
            .advanced()
            .metadata_for(&user)?
            .get_string("@change-vector"),
        Some(refreshed_change_vector.as_str())
    );
    store.close().await;
    Ok(())
}

// --- DeleteTest.ts ----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_document_by_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "RavenDB")).await?;
    session.save_changes().await?;

    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.delete(&user)?;
    session.save_changes().await?;

    assert!(session.load::<Person>("users/1").await?.is_none());
    assert!(raw(&store, "users/1").await?.is_none());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_document_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "RavenDB")).await?;
    session.save_changes().await?;

    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user.read().id.as_deref(), Some("users/1"));
    session.delete_by_id("users/1")?;
    session.save_changes().await?;

    assert!(session.load::<Person>("users/1").await?.is_none());
    assert!(raw(&store, "users/1").await?.is_none());
    store.close().await;
    Ok(())
}
