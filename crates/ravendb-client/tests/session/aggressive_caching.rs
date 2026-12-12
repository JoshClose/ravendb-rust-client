//! Aggressive caching (`DocumentStore::aggressively_cache_for`). Ported from the Node.js
//! client's test/Ported/Bugs/AggressiveCachingTest.ts,
//! test/Documents/AggressiveCachingScopeTest.ts,
//! test/Ported/Bugs/Caching/UseCachingInLazyTests.ts and
//! test/Ported/MailingList/AggressiveCacheWithLazyTest.ts (MIT).

use super::common::*;
use ravendb_client::documents::commands::multi_get::{GetRequest, MultiGetCommand};
use ravendb_client::http::AggressiveCacheMode;
use ravendb_client::prelude::*;
use std::time::Duration;

const FIVE_MINUTES: Duration = Duration::from_secs(300);

async fn store_person(store: &DocumentStore, id: &str, name: &str) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(Person::named(name), id)?;
    session.save_changes().await?;
    Ok(())
}

fn requests(store: &DocumentStore) -> ravendb_client::Result<u64> {
    Ok(store.request_executor(None)?.number_of_server_requests())
}

/// Waits until the cache generation passes `previous` (a change notification arrived).
async fn wait_for_generation(store: &DocumentStore, previous: i32) -> TestResult {
    let executor = store.request_executor(None)?;
    for _ in 0..100 {
        if executor.cache().generation() > previous {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("the cache generation didn't change".into())
}

// --- AggressiveCachingTest.ts -----------------------------------------------------------------

async fn count_loads(store: &DocumentStore, id: &str) -> Result<u64, Box<dyn std::error::Error>> {
    let before = requests(store)?;
    for _ in 0..5 {
        let mut session = store.open_session()?;
        store
            .aggressively_cache_for(FIVE_MINUTES)
            .run(async { session.load::<Person>(id).await.map(|_| ()) })
            .await?;
    }
    Ok(requests(store)? - before)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_aggressively_cache_loads() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1-A", "Oren").await?;
    let count = count_loads(&store, "users/1-A").await?;
    assert!((1..=2).contains(&count), "{count} requests");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_aggressively_cache_loads_404() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1-A", "Oren").await?;
    let count = count_loads(&store, "users/not-there").await?;
    assert!((1..=2).contains(&count), "{count} requests");
    Ok(())
}

/// Runs a query of the users five times, each in a new session and an aggressive-caching
/// scope, and counts the requests sent.
async fn count_queries(
    store: &DocumentStore,
    wait_for_non_stale_results: bool,
) -> Result<u64, Box<dyn std::error::Error>> {
    let before = requests(store)?;
    for _ in 0..5 {
        let mut session = store.open_session()?;
        store
            .aggressively_cache_for(FIVE_MINUTES)
            .run(async {
                let query = session.query::<Person>();
                let query = if wait_for_non_stale_results {
                    query.wait_for_non_stale_results(None)
                } else {
                    query
                };
                query.await.map(|_| ())
            })
            .await?;
    }
    Ok(requests(store)? - before)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_aggressively_cache_queries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1-A", "Oren").await?;
    let count = count_queries(&store, false).await?;
    assert!((1..=2).contains(&count), "{count} requests");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn wait_for_non_stale_results_ignores_aggressive_caching() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1-A", "Oren").await?;
    let count = count_queries(&store, true).await?;
    assert_ne!(count, 1);
    Ok(())
}

// --- AggressiveCachingScopeTest.ts ------------------------------------------------------------

async fn load(store: &DocumentStore) -> ravendb_client::Result<Option<Doc<Person>>> {
    store.open_session()?.load::<Person>("users/1").await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn scopes_apply_to_the_future_and_return_its_result() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    let extra = store
        .aggressively_cache_for(Duration::from_secs(60))
        .run(async {
            load(&store).await?;
            let before = requests(&store)?;
            load(&store).await?;
            Ok(requests(&store)? - before)
        })
        .await?;
    assert_eq!(extra, 0);

    // Not after the future.
    assert!(store.request_executor(None)?.aggressive_caching().is_none());
    let before = requests(&store)?;
    load(&store).await?;
    assert_eq!(requests(&store)? - before, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn scopes_do_not_apply_to_work_running_next_to_them() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    store
        .aggressively_cache_for(Duration::from_secs(60))
        .run(async { load(&store).await })
        .await?;
    let (inside, outside) = tokio::join!(
        store
            .aggressively_cache_for(Duration::from_secs(60))
            .run(async { load(&store).await }),
        async {
            let before = requests(&store)?;
            load(&store).await?;
            Ok::<_, ravendb_client::Error>(requests(&store)? - before)
        }
    );
    inside?;
    // The load outside the scope asked the server (the one inside didn't).
    assert!(outside? > 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn disable_aggressive_caching_turns_it_off_inside_an_aggressive_scope() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    store
        .aggressively_cache_for(Duration::from_secs(60))
        .run(async {
            load(&store).await?;
            let before = requests(&store)?;
            store
                .disable_aggressive_caching()
                .run(async { load(&store).await })
                .await?;
            assert_eq!(requests(&store)? - before, 1);
            Ok(())
        })
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggressively_cache_uses_the_conventions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let options = store
        .aggressively_cache()
        .run(async { Ok(store.request_executor(None)?.aggressive_caching()) })
        .await?
        .expect("on");
    assert_eq!(
        options.duration,
        store.conventions().aggressive_cache().duration
    );
    assert_eq!(options.mode, AggressiveCacheMode::TrackChanges);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn does_not_serve_a_response_cached_before_changes_were_tracked() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    load(&store).await?;
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("users/1");
        user.write().name = Some("changed".to_owned());
        session.save_changes().await?;
    }
    let name = store
        .aggressively_cache()
        .run(async {
            let user = load(&store).await?.expect("users/1");
            Ok(user.read().name.clone())
        })
        .await?;
    assert_eq!(name.as_deref(), Some("changed"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn runs_lazy_conditional_loads_inside_an_aggressive_scope() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    store_person(&store, "users/2", "Ayende").await?;
    let change_vector = {
        let mut session = store.open_session()?;
        session.load::<Person>("users/2").await?;
        let user = session.load::<Person>("users/1").await?.expect("users/1");
        session.advanced().change_vector_for(&user)?.expect("saved")
    };
    let alone = store
        .aggressively_cache_for(Duration::from_secs(60))
        .run(async {
            let mut session = store.open_session()?;
            session
                .advanced()
                .lazily()
                .conditional_load::<Person>("users/1", change_vector.clone())
                .value(&mut session)
                .await
        })
        .await?;
    assert!(alone.entity.is_none());
    assert_eq!(alone.change_vector.as_deref(), Some(change_vector.as_str()));

    let (other, conditional) = store
        .aggressively_cache_for(Duration::from_secs(60))
        .run(async {
            let mut session = store.open_session()?;
            let other = session.advanced().lazily().load::<Person>("users/2");
            let conditional = session
                .advanced()
                .lazily()
                .conditional_load::<Person>("users/1", change_vector.clone());
            session
                .advanced()
                .eagerly()
                .execute_all_pending_lazy_operations()
                .await?;
            Ok((
                other.value(&mut session).await?,
                conditional.value(&mut session).await?,
            ))
        })
        .await?;
    assert!(other.is_some());
    assert!(conditional.entity.is_none());
    assert_eq!(
        conditional.change_vector.as_deref(),
        Some(change_vector.as_str())
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn guards_cache_every_request_until_dropped() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "users/1", "Oren").await?;
    let guard = store
        .aggressively_cache_for(Duration::from_secs(60))
        .mode(AggressiveCacheMode::DoNotTrackChanges)
        .await?;
    load(&store).await?;
    let before = requests(&store)?;
    // Another task sees it too: the guard is executor-wide.
    let store_clone = store.clone();
    tokio::spawn(async move { load(&store_clone).await }).await??;
    assert_eq!(requests(&store)? - before, 0);
    drop(guard);
    load(&store).await?;
    assert_eq!(requests(&store)? - before, 1);
    Ok(())
}

// --- UseCachingInLazyTests.ts -----------------------------------------------------------------

#[derive(Clone, Copy)]
enum Warm {
    Load,
    LazilyLoad,
}

/// Port of `aggressiveCacheTest`: warms the cache, maybe changes the document, then counts
/// the requests of a lazy load in `mode`.
async fn aggressive_cache_test(
    warm: Warm,
    mode: AggressiveCacheMode,
    create_version_2: bool,
) -> Result<i32, Box<dyn std::error::Error>> {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    {
        let mut session = store.open_session()?;
        store
            .aggressively_cache_for(FIVE_MINUTES)
            .mode(AggressiveCacheMode::TrackChanges)
            .run(async {
                match warm {
                    Warm::Load => session.load::<Person>("doc-1").await.map(|_| ()),
                    Warm::LazilyLoad => {
                        let lazy = session.advanced().lazily().load::<Person>("doc-1");
                        lazy.value(&mut session).await.map(|_| ())
                    }
                }
            })
            .await?;
    }
    if create_version_2 {
        let previous = store.request_executor(None)?.cache().generation();
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("2"), "doc-1")?;
        session.save_changes().await?;
        wait_for_generation(&store, previous).await?;
    }
    let mut session = store.open_session()?;
    let requests = store
        .aggressively_cache_for(FIVE_MINUTES)
        .mode(mode)
        .run(async {
            let lazy = session.advanced().lazily().load::<Person>("doc-1");
            lazy.value(&mut session).await?;
            Ok(session.advanced().number_of_requests())
        })
        .await?;
    Ok(requests)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn when_do_not_track_changes_should_not_create_extra_request() -> TestResult {
    for warm in [Warm::Load, Warm::LazilyLoad] {
        let requests =
            aggressive_cache_test(warm, AggressiveCacheMode::DoNotTrackChanges, true).await?;
        assert_eq!(requests, 0);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn when_track_changes_and_change_should_create_extra_request() -> TestResult {
    for warm in [Warm::Load, Warm::LazilyLoad] {
        let requests = aggressive_cache_test(warm, AggressiveCacheMode::TrackChanges, true).await?;
        assert_eq!(requests, 1);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn when_track_changes_and_no_change_should_not_create_extra_request() -> TestResult {
    for warm in [Warm::Load, Warm::LazilyLoad] {
        let requests =
            aggressive_cache_test(warm, AggressiveCacheMode::TrackChanges, false).await?;
        assert_eq!(requests, 0);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazily_load_when_one_of_loaded_is_cached_and_not_modified_should_not_be_null() -> TestResult
{
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "TestObjs/cached", "cached").await?;
    store_person(&store, "TestObjs/notCached", "not cached").await?;
    store
        .aggressively_cache_for(FIVE_MINUTES)
        .run(async {
            let mut first = store.open_session()?;
            let lazy = first.advanced().lazily().load::<Person>("TestObjs/cached");
            lazy.value(&mut first).await?;
            let mut session = store.open_session()?;
            let cached = session
                .advanced()
                .lazily()
                .load::<Person>("TestObjs/cached");
            let not_cached = session
                .advanced()
                .lazily()
                .load::<Person>("TestObjs/notCached");
            not_cached.value(&mut session).await?;
            assert!(cached.value(&mut session).await?.is_some());
            Ok(())
        })
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazily_load_uses_the_not_found_cache_item() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store
        .aggressively_cache()
        .run(async {
            let mut first = store.open_session()?;
            let lazy = first.advanced().lazily().load::<Person>("NotExistDocId");
            lazy.value(&mut first).await?;
            let mut session = store.open_session()?;
            let lazy = session.advanced().lazily().load::<Person>("NotExistDocId");
            assert!(lazy.value(&mut session).await?.is_none());
            assert_eq!(session.advanced().number_of_requests(), 0);
            Ok(())
        })
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazily_load_when_query_for_not_found_not_modified_should_use_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let lazy = session.advanced().lazily().load::<Person>("NotExistDocId");
        lazy.value(&mut session).await?;
    }
    let executor = store.request_executor(None)?;
    let mut command = MultiGetCommand::new(
        &executor,
        vec![GetRequest::new("/docs").query("?&id=NotExistDocId")],
    );
    executor.execute(&mut command, None).await?;
    assert_eq!(command.into_result()[0].status_code, 304);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_and_direct_loads_share_cached_responses() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    store
        .aggressively_cache_for(FIVE_MINUTES)
        .mode(AggressiveCacheMode::DoNotTrackChanges)
        .run(async {
            let mut session = store.open_session()?;
            let lazy = session.advanced().lazily().load::<Person>("doc-1");
            lazy.value(&mut session).await?;
            let before = requests(&store)?;
            let doc = load_doc_1(&store).await?.expect("doc-1");
            assert_eq!(requests(&store)? - before, 0);
            assert_eq!(doc.read().name.as_deref(), Some("1"));
            Ok(())
        })
        .await?;

    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    store
        .aggressively_cache_for(FIVE_MINUTES)
        .mode(AggressiveCacheMode::DoNotTrackChanges)
        .run(async {
            load_doc_1(&store).await?;
            let before = requests(&store)?;
            let mut session = store.open_session()?;
            let lazy = session.advanced().lazily().load::<Person>("doc-1");
            let doc = lazy.value(&mut session).await?.expect("doc-1");
            assert_eq!(requests(&store)? - before, 0);
            assert_eq!(doc.read().name.as_deref(), Some("1"));
            Ok(())
        })
        .await?;
    Ok(())
}

async fn load_doc_1(store: &DocumentStore) -> ravendb_client::Result<Option<Doc<Person>>> {
    store.open_session()?.load::<Person>("doc-1").await
}

// --- AggressiveCacheWithLazyTest.ts -----------------------------------------------------------

async fn lazily_load(
    store: &DocumentStore,
    ids: &[&str],
) -> Result<i32, Box<dyn std::error::Error>> {
    let mut session = store.open_session()?;
    let count = store
        .aggressively_cache_for(FIVE_MINUTES)
        .run(async {
            let mut lazies: Vec<_> = ids
                .iter()
                .map(|id| session.advanced().lazily().load::<Person>(*id))
                .collect();
            let first = lazies.remove(0);
            first.value(&mut session).await?;
            Ok(session.advanced().number_of_requests())
        })
        .await?;
    Ok(count)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggressive_cache_with_lazy() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    assert_eq!(lazily_load(&store, &["doc-1"]).await?, 1);
    assert_eq!(lazily_load(&store, &["doc-1"]).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggressive_cache_with_lazy_mixed_mode() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    lazily_load(&store, &["doc-1", "doc-2"]).await?;
    assert_eq!(lazily_load(&store, &["doc-1"]).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggressive_cache_with_lazy_partly() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_person(&store, "doc-1", "1").await?;
    assert_eq!(lazily_load(&store, &["doc-1"]).await?, 1);
    assert_eq!(lazily_load(&store, &["doc-1"]).await?, 0);
    // doc-2 was never loaded, so the multi-get goes to the server.
    assert_eq!(lazily_load(&store, &["doc-1", "doc-2"]).await?, 1);
    Ok(())
}
