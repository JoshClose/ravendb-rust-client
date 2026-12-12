//! Lazy queries: `lazily`, `count_lazily`, `long_count_lazily` and the `execute_lazy` of
//! aggregation and suggestion queries. Ported from the Node.js client's
//! test/Ported/QueryTest.ts ("query lazily", "query count lazily"),
//! test/Ported/Issues/RavenDB_12790.ts, RavenDB_12902.ts, RavenDB_16035.ts and
//! RavenDB_20831.ts (MIT).
//!
//! RavenDB_12902 checks that a lazy query fills its statistics and runs its
//! `afterQueryExecuted` callback once. Here statistics and `after_query_executed` borrow from
//! the query, which a lazy value outlives, so a lazy query refuses them; the tests count the
//! `on_eval` callback instead and check the refusal.

use super::common::*;
use ravendb_client::documents::indexes::IndexDefinition;
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

async fn store_john_jane_and_tarzan(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    for (id, name) in [
        ("users/1", "John"),
        ("users/2", "Jane"),
        ("users/3", "Tarzan"),
    ] {
        session.store_with_id(User::new(name, 0), id)?;
    }
    session.save_changes().await?;
    Ok(())
}

/// The `UsersByName` index of RavenDB_12902.ts.
async fn put_users_by_name(store: &DocumentStore) -> TestResult {
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "UsersByName",
        )
        .map("from u in docs.Users select new { u.Name, u.LastName }")
        .suggestion("Name")
        .build()?]))
        .await?;
    Ok(())
}

/// A counter for `on_eval` callbacks.
fn counter() -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    (Arc::clone(&calls), calls)
}

// --- QueryTest.ts -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john_jane_and_tarzan(&store).await?;

    let mut session = store.open_session()?;
    let lazy = session.query_collection::<User>("Users").lazily();
    assert!(!lazy.is_value_created());
    assert_eq!(session.advanced().number_of_requests(), 0);
    let users = lazy.value(&mut session).await?;
    assert_eq!(users.len(), 3);
    assert_eq!(users[0].read().name, "John");
    assert_eq!(session.advanced().number_of_requests(), 1);
    // The results are tracked, as an eager query's are.
    let john = session.load::<User>("users/1").await?.expect("tracked");
    assert_eq!(john.read().name, "John");
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_count_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john_jane_and_tarzan(&store).await?;

    let mut session = store.open_session()?;
    let count = session.query_collection::<User>("Users").count_lazily();
    assert_eq!(count.value(&mut session).await?, 3);
    Ok(())
}

// --- RavenDB_16035.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_queries_run_together_and_from_the_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(User::new("Arava", 0)).await?;
        session.save_changes().await?;
    }

    for round in 0..2 {
        let mut session = store.open_session()?;
        let arava = session
            .query::<User>()
            .where_equals("Name", "Arava")
            .lazily();
        let phoebe = session
            .query::<User>()
            .where_equals("Name", "Phoebe")
            .lazily();
        let named = session.query::<User>().where_exists("Name").count_lazily();

        assert!(
            !arava.value(&mut session).await?.is_empty(),
            "round {round}"
        );
        assert!(
            phoebe.value(&mut session).await?.is_empty(),
            "round {round}"
        );
        assert_eq!(named.value(&mut session).await?, 1, "round {round}");
        // One multi-get ran all three (the second round's answers come from the HTTP
        // cache, as 304s).
        assert_eq!(session.advanced().number_of_requests(), 1, "round {round}");
    }
    Ok(())
}

// --- RavenDB_20831.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_long_count_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(User::new("John", 0)).await?;
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let count = session
        .query::<User>()
        .where_not_equals("Name", None::<String>)
        .count_lazily();
    assert_eq!(count.value(&mut session).await?, 1);
    let long_count = session
        .query::<User>()
        .where_not_equals("Name", None::<String>)
        .long_count_lazily();
    assert_eq!(long_count.value(&mut session).await?, 1);

    let raw_count = session
        .raw_query::<User>("from Users where Name != null")
        .long_count_lazily();
    assert_eq!(raw_count.value(&mut session).await?, 1);
    Ok(())
}

// --- RavenDB_12790.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_query_against_missing_index() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(User::new("name", 0)).await?;
        session.save_changes().await?;
    }

    // Intentionally not creating the index that we query against.
    let mut session = store.open_session()?;
    let error = session
        .query_index::<User>("DocumentIndex")
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "{error:?}"
    );

    let lazy = session.query_index::<User>("DocumentIndex").lazily();
    let error = lazy.value(&mut session).await.unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "{error:?}"
    );
    Ok(())
}

// --- RavenDB_12902.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_lazy_query_executed_should_be_executed_only_once() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    let mut session = store.open_session()?;
    let (calls, counted) = counter();
    let lazy = session
        .query::<User>()
        .where_equals("Name", "Doe")
        .lazily_with(move |users| {
            assert!(users.is_empty());
            counted.fetch_add(1, Ordering::SeqCst);
        });
    let users = lazy.value(&mut session).await?;
    assert!(users.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Statistics and after_query_executed borrow from the query: a lazy query refuses them.
    let mut stats = QueryStatistics::default();
    let lazy = session
        .query::<User>()
        .statistics(&mut stats)
        .where_equals("Name", "Doe")
        .lazily();
    let error = lazy.value(&mut session).await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    let lazy = session
        .query::<User>()
        .after_query_executed(|_| {})
        .count_lazily();
    let error = lazy.value(&mut session).await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    // Neither was sent.
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_lazy_aggregation_query_executed_should_be_executed_only_once() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_users_by_name(&store).await?;

    let mut session = store.open_session()?;
    let (calls, counted) = counter();
    let lazy = session
        .query_index::<User>("UsersByName")
        .where_equals("Name", "Doe")
        .aggregate_by(|f| f.by_field("Name").sum_on("Count"))
        .execute_lazy_with(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
    let results = lazy.value(&mut session).await?;
    assert_eq!(results.len(), 1);
    assert!(results["Name"].values.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_lazy_suggestion_query_executed_should_be_executed_only_once() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_users_by_name(&store).await?;

    let mut session = store.open_session()?;
    let (calls, counted) = counter();
    let lazy = session
        .query_index::<User>("UsersByName")
        .suggest_using(|b| b.by_field("Name", "Orin"))
        .execute_lazy_with(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
    let results = lazy.value(&mut session).await?;
    assert_eq!(results.len(), 1);
    assert!(results["Name"].suggestions.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

// --- the Rust API -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_queries_and_lazy_loads_share_one_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_john_jane_and_tarzan(&store).await?;

    let mut session = store.open_session()?;
    let jane = session.advanced().lazily().load::<User>("users/2");
    let tarzans = session
        .query::<User>()
        .where_equals("Name", "Tarzan")
        .select_fields::<serde_json::Value>(["Name"])
        .lazily();
    let count = session.query::<User>().long_count_lazily();
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        jane.value(&mut session)
            .await?
            .expect("users/2")
            .read()
            .name,
        "Jane"
    );
    let tarzans = tarzans.value(&mut session).await?;
    assert_eq!(tarzans.len(), 1);
    assert_eq!(tarzans[0]["Name"], "Tarzan");
    assert_eq!(count.value(&mut session).await?, 3);
    assert_eq!(session.advanced().number_of_requests(), 1);

    // A builder error surfaces when the value is asked for, without a request.
    let lazy = session
        .query::<User>()
        .where_equals("Name", "John")
        .or_else()
        .and_also()
        .lazily();
    assert!(lazy.value(&mut session).await.is_err());
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}
