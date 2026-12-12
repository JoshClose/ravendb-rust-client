//! Ported from the Node.js client's test/Ported/LoadTest.ts, test/Ported/ExistsTest.ts,
//! test/Ported/ConditionalLoadTest.ts and test/Ported/Includes.ts (MIT).

use super::common::*;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct GeekPerson {
    #[serde(default)]
    id: Option<String>,
    name: String,
    favorite_primes: Vec<i64>,
    favorite_very_large_primes: Vec<i64>,
}

/// Stores users/1 (RavenDB) and users/2 (Hibernating Rhinos).
async fn store_two_users(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "RavenDB")).await?;
    session
        .store(Person::with_id("users/2", "Hibernating Rhinos"))
        .await?;
    session.save_changes().await?;
    Ok(())
}

// --- LoadTest.ts ------------------------------------------------------------------------------

/// Node spies on the HTTP cache; here the cache is looked at directly: the first load stores
/// the response under the load's URL, and a load in a later session uses that entry (it sends
/// the cached change vector and is answered from the cache) rather than adding another.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_can_use_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "RavenDB")).await?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        assert!(session.load::<Person>("users/1").await?.is_some());
    }
    assert!(is_cached(&store, "users/1")?, "the load response is cached");
    let items = store.request_executor(None)?.cache().number_of_items();
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("exists");
        assert_eq!(user.read().name.as_deref(), Some("RavenDB"));
    }
    assert!(is_cached(&store, "users/1")?);
    assert_eq!(
        store.request_executor(None)?.cache().number_of_items(),
        items,
        "no new cache entry"
    );
    store.close().await;
    Ok(())
}

/// Also "load(null) returns null": Rust has no null id; blank ids load nothing, without a
/// request.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_document_and_expect_null_user() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users(&store).await?;
    let mut session = store.open_session()?;
    assert!(session.load::<Person>("").await?.is_none());
    assert!(session.load::<Person>(" ").await?.is_none());
    assert_eq!(session.advanced().number_of_requests(), 0);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_load_document_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "RavenDB")).await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user.read().name.as_deref(), Some("RavenDB"));
    assert_eq!(user.read().id.as_deref(), Some("users/1"));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn loads_multiple_documents_by_ids() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users(&store).await?;
    let mut session = store.open_session()?;
    let users = session
        .load_many::<Person, _, _>(["users/1", "users/2"])
        .await?;
    assert_eq!(users.len(), 2);
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

/// Node passes `null` ids; blank ids are dropped the same way.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn for_multiple_ids_with_null_returns_docs_only_for_non_nulls() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users(&store).await?;
    let mut session = store.open_session()?;
    let users = session
        .load_many::<Person, _, _>(["users/1", "", "users/2", " "])
        .await?;
    assert_eq!(users.len(), 2);
    assert!(users["users/1"].is_some());
    assert!(users["users/2"].is_some());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_document_with_number_arrays() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            GeekPerson {
                id: None,
                name: "Bebop".into(),
                favorite_primes: vec![13, 43, 443, 997],
                favorite_very_large_primes: vec![5_000_000_029, 5_000_000_039],
            },
            "geeks/1",
        )?;
        session.store_with_id(
            GeekPerson {
                id: None,
                name: "Rocksteady".into(),
                favorite_primes: vec![2, 3, 5, 7],
                favorite_very_large_primes: vec![999_999_999_989],
            },
            "geeks/2",
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let geek1 = session
        .load::<GeekPerson>("geeks/1")
        .await?
        .expect("exists");
    let geek2 = session
        .load::<GeekPerson>("geeks/2")
        .await?
        .expect("exists");
    assert_eq!(geek1.read().favorite_primes[1], 43);
    assert_eq!(geek1.read().favorite_very_large_primes[1], 5_000_000_039);
    assert_eq!(geek2.read().favorite_primes[3], 7);
    assert_eq!(geek2.read().favorite_very_large_primes[0], 999_999_999_989);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_load_many_ids_as_post() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    // Together the ids are longer than 1024 characters, so they are sent in a POST body.
    let ids: Vec<String> = (0..200).map(|i| format!("users/{i}")).collect();
    {
        let mut session = store.open_session()?;
        for (i, id) in ids.iter().enumerate() {
            session.store_with_id(Person::named(&format!("Person {i}")), id)?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let users = session
        .load_many::<Person, _, _>(ids.iter().cloned())
        .await?;
    assert_eq!(users.len(), 200);
    let user77 = users["users/77"].as_ref().expect("users/77");
    assert_eq!(user77.read().id.as_deref(), Some("users/77"));
    assert_eq!(user77.read().name.as_deref(), Some("Person 77"));
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_load_starts_with() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for id in ["Aaa", "Abc", "Afa", "Ala", "Baa"] {
            session.store_with_id(Person::default(), id)?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let ids = |users: &[Doc<Person>]| users.iter().filter_map(Doc::id).collect::<Vec<_>>();

    let users = session.advanced().load_starting_with::<Person>("A").await?;
    assert_eq!(ids(&users), ["Aaa", "Abc", "Afa", "Ala"]);

    let users = session
        .advanced()
        .load_starting_with::<Person>("A")
        .start(1)
        .page_size(2)
        .await?;
    assert_eq!(ids(&users), ["Abc", "Afa"]);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_starting_with() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::default(), "users/1")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let docs = session
            .advanced()
            .load_starting_with::<Person>("users/")
            .await?;
        assert_eq!(docs.len(), 1);
    }
    {
        let mut session = store.open_session()?;
        for _ in 0..5 {
            session.store_with_id(Person::default(), "users/")?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let docs = session
        .advanced()
        .load_starting_with::<Person>("users/")
        .await?;
    assert_eq!(docs.len(), 6);
    store.close().await;
    Ok(())
}

// --- ExistsTest.ts ----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_tell_if_doc_exists() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "Idan")).await?;
        session.store(Person::with_id("users/2", "Shalom")).await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert!(session.advanced().exists("users/1").await?);
    assert!(!session.advanced().exists("users/10").await?);

    session.load::<Person>("users/2").await?;
    assert!(session.advanced().exists("users/2").await?);
    store.close().await;
    Ok(())
}

// --- ConditionalLoadTest.ts -------------------------------------------------------------------

/// Stores users/1 (RavenDB), renames it to "RavenDB 5.1" in another session and returns the
/// change vectors before and after the rename.
async fn store_and_rename(
    store: &DocumentStore,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "RavenDB")).await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    let before = session
        .advanced()
        .change_vector_for(&user)?
        .expect("loaded");
    assert_eq!(user.read().name.as_deref(), Some("RavenDB"));
    user.modify(|u| u.name = Some("RavenDB 5.1".into()));
    session.save_changes().await?;
    let after = session.advanced().change_vector_for(&user)?.expect("saved");
    Ok((before, after))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conditional_load_can_get_document_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (cv, _) = store_and_rename(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .advanced()
        .conditional_load::<Person>("users/1", &cv)
        .await?;
    let user = result.entity.expect("the document changed");
    assert_eq!(user.read().name.as_deref(), Some("RavenDB 5.1"));
    let new_cv = result.change_vector.expect("a change vector");
    assert_ne!(new_cv, cv);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conditional_load_get_not_modified_document_by_id_should_return_null() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (_, cv) = store_and_rename(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .advanced()
        .conditional_load::<Person>("users/1", &cv)
        .await?;
    assert!(result.entity.is_none());
    assert_eq!(result.change_vector.as_deref(), Some(cv.as_str()));
    store.close().await;
    Ok(())
}

/// Node expects an argument error for a `null` change vector; C#
/// (`AsyncDocumentSession.ConditionalLoad.cs`) and this client fail with an invalid-operation
/// error for an empty one.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conditional_load_non_exists_document_should_return_null() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (_, cv) = store_and_rename(&store).await?;

    let mut session = store.open_session()?;
    let err = session
        .advanced()
        .conditional_load::<Person>("users/2", "")
        .await
        .expect_err("no change vector");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");

    let result = session
        .advanced()
        .conditional_load::<Person>("users/2", &cv)
        .await?;
    assert!(result.entity.is_none());
    assert!(result.change_vector.is_none());

    assert!(session.advanced().is_loaded("users/2"));
    let expected = session.advanced().number_of_requests();
    assert!(session.load::<Person>("users/2").await?.is_none());
    assert_eq!(session.advanced().number_of_requests(), expected);
    store.close().await;
    Ok(())
}

// --- Includes.ts ------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct IdClass {
    user_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Dictionary {
    #[serde(default)]
    id: Option<String>,
    dictionary_by_user_id: HashMap<String, IdClass>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct KeyValueDictionary {
    #[serde(default)]
    id: Option<String>,
    dictionary_by_user_id: HashMap<String, String>,
}

const USER_ID_1: &str = "users/1";
const USER_ID_2: &str = "users/2";

/// Stores users/1, users/2 and `test`; returns the id of `test`.
async fn store_users_and<T: Document>(
    store: &DocumentStore,
    test: T,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut session = store.open_session()?;
    session
        .store(Person {
            age: 1,
            ..Person::with_id(USER_ID_1, "name1")
        })
        .await?;
    session
        .store(Person {
            age: 1,
            ..Person::with_id(USER_ID_2, "name2")
        })
        .await?;
    let test = session.store(test).await?;
    session.save_changes().await?;
    Ok(test.id().expect("a HiLo id"))
}

async fn assert_include_loads_users_in_one_request<T: Document>(
    store: &DocumentStore,
    path: &str,
    test_id: &str,
) -> TestResult {
    let mut session = store.open_session()?;
    let test = session.include(path).load::<T>(test_id).await?;
    assert!(test.is_some());
    assert_eq!(session.advanced().number_of_requests(), 1);

    assert!(session.load::<Person>(USER_ID_1).await?.is_some(), "{path}");
    assert!(session.load::<Person>(USER_ID_2).await?.is_some(), "{path}");
    assert_eq!(session.advanced().number_of_requests(), 1, "{path}");
    Ok(())
}

fn id_class_dictionary() -> Dictionary {
    Dictionary {
        id: None,
        dictionary_by_user_id: [USER_ID_1, USER_ID_2]
            .into_iter()
            .map(|id| {
                (
                    id.to_owned(),
                    IdClass {
                        user_id: id.to_owned(),
                    },
                )
            })
            .collect(),
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_include_nested_dictionary_values_property() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let test_id = store_users_and(&store, id_class_dictionary()).await?;
    assert_include_loads_users_in_one_request::<Dictionary>(
        &store,
        "DictionaryByUserId[].UserId",
        &test_id,
    )
    .await?;
    assert_include_loads_users_in_one_request::<Dictionary>(
        &store,
        "DictionaryByUserId.$Values[].UserId",
        &test_id,
    )
    .await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_include_nested_dictionary_keys_property() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let test_id = store_users_and(&store, id_class_dictionary()).await?;
    assert_include_loads_users_in_one_request::<Dictionary>(
        &store,
        "DictionaryByUserId.$Keys",
        &test_id,
    )
    .await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_include_dictionary_key_and_value_properties() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let test = KeyValueDictionary {
        id: None,
        dictionary_by_user_id: [USER_ID_1, USER_ID_2]
            .into_iter()
            .map(|id| (id.to_owned(), id.to_owned()))
            .collect(),
    };
    let test_id = store_users_and(&store, test).await?;
    assert_include_loads_users_in_one_request::<KeyValueDictionary>(
        &store,
        "DictionaryByUserId[].$Key",
        &test_id,
    )
    .await?;
    assert_include_loads_users_in_one_request::<KeyValueDictionary>(
        &store,
        "DictionaryByUserId[].$Value",
        &test_id,
    )
    .await?;
    store.close().await;
    Ok(())
}
