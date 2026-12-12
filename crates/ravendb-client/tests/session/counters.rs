//! Counters in the session. Ported from the Node.js client's
//! test/Ported/Counters/SessionCountersTest.ts (MIT); the Java (SessionCountersTest.java)
//! and Python (test_session_counters.py) clients have the same tests.

use super::common::*;
use ravendb_client::documents::operations::counters::{
    CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
    GetCountersOperation,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Companies")]
struct NamedCompany {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Employees")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    first_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Orders")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    company: Option<String>,
    #[serde(default)]
    employee: Option<String>,
}

fn order(company: &str) -> Order {
    Order {
        company: Some(company.to_owned()),
        ..Order::default()
    }
}

fn company(name: &str) -> NamedCompany {
    NamedCompany {
        name: name.to_owned(),
        ..NamedCompany::default()
    }
}

/// Stores users/1-A with counters likes 100, dislikes 200 and downloads 300 (the setup of
/// most tests).
async fn store_user_with_three_counters(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
    session.counters_for("users/1-A").increment("likes", 100)?;
    session
        .counters_for("users/1-A")
        .increment("dislikes", 200)?;
    session
        .counters_for("users/1-A")
        .increment("downloads", 300)?;
    session.save_changes().await?;
    Ok(())
}

/// Stores users/1-A and users/2-A, then likes 100 and downloads 500 on the first and votes
/// 1000 on the second.
async fn store_two_users_with_counters(store: &DocumentStore) -> TestResult {
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.store_with_id(Person::named("Aviv2"), "users/2-A")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    session.counters_for("users/1-A").increment("likes", 100)?;
    session
        .counters_for("users/1-A")
        .increment("downloads", 500)?;
    session.counters_for("users/2-A").increment("votes", 1000)?;
    session.save_changes().await?;
    Ok(())
}

/// Increments a counter as another client would, outside the session.
async fn change_from_another_session(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.counters_for("users/1-A").increment("likes", 1)?;
    session.counters_for("users/1-A").delete("dislikes")?;
    session.counters_for("users/1-A").increment("score", 1000)?;
    session.save_changes().await?;
    Ok(())
}

async fn counter_values(
    store: &DocumentStore,
    id: &str,
    names: &[&str],
) -> ravendb_client::Result<Vec<Option<i64>>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::new(id, names.iter().copied()))
        .await?;
    Ok(detail
        .map(|detail| detail.counters)
        .unwrap_or_default()
        .into_iter()
        .map(|counter| counter.map(|counter| counter.total_value))
        .collect())
}

fn map(entries: &[(&str, Option<i64>)]) -> HashMap<String, Option<i64>> {
    entries
        .iter()
        .map(|(name, value)| ((*name).to_owned(), *value))
        .collect()
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_increment_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users_with_counters(&store).await?;
    assert_eq!(
        counter_values(&store, "users/1-A", &["likes", "downloads"]).await?,
        [Some(100), Some(500)]
    );
    assert_eq!(
        counter_values(&store, "users/2-A", &["votes"]).await?,
        [Some(1000)]
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_delete_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users_with_counters(&store).await?;
    {
        let mut session = store.open_session()?;
        session.counters_for("users/1-A").delete("likes")?;
        session.counters_for("users/1-A").delete("downloads")?;
        session.counters_for("users/2-A").delete("votes")?;
        session.save_changes().await?;
    }
    assert_eq!(
        counter_values(&store, "users/1-A", &["likes", "downloads"]).await?,
        [None, None]
    );
    assert_eq!(
        counter_values(&store, "users/2-A", &["votes"]).await?,
        [None]
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_get_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_two_users_with_counters(&store).await?;
    {
        let mut session = store.open_session()?;
        let all = session.counters_for("users/1-A").get_all().await?;
        assert_eq!(all, map(&[("likes", Some(100)), ("downloads", Some(500))]));
        let votes = session.counters_for("users/2-A").get("votes").await?;
        assert_eq!(votes, Some(1000));
    }
    {
        let mut session = store.open_session()?;
        let many = session
            .counters_for("users/1-A")
            .get_many(["likes", "downloads"])
            .await?;
        assert_eq!(many, map(&[("likes", Some(100)), ("downloads", Some(500))]));
    }
    {
        let mut session = store.open_session()?;
        let many = session
            .counters_for("users/1-A")
            .get_many(["likes"])
            .await?;
        assert_eq!(many, map(&[("likes", Some(100))]));
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_counters_for() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for n in 1..=3 {
            session.store_with_id(Person::named(&format!("Aviv{n}")), format!("users/{n}-A"))?;
        }
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session
            .counters_for("users/1-A")
            .increment("downloads", 100)?;
        session.counters_for("users/2-A").increment("votes", 100)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    let mut counters = session
        .advanced()
        .counters_for(&user)?
        .expect("has counters");
    counters.sort();
    assert_eq!(counters, ["downloads", "likes"]);
    let user = session.load::<Person>("users/2-A").await?.expect("exists");
    assert_eq!(
        session.advanced().counters_for(&user)?,
        Some(vec!["votes".to_owned()])
    );
    let user = session.load::<Person>("users/3-A").await?.expect("exists");
    assert_eq!(session.advanced().counters_for(&user)?, None);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn different_types_of_counters_operations_in_one_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.store_with_id(Person::named("Aviv2"), "users/2-A")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session
            .counters_for("users/1-A")
            .increment("downloads", 100)?;
        session.counters_for("users/2-A").increment("votes", 1000)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session.counters_for("users/1-A").delete("downloads")?;
        session.counters_for("users/2-A").increment("votes", -600)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(200)
    );
    assert_eq!(
        session.counters_for("users/1-A").get("downloads").await?,
        None
    );
    assert_eq!(
        session.counters_for("users/2-A").get("votes").await?,
        Some(400)
    );
    store.close().await;
    Ok(())
}

/// Node's "shouldThrow": counters of a loaded entity, read after `save_changes`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn counters_for_a_loaded_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    session.counters_for_entity(&user).increment("likes", 100)?;
    session.save_changes().await?;
    assert_eq!(
        session.counters_for_entity(&user).get("likes").await?,
        Some(100)
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_track_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert_eq!(session.advanced().number_of_requests(), 0);
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    session.counters_for("users/1-A").get("likes").await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_keep_nulls_in_counters_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    assert_eq!(session.counters_for("users/1-A").get("score").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(session.counters_for("users/1-A").get("score").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 1);
    // get_all asks the server and replaces the cache: no entry for "score".
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(100)),
            ("dislikes", Some(200)),
            ("downloads", Some(300))
        ])
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_know_when_it_has_all_counters_in_cache_and_avoid_trip_to_server_when_using_entity()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        session.counters_for_entity(&user).get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(
        session.counters_for_entity(&user).get("dislikes").await?,
        Some(200)
    );
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(
        session.counters_for_entity(&user).get("downloads").await?,
        Some(300)
    );
    assert_eq!(session.advanced().number_of_requests(), 4);
    // The session now has every counter the metadata lists.
    let all = session.counters_for_entity(&user).get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 4);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(100)),
            ("dislikes", Some(200)),
            ("downloads", Some(300))
        ])
    );
    assert_eq!(session.counters_for_entity(&user).get("score").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 4);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_update_missing_counters_in_cache_and_remove_deleted_counters_after_refresh()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);
    let all = session.counters_for_entity(&user).get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(all.len(), 3);

    change_from_another_session(&store).await?;
    session.advanced().refresh(&user).await?;
    assert_eq!(session.advanced().number_of_requests(), 3);

    // The refreshed metadata lists 'score', which the cache lacks: get_all asks the server
    // and replaces the cache, so 'dislikes' is gone.
    let all = session.counters_for_entity(&user).get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 4);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(101)),
            ("downloads", Some(300)),
            ("score", Some(1000))
        ])
    );
    assert_eq!(
        session.counters_for_entity(&user).get("dislikes").await?,
        None
    );
    assert_eq!(session.advanced().number_of_requests(), 4);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_update_missing_counters_in_cache_and_remove_deleted_counters_after_load_from_server()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(all.len(), 3);

    change_from_another_session(&store).await?;
    session.load::<Person>("users/1-A").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 2);

    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(101)),
            ("downloads", Some(300)),
            ("score", Some(1000))
        ])
    );
    assert_eq!(
        session.counters_for("users/1-A").get("dislikes").await?,
        None
    );
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_clear_should_clear_counters_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(all.len(), 3);
    change_from_another_session(&store).await?;
    session.advanced().clear();
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(101)),
            ("downloads", Some(300)),
            ("score", Some(1000))
        ])
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_evict_should_remove_entry_from_counters_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(all.len(), 3);
    change_from_another_session(&store).await?;
    session.advanced().evict(&user);
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(101)),
            ("downloads", Some(300)),
            ("score", Some(1000))
        ])
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_always_load_counters_from_cache_after_get_all() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(all.len(), 3);
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.counters_for("users/1-A").get("votes").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_override_existing_counter_values_in_cache_after_get_all() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(session.counters_for("users/1-A").get("score").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 2);

    let batch = CounterBatch::new(vec![DocumentCountersOperation::new(
        "users/1-A",
        vec![CounterOperation::increment("likes", 400)],
    )]);
    store
        .operations()
        .send(CounterBatchOperation::new(batch))
        .await?;

    let all = session.counters_for("users/1-A").get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(
        all,
        map(&[
            ("dislikes", Some(200)),
            ("downloads", Some(300)),
            ("likes", Some(500))
        ])
    );
    // Every counter is known now: "score" doesn't exist.
    assert_eq!(session.counters_for("users/1-A").get("score").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_increment_counter_should_update_counter_value_after_save_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session
            .counters_for("users/1-A")
            .increment("dislikes", 300)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);

    // An increment waits for save_changes: the cached value stays.
    session.counters_for("users/1-A").increment("likes", 50)?;
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);

    session
        .counters_for("users/1-A")
        .increment("dislikes", 200)?;
    assert_eq!(
        session.counters_for("users/1-A").get("dislikes").await?,
        Some(300)
    );
    assert_eq!(session.advanced().number_of_requests(), 2);

    session.counters_for("users/1-A").increment("score", 1000)?;
    assert_eq!(session.advanced().number_of_requests(), 2);

    // save_changes puts the new totals in the cache.
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(150)
    );
    assert_eq!(
        session.counters_for("users/1-A").get("dislikes").await?,
        Some(500)
    );
    assert_eq!(
        session.counters_for("users/1-A").get("score").await?,
        Some(1000)
    );
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_remove_counter_from_cache_after_counter_deletion() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert_eq!(
        session.counters_for("users/1-A").get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    session.counters_for("users/1-A").delete("likes")?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(session.counters_for("users/1-A").get("likes").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_should_remove_counters_from_cache_after_document_deletion() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv1"), "users/1-A")?;
        session.counters_for("users/1-A").increment("likes", 100)?;
        session
            .counters_for("users/1-A")
            .increment("dislikes", 200)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let many = session
        .counters_for("users/1-A")
        .get_many(["likes", "dislikes"])
        .await?;
    assert_eq!(many, map(&[("likes", Some(100)), ("dislikes", Some(200))]));
    assert_eq!(session.advanced().number_of_requests(), 1);
    session.delete_by_id("users/1-A")?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);
    assert_eq!(session.counters_for("users/1-A").get("likes").await?, None);
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

// --- counter includes -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_single_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let user = session
        .load::<Person>("users/1-A")
        .include_counter("likes")
        .await?
        .expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        session.counters_for_entity(&user).get("likes").await?,
        Some(100)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

/// Stores companies/1-A (HR), employees/1-A (Aviv) and orders/1-A pointing at both, with
/// counters likes 100, dislikes 200 and downloads 300 on the order.
async fn store_order_with_counters(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(company("HR"), "companies/1-A")?;
    session.store_with_id(
        Employee {
            first_name: "Aviv".to_owned(),
            ..Employee::default()
        },
        "employees/1-A",
    )?;
    session.store_with_id(
        Order {
            employee: Some("employees/1-A".to_owned()),
            ..order("companies/1-A")
        },
        "orders/1-A",
    )?;
    session.counters_for("orders/1-A").increment("likes", 100)?;
    session
        .counters_for("orders/1-A")
        .increment("dislikes", 200)?;
    session
        .counters_for("orders/1-A")
        .increment("downloads", 300)?;
    session.save_changes().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_chained_include_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order_with_counters(&store).await?;
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include_counter("likes")
        .include_counter("dislikes")
        .await?
        .expect("exists");
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        session.counters_for_entity(&order).get("likes").await?,
        Some(100)
    );
    assert_eq!(
        session.counters_for_entity(&order).get("dislikes").await?,
        Some(200)
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_chained_include_and_include_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order_with_counters(&store).await?;
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include_counter("likes")
        .include("Company")
        .include_counter("dislikes")
        .include_counter("downloads")
        .include("Employee")
        .await?
        .expect("exists");
    let company = session
        .load::<NamedCompany>("companies/1-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HR");
    let employee = session
        .load::<Employee>("employees/1-A")
        .await?
        .expect("included");
    assert_eq!(employee.read().first_name, "Aviv");
    let all = session.counters_for_entity(&order).get_all().await?;
    assert_eq!(
        all,
        map(&[
            ("likes", Some(100)),
            ("dislikes", Some(200)),
            ("downloads", Some(300))
        ])
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(company("HR"), "companies/1-A")?;
        session.store_with_id(order("companies/1-A"), "orders/1-A")?;
        session.counters_for("orders/1-A").increment("likes", 100)?;
        session
            .counters_for("orders/1-A")
            .increment("dislikes", 200)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_counters(["likes", "dislikes"])
        .await?
        .expect("exists");
    let company = session
        .load::<NamedCompany>("companies/1-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HR");
    let all = session.counters_for_entity(&order).get_all().await?;
    assert_eq!(all, map(&[("likes", Some(100)), ("dislikes", Some(200))]));
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_all_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order_with_counters(&store).await?;
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_all_counters()
        .await?
        .expect("exists");
    let company = session
        .load::<NamedCompany>("companies/1-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HR");
    let all = session.counters_for_entity(&order).get_all().await?;
    assert_eq!(
        all,
        map(&[
            ("likes", Some(100)),
            ("dislikes", Some(200)),
            ("downloads", Some(300))
        ])
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_single_counter_after_include_all_counters_should_throw() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order_with_counters(&store).await?;
    let mut session = store.open_session()?;
    let result = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_all_counters()
        .include_counter("likes")
        .await;
    assert!(
        matches!(result, Err(Error::InvalidOperation { .. })),
        "{result:?}"
    );
    let result = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_counter("likes")
        .include_all_counters()
        .await;
    assert!(
        matches!(result, Err(Error::InvalidOperation { .. })),
        "{result:?}"
    );
    assert_eq!(session.advanced().number_of_requests(), 0);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_counters_should_register_missing_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order_with_counters(&store).await?;
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_counters(["likes", "downloads", "dances"])
        .include_counter("dislikes")
        .include_counter("cats")
        .await?
        .expect("exists");
    let company = session
        .load::<NamedCompany>("companies/1-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HR");
    // No request: the missing counters are known not to exist.
    let all = session.counters_for_entity(&order).get_all().await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        all,
        map(&[
            ("likes", Some(100)),
            ("dislikes", Some(200)),
            ("downloads", Some(300)),
            ("dances", None),
            ("cats", None),
        ])
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_include_counters_multiple_loads() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(company("HR"), "companies/1-A")?;
        session.store_with_id(order("companies/1-A"), "orders/1-A")?;
        session.store_with_id(company("HP"), "companies/2-A")?;
        session.store_with_id(order("companies/2-A"), "orders/2-A")?;
        session.counters_for("orders/1-A").increment("likes", 100)?;
        session
            .counters_for("orders/1-A")
            .increment("dislikes", 200)?;
        session.counters_for("orders/2-A").increment("score", 300)?;
        session
            .counters_for("orders/2-A")
            .increment("downloads", 400)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let orders = session
        .load_many::<Order, _, _>(["orders/1-A", "orders/2-A"])
        .include("Company")
        .include_all_counters()
        .await?;
    let first = orders["orders/1-A"].clone().expect("exists");
    let company = session
        .load::<NamedCompany>("companies/1-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HR");
    let all = session.counters_for_entity(&first).get_all().await?;
    assert_eq!(all, map(&[("likes", Some(100)), ("dislikes", Some(200))]));

    let second = orders["orders/2-A"].clone().expect("exists");
    let company = session
        .load::<NamedCompany>("companies/2-A")
        .await?
        .expect("included");
    assert_eq!(company.read().name, "HP");
    let all = session.counters_for_entity(&second).get_all().await?;
    assert_eq!(all, map(&[("score", Some(300)), ("downloads", Some(400))]));
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

/// Node's "increment counter and modify doc in one session".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increment_counter_and_modify_doc_in_one_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Aviv"), "users/1-A")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1-A").await?.expect("exists");
        session.counters_for_entity(&user).increment("likes", 100)?;
        user.modify(|user| user.name = Some("Aviv2".to_owned()));
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    assert_eq!(user.read().name.as_deref(), Some("Aviv2"));
    assert_eq!(
        session.counters_for_entity(&user).get("likes").await?,
        Some(100)
    );
    store.close().await;
    Ok(())
}

// --- session rules (from C#'s SessionCountersBase) -----------------------------------------------

/// Incrementing a counter of a document deleted in the session fails; deleting one does
/// nothing.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn counters_of_a_document_deleted_in_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    session.delete(&user)?;
    let error = session
        .counters_for("users/1-A")
        .increment("likes", 1)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the document was already deleted in this session"),
        "{error}"
    );
    session.counters_for("users/1-A").delete("likes")?;
    assert_eq!(session.advanced().deferred_commands_count(), 0);
    session.save_changes().await?;
    assert!(raw(&store, "users/1-A").await?.is_none());
    store.close().await;
    Ok(())
}

/// A counters change updates the tracked document's change vector, so a later concurrency
/// check uses it.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn counter_changes_keep_the_tracked_document_usable() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with_three_counters(&store).await?;
    let mut session = store.open_session()?;
    session.advanced().set_optimistic_concurrency_mode(
        ravendb_client::documents::session::OptimisticConcurrencyMode::Writes,
    )?;
    let user = session.load::<Person>("users/1-A").await?.expect("exists");
    session.counters_for_entity(&user).increment("likes", 1)?;
    session.save_changes().await?;
    // The document's change vector changed with the counter; the session knows it.
    user.modify(|user| user.age = 30);
    session.save_changes().await?;
    let stored = raw(&store, "users/1-A").await?.expect("exists");
    assert_eq!(stored["Age"], 30);
    store.close().await;
    Ok(())
}
