//! HiLo ids through the session. Ported from the Node.js client's test/Ported/HiLoTest.ts
//! (MIT): the tests that store or load through a session. `tests/hilo.rs` covers the
//! generators on their own.

use super::common::*;
use ravendb_client::documents::identity::HiLoIdGenerator;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The HiLo document of a collection (`Raven/Hilo/{tag}`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct HiloDoc {
    max: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Product {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    product_name: String,
}

// Not ported: hiLoKeyGenerator_hangs_when_aggressive_caching_enabled and
// hiLoKeyGenerator_hangs_when_aggressive_caching_enabled_on_other_documentstore (need
// aggressive caching), generate_HiLo_Ids (no session; see tests/hilo.rs).

/// Stores `count` users, each in its own session, all at once; returns their ids.
async fn store_users_in_parallel(
    store: &DocumentStore,
    count: usize,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let tasks: Vec<_> = (0..count)
        .map(|i| {
            let store = store.clone();
            tokio::spawn(async move {
                let mut session = store.open_session()?;
                let user = session.store(User::new(&format!("user{i}"))).await?;
                session.save_changes().await?;
                Ok::<_, Error>(user.id().expect("a HiLo id"))
            })
        })
        .collect();
    let mut ids = Vec::with_capacity(count);
    for task in tasks {
        ids.push(task.await??);
    }
    Ok(ids)
}

/// The number in `users/12-A`.
fn number(id: &str) -> i64 {
    let (_, rest) = id.split_once('/').expect("the id has a prefix");
    let (number, _) = rest.split_once('-').expect("the id has a node tag");
    number.parse().expect("the id has a number")
}

/// Also "does not get another range, when doing parallel requests", the same test with users
/// that have names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn does_not_get_another_range_when_doing_parallel_requests() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let ids = store_users_in_parallel(&store, 32).await?;

    let unique: HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "ids are not unique: {ids:?}");
    for id in &ids {
        assert!(number(id) < 33, "{ids:?}");
    }
    store.close().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn does_get_another_range_when_gets_over_max_and_leaves_no_gaps() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let ids = store_users_in_parallel(&store, 40).await?;

    let mut numbers: Vec<i64> = ids.iter().map(|id| number(id)).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=40).collect::<Vec<_>>());
    store.close().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn picks_up_where_it_left_off() -> TestResult {
    let db = database().await?;
    let store1 = db.store()?;
    store_users_in_parallel(&store1, 10).await?;
    store1.hilo_id_generator()?.return_unused_range().await?;

    let store2 = db.store()?;
    let mut session = store2.open_session_with(SessionOptions::new().database(db.name()))?;
    let new_user = session.store(User::new("new")).await?;
    session.save_changes().await?;
    assert_eq!(new_user.id().as_deref(), Some("users/11-A"));
    store2.close().await;
    store1.close().await;
    Ok(())
}

/// Node stores the HiLo document a second time with `changeVector: null`; the session tracks
/// it, so changing it saves it again (optimistic concurrency is off).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cannot_go_down() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let hilo_doc = session.store_with_id(HiloDoc { max: 32 }, "Raven/Hilo/users")?;
    session.save_changes().await?;

    let generator = HiLoIdGenerator::new("users", &store, None, '/');
    let mut ids = vec![generator.next_id().await?.id];

    hilo_doc.modify(|h| h.max = 12);
    session.save_changes().await?;
    assert_eq!(
        raw(&store, "Raven/Hilo/users").await?.expect("stored")["Max"],
        12
    );

    for _ in 0..128 {
        let next = generator.next_id().await?.id;
        assert!(!ids.contains(&next), "{next} was generated twice");
        ids.push(next);
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_operate_with_multiple_dbs() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store_with_id(HiloDoc { max: 64 }, "Raven/Hilo/users")?;
    session.store_with_id(HiloDoc { max: 128 }, "Raven/Hilo/products")?;
    session.save_changes().await?;

    let user = session.store(User::new("user")).await?;
    assert_eq!(user.id().as_deref(), Some("users/65-A"));
    let product = session.store(Product::default()).await?;
    assert_eq!(product.id().as_deref(), Some("products/129-A"));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn capacity_should_double() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let generator = HiLoIdGenerator::new("users", &store, None, '/');
    {
        let mut session = store.open_session()?;
        session.store_with_id(HiloDoc { max: 64 }, "Raven/Hilo/users")?;
        session.save_changes().await?;
        for _ in 0..32 {
            generator.generate_document_id().await?;
        }
    }
    {
        let mut session = store.open_session()?;
        let hilo_doc = session
            .load::<HiloDoc>("Raven/Hilo/users")
            .await?
            .expect("exists");
        assert_eq!(hilo_doc.read().max, 96);
        generator.generate_document_id().await?;
    }
    {
        let mut session = store.open_session()?;
        let hilo_doc = session
            .load::<HiloDoc>("Raven/Hilo/users")
            .await?
            .expect("exists");
        assert_eq!(hilo_doc.read().max, 160);
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_unused_range_on_dispose() -> TestResult {
    let db = database().await?;
    let new_store = db.store()?;
    {
        let mut session = new_store.open_session()?;
        session.store_with_id(HiloDoc { max: 32 }, "Raven/Hilo/users")?;
        session.save_changes().await?;

        session.store(User::new("a")).await?;
        session.store(User::new("b")).await?;
        session.save_changes().await?;
    }
    // Closing the store returns the unused part of the range.
    new_store.close().await;

    let new_store = db.store()?;
    {
        let mut session = new_store.open_session()?;
        let hilo_doc = session
            .load::<HiloDoc>("Raven/Hilo/users")
            .await?
            .expect("exists");
        assert_eq!(hilo_doc.read().max, 34);
    }
    new_store.close().await;
    Ok(())
}

/// Node's second `store` still gets an id and `saveChanges` fails; here the id generator
/// already refuses, and `save_changes` fails for the user stored before the close.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn save_changes_after_store_dispose_should_throw() -> TestResult {
    let db = database().await?;
    let disposed_store = db.store()?;
    {
        let mut session = disposed_store.open_session()?;
        session.store(User::new("a")).await?;
        session.save_changes().await?;
    }
    let mut session = disposed_store.open_session()?;
    session.store(User::new("b")).await?;

    disposed_store.close().await;

    let err = session.store(User::new("c")).await.expect_err("closed");
    assert!(
        err.to_string()
            .contains("document store has already been disposed"),
        "{err}"
    );
    let err = session.save_changes().await.expect_err("closed");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    assert!(err.to_string().contains("disposed"), "{err}");
    Ok(())
}
