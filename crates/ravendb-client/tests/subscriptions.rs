//! Data subscriptions against a live server: the subscription API and workers over TCP.
//!
//! Ported from the MIT reference clients' tests (each test names its source):
//! - Node.js `test/Ported/Subscriptions/SubscriptionsBasicTest.ts` and Java
//!   `test/client/subscriptions/SubscriptionsBasicTest.java`;
//! - Node.js `RevisionsSubscriptionsTest.ts`, `SubscriptionWorkerDisposeTest.ts`,
//!   `SubscriptionsCompressionTest.ts` and `SecuredSubscriptionsBasicTest.ts`;
//! - Python `jvm_migrated_tests/issues_tests/test_ravenDB_11166.py` and
//!   `test_ravenDB_12257.py` (includes), `issue_tests/test_RavenDB_27689.py` (counter
//!   includes), `subscriptions_tests/test_closing_the_store.py` and
//!   `issue_tests/test_RDBC_948.py` (an unreachable URL);
//! - RavenDB 7.2: Node.js `test/Ported/Issues/RavenDB_27175.ts` (the worker's status) and
//!   `test/Ported/Subscriptions/RavenDB_25154_Subscriptions.ts` (batch sessions with
//!   `WritesAndReads`).
//!
//! Node's worker events become the future `run` returns (`error`, `end`) and the worker's
//! hooks; its `AsyncQueue`s become channels.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::operations::counters::{
    CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
};
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::operations::time_series::{
    AppendOperation, TimeSeriesBatchOperation, TimeSeriesOperation,
};
use ravendb_client::documents::session::OptimisticConcurrencyMode;
use ravendb_client::documents::subscriptions::{
    Revision, SubscriptionBatch, SubscriptionCreationOptions, SubscriptionOpeningStrategy,
    SubscriptionRun, SubscriptionTryout, SubscriptionUpdateOptions, SubscriptionWorker,
    SubscriptionWorkerOptions, SubscriptionWorkerState, SubscriptionWorkerStatus,
    TimeSeriesRangeType,
};
use ravendb_client::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::DeleteDatabasesOperation;
use ravendb_client::util::TimeValue;
use ravendb_test_driver::{CA_CERT_ENV, CLIENT_CERT_ENV, TestServer, URL_ENV};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// How long a test waits for a batch (the reference clients' `_reasonableWaitTime`).
const WAIT: Duration = Duration::from_secs(15);

// The driver throttles database creation and retries it when a fresh server answers 408.
use ravendb_test_driver::database;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    age: i32,
    #[serde(default)]
    count: i32,
}

impl User {
    fn aged(age: i32) -> Self {
        User {
            age,
            ..User::default()
        }
    }

    fn named(name: &str) -> Self {
        User {
            name: Some(name.to_owned()),
            ..User::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Address {
    #[serde(default)]
    street: String,
    #[serde(default)]
    zip_code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct PersonWithAddress {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    address: Address,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Person {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Dog {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    owner: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Product {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    supplier: String,
}

/// Worker options that retry quickly.
fn options(name: &str) -> SubscriptionWorkerOptions {
    SubscriptionWorkerOptions::new(name)
        .time_to_wait_before_connection_retry(Duration::from_millis(500))
        .max_erroneous_period(Duration::from_secs(3))
}

async fn put<T: Document>(store: &DocumentStore, documents: Vec<(&str, T)>) -> Result<()> {
    let mut session = store.open_session()?;
    for (id, document) in documents {
        session.store_with_id(document, id)?;
    }
    session.save_changes().await
}

async fn put_new<T: Document>(store: &DocumentStore, documents: Vec<T>) -> Result<()> {
    let mut session = store.open_session()?;
    for document in documents {
        session.store(document).await?;
    }
    session.save_changes().await
}

/// Runs `worker`, sending each item's id and value to the channel.
fn collect<T: Clone + Send + Sync + 'static>(
    worker: &SubscriptionWorker<T>,
) -> (UnboundedReceiver<(String, T)>, SubscriptionRun) {
    let (sender, receiver) = unbounded_channel();
    let run = worker.run(move |batch: SubscriptionBatch<T>| {
        let sender = sender.clone();
        async move {
            for item in batch.items() {
                let _ = sender.send((item.id().to_owned(), item.result()?.get()));
            }
            Ok::<(), Error>(())
        }
    });
    (receiver, run)
}

/// The next value, failing if the worker stops or nothing comes within [`WAIT`].
async fn next<T>(receiver: &mut UnboundedReceiver<T>, run: &mut SubscriptionRun) -> T {
    tokio::select! {
        value = receiver.recv() => value.expect("the batch processor is gone"),
        result = run => panic!("the worker stopped: {result:?}"),
        () = tokio::time::sleep(WAIT) => panic!("nothing arrived within {WAIT:?}"),
    }
}

/// The error that stops the worker.
async fn stopped(run: SubscriptionRun) -> Error {
    match tokio::time::timeout(WAIT, run).await {
        Ok(Err(error)) => error,
        Ok(Ok(())) => panic!("the worker stopped without an error"),
        Err(_) => panic!("the worker didn't stop within {WAIT:?}"),
    }
}

/// Waits until `condition` holds, for up to [`WAIT`].
async fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    condition()
}

fn fake_error() -> std::io::Error {
    std::io::Error::other("Fake exception")
}

// Node/Java SubscriptionsBasicTest: canDisableSubscriptionViaApi
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_disable_and_enable_a_subscription_through_the_api() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;

    subscriptions.disable(&name).await?;
    assert!(subscriptions.subscriptions(0, 10).await?[0].disabled);
    subscriptions.enable(&name).await?;
    assert!(!subscriptions.subscriptions(0, 10).await?[0].disabled);
    Ok(())
}

// Node/Java SubscriptionsBasicTest: can delete subscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_subscriptions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let first = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let second = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    assert_eq!(subscriptions.subscriptions(0, 5).await?.len(), 2);

    // The state too.
    let state = subscriptions.subscription_state(&first).await?;
    assert!(
        state
            .change_vector_for_next_batch_starting_point
            .is_none_or(|cv| cv.is_empty())
    );
    assert_eq!(state.subscription_name.as_deref(), Some(first.as_str()));
    assert_eq!(state.query.as_deref(), Some("from 'Users' as doc"));

    subscriptions.delete(first).await?;
    subscriptions.delete(second).await?;
    assert!(subscriptions.subscriptions(0, 5).await?.is_empty());
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should throw when opening no existing subscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn opening_a_missing_subscription_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let worker = store
        .subscriptions()
        .subscription_worker::<serde_json::Value>(options("1"))?;
    let run = worker.run(|_| async { Ok::<(), Error>(()) });
    let error = stopped(run).await;
    assert!(
        matches!(error, Error::SubscriptionDoesNotExist { .. }),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .starts_with("Subscription With Id '1' cannot be opened, because it does not exist."),
        "{error}"
    );
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should throw on attempt to open already opened subscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn opening_an_occupied_subscription_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    put_new(&store, vec![User::default()]).await?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;

    let second = store.subscriptions().subscription_worker::<User>(
        options(&name).strategy(SubscriptionOpeningStrategy::OpenIfFree),
    )?;
    let second_run = second.run(|_| async {
        panic!("We shouldn't get any data as subscription is occupied");
        #[allow(unreachable_code)]
        Ok::<(), Error>(())
    });
    let error = stopped(second_run).await;
    assert!(
        matches!(error, Error::SubscriptionInUse { .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!(
            "Subscription With Id '{name}' cannot be opened, because it's in use and the connection strategy is OpenIfFree"
        )
    );
    worker.close().await;
    run.await?;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should stream all documents after subscription creation
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn streams_all_documents_after_creation() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(
        &store,
        vec![
            ("users/1", User::aged(31)),
            ("users/12", User::aged(27)),
            ("users/3", User::aged(25)),
        ],
    )
    .await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;

    let (sender, mut received) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let sender = sender.clone();
        async move {
            for item in batch.items() {
                let age = item.raw_result()["Age"].as_i64();
                let _ = sender.send((item.id().to_owned(), age));
            }
            Ok::<(), Error>(())
        }
    });
    for (id, age) in [("users/1", 31), ("users/12", 27), ("users/3", 25)] {
        assert_eq!(
            next(&mut received, &mut run).await,
            (id.to_owned(), Some(age))
        );
    }
    worker.close().await;
    run.await?;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should send all new and modified docs
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn sends_new_and_modified_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    put(&store, vec![("users/1", User::named("James"))]).await?;
    let (mut received, mut run) = collect(&worker);

    let (_, user) = next(&mut received, &mut run).await;
    assert_eq!(user.name.as_deref(), Some("James"));
    put(&store, vec![("users/12", User::named("Adam"))]).await?;
    let (_, user) = next(&mut received, &mut run).await;
    assert_eq!(user.name.as_deref(), Some("Adam"));
    put(&store, vec![("users/1", User::named("David"))]).await?;
    let (_, user) = next(&mut received, &mut run).await;
    assert_eq!(user.name.as_deref(), Some("David"));
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should respect max doc count in batch
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn respects_max_docs_per_batch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_new(&store, (0..100).map(|_| Company::default()).collect()).await?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name).max_docs_per_batch(25))?;

    let (sender, mut sizes) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Company>| {
        let _ = sender.send(batch.number_of_items_in_batch());
        async { Ok::<(), Error>(()) }
    });
    let mut total = 0;
    while total < 100 {
        let size = next(&mut sizes, &mut run).await;
        assert!(size <= 25, "a batch of {size}");
        total += size;
    }
    assert_eq!(total, 100);
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should respect collection criteria
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn respects_the_collection() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for _ in 0..100 {
            session.store(Company::default()).await?;
            session.store(User::default()).await?;
        }
        session.save_changes().await?;
    }
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).max_docs_per_batch(31))?;
    let (mut received, mut run) = collect(&worker);
    for _ in 0..100 {
        let (id, _) = next(&mut received, &mut run).await;
        assert!(id.starts_with("users/"), "{id}");
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(500), received.recv())
            .await
            .is_err()
    );
    Ok(())
}

// Node/Java SubscriptionsBasicTest: will acknowledge empty batches
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn acknowledges_empty_batches() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    assert!(subscriptions.subscriptions(0, 10).await?.is_empty());
    let all = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let filtered = subscriptions
        .create(SubscriptionCreationOptions::new().query("from Users where Age < 0"))
        .await?;
    {
        let mut session = store.open_session()?;
        for _ in 0..500 {
            session.store_with_id(User::default(), "another/")?;
        }
        session.save_changes().await?;
    }

    let all_worker = subscriptions.subscription_worker::<User>(options(&all))?;
    let filtered_worker = subscriptions.subscription_worker::<User>(options(&filtered))?;
    let (sender, mut sizes) = unbounded_channel();
    let mut all_run = all_worker.run(move |batch: SubscriptionBatch<User>| {
        let _ = sender.send(batch.number_of_items_in_batch());
        async { Ok::<(), Error>(()) }
    });
    let filtered_batches = Arc::new(AtomicUsize::new(0));
    let counter = filtered_batches.clone();
    let filtered_run = filtered_worker.run(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        async { Ok::<(), Error>(()) }
    });
    let mut total = 0;
    while total < 500 {
        total += next(&mut sizes, &mut all_run).await;
    }
    assert_eq!(filtered_batches.load(Ordering::SeqCst), 0);
    filtered_worker.close().await;
    filtered_run.await?;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: can release subscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_release_a_subscription() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let open_if_free = options(&name).strategy(SubscriptionOpeningStrategy::OpenIfFree);

    let first = subscriptions.subscription_worker::<User>(open_if_free.clone())?;
    let (mut received, mut first_run) = collect(&first);
    put_new(&store, vec![User::default()]).await?;
    next(&mut received, &mut first_run).await;

    let throwing = subscriptions.subscription_worker::<User>(open_if_free)?;
    let error = stopped(throwing.run(|_| async { Ok::<(), Error>(()) })).await;
    assert!(
        matches!(error, Error::SubscriptionInUse { .. }),
        "{error:?}"
    );

    subscriptions.drop_connection(&name).await?;
    let error = stopped(first_run).await;
    assert!(
        matches!(error, Error::SubscriptionClosed { .. }),
        "{error:?}"
    );

    let not_throwing = subscriptions.subscription_worker::<User>(
        options(&name)
            .strategy(SubscriptionOpeningStrategy::WaitForFree)
            .time_to_wait_before_connection_retry(Duration::from_secs(1)),
    )?;
    let (mut received, mut run) = collect(&not_throwing);
    put_new(&store, vec![User::default()]).await?;
    next(&mut received, &mut run).await;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: should pull documents after bulk insert
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn pulls_documents_after_bulk_insert() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let mut bulk = store.bulk_insert()?;
    for _ in 0..3 {
        bulk.store(&User::default()).await?;
    }
    bulk.finish().await?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;
    next(&mut received, &mut run).await;
    Ok(())
}

// Java SubscriptionsBasicTest: shouldStopPullingDocsAndCloseSubscriptionOnSubscriberErrorByDefault
// (disabled there for RavenDB-15919, which is about the change vector; the error is checked here).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn subscriber_errors_stop_the_worker() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<serde_json::Value>(options(&name))?;
    put_new(&store, vec![User::default()]).await?;
    let run = worker.run(|_| async { Err::<(), _>(fake_error()) });
    let error = stopped(run).await;
    let Error::SubscriberError {
        message, source, ..
    } = &error
    else {
        panic!("expected a subscriber error, got {error:?}");
    };
    assert_eq!(
        message,
        &format!("Subscriber threw an exception in subscription '{name}'")
    );
    assert_eq!(
        source.as_ref().map(ToString::to_string).as_deref(),
        Some("Fake exception")
    );
    Ok(())
}

// Node/Java SubscriptionsBasicTest: can set to ignore subscriber errors
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_ignore_subscriber_errors() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).ignore_subscriber_errors(true))?;
    put_new(&store, vec![User::default()]).await?;
    put_new(&store, vec![User::default()]).await?;

    let (sender, mut received) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        for item in batch.items() {
            let _ = sender.send(item.id().to_owned());
        }
        async { Err::<(), _>(fake_error()) }
    });
    next(&mut received, &mut run).await;
    next(&mut received, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: RavenDB-3452 should stop pulling docs if released
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stops_pulling_when_the_connection_is_dropped() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<User>(
        options(&name).time_to_wait_before_connection_retry(Duration::from_secs(1)),
    )?;
    put(
        &store,
        vec![("users/1", User::default()), ("users/12", User::default())],
    )
    .await?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;
    next(&mut received, &mut run).await;

    store.subscriptions().drop_connection(&name).await?;
    let error = stopped(run).await;
    assert!(
        matches!(error, Error::SubscriptionClosed { .. }),
        "{error:?}"
    );

    put(
        &store,
        vec![("users/3", User::default()), ("users/4", User::default())],
    )
    .await?;
    let after = tokio::time::timeout(Duration::from_millis(50), received.recv()).await;
    assert!(matches!(after, Err(_) | Ok(None)), "{after:?}");
    Ok(())
}

// SubscriptionWorkerOptions.CloseWhenNoDocsLeft (C# behavior): the worker stops once the
// subscription has sent every document
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn workers_can_stop_when_no_documents_are_left() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("users/1", User::default())]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).close_when_no_docs_left(true))?;
    let (mut received, mut run) = collect(&worker);
    assert_eq!(next(&mut received, &mut run).await.0, "users/1");
    let error = stopped(run).await;
    assert!(
        matches!(
            error,
            Error::SubscriptionClosed {
                no_docs_left: true,
                can_reconnect: false,
                ..
            }
        ),
        "{error:?}"
    );
    Ok(())
}

// Node/Java SubscriptionsBasicTest: RavenDB-3453 should deserialize the whole documents after
// typed subscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deserializes_whole_typed_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    put(
        &store,
        vec![
            ("users/1", User::aged(31)),
            ("users/12", User::aged(27)),
            ("users/3", User::aged(25)),
        ],
    )
    .await?;
    let (mut received, mut run) = collect(&worker);
    for (id, age) in [("users/1", 31), ("users/12", 27), ("users/3", 25)] {
        let (_, user) = next(&mut received, &mut run).await;
        assert_eq!(user.id.as_deref(), Some(id));
        assert_eq!(user.age, age);
    }
    Ok(())
}

// Node/Java SubscriptionsBasicTest: disposing one subscription should not affect on
// notifications of others
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn closing_one_worker_does_not_affect_others() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let first = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let second = subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    put(
        &store,
        vec![("users/1", User::default()), ("users/2", User::default())],
    )
    .await?;
    let first = subscriptions.subscription_worker::<User>(options(&first))?;
    let (mut first_received, mut first_run) = collect(&first);
    let second = subscriptions.subscription_worker::<User>(options(&second))?;
    let (mut second_received, mut second_run) = collect(&second);
    for id in ["users/1", "users/2"] {
        assert_eq!(next(&mut first_received, &mut first_run).await.0, id);
    }
    for id in ["users/1", "users/2"] {
        assert_eq!(next(&mut second_received, &mut second_run).await.0, id);
    }

    first.close().await;
    first_run.await?;
    put(
        &store,
        vec![("users/3", User::default()), ("users/4", User::default())],
    )
    .await?;
    for id in ["users/3", "users/4"] {
        assert_eq!(next(&mut second_received, &mut second_run).await.0, id);
    }
    Ok(())
}

// Node/Java SubscriptionsBasicTest: canUpdateSubscriptionByName
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_a_subscription_by_name() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created"),
        )
        .await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 1);
    let state = &states[0];
    assert_eq!(state.subscription_name.as_deref(), Some("Created"));
    assert_eq!(state.query.as_deref(), Some("from Users"));

    let new_query = "from Users where Age > 18";
    let updated = subscriptions
        .update(SubscriptionUpdateOptions::new(name).query(new_query))
        .await?;
    assert_eq!(updated, "Created");
    let new_states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(new_states.len(), 1);
    assert_eq!(new_states[0].subscription_name, state.subscription_name);
    assert_eq!(new_states[0].query.as_deref(), Some(new_query));
    assert_eq!(new_states[0].subscription_id, state.subscription_id);
    Ok(())
}

// Node/Java SubscriptionsBasicTest: canUpdateSubscriptionById
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_a_subscription_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created"),
        )
        .await?;
    let state = subscriptions.subscriptions(0, 5).await?.remove(0);

    let new_query = "from Users where Age > 18";
    subscriptions
        .update(SubscriptionUpdateOptions::with_id(state.subscription_id).query(new_query))
        .await?;
    let new_states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(new_states.len(), 1);
    assert_eq!(new_states[0].subscription_name, state.subscription_name);
    assert_eq!(new_states[0].query.as_deref(), Some(new_query));
    assert_eq!(new_states[0].subscription_id, state.subscription_id);
    Ok(())
}

// Node/Java SubscriptionsBasicTest: updateNonExistentSubscriptionShouldThrow
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn updating_a_missing_subscription_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();

    let error = subscriptions
        .update(SubscriptionUpdateOptions::new("Update"))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::SubscriptionDoesNotExist { .. }),
        "{error:?}"
    );
    let mut with_id = SubscriptionUpdateOptions::new("Update");
    with_id.id = Some(322);
    let error = subscriptions.update(with_id).await.unwrap_err();
    assert!(
        matches!(error, Error::SubscriptionDoesNotExist { .. }),
        "{error:?}"
    );

    let name = subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created"),
        )
        .await?;
    let mut wrong_id = SubscriptionUpdateOptions::new(name);
    wrong_id.id = Some(322);
    let error = subscriptions.update(wrong_id).await.unwrap_err();
    assert!(
        matches!(error, Error::SubscriptionDoesNotExist { .. }),
        "{error:?}"
    );
    Ok(())
}

// Node/Java SubscriptionsBasicTest: updateSubscriptionShouldReturnNotModified
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_update_without_changes_keeps_the_subscription() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created"),
        )
        .await?;
    let state = subscriptions.subscriptions(0, 5).await?.remove(0);

    let name = subscriptions
        .update(SubscriptionUpdateOptions::new("Created").query("from Users"))
        .await?;
    assert_eq!(name, "Created");
    let new_states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(new_states.len(), 1);
    assert_eq!(new_states[0].subscription_name, state.subscription_name);
    assert_eq!(new_states[0].query, state.query);
    assert_eq!(new_states[0].subscription_id, state.subscription_id);
    Ok(())
}

// Node SubscriptionsBasicTest: subscriptionLongName
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn long_subscription_names_are_rejected() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let error = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new().name("a".repeat(2266)))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::SubscriptionName { .. }), "{error:?}");
    Ok(())
}

// Node SubscriptionsBasicTest: shouldRespectStartsWithCriteria
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn respects_starts_with_criteria() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for i in 0..100 {
            let prefix = if i % 2 == 0 {
                "users/"
            } else {
                "users/favorite/"
            };
            session.store_with_id(User::default(), prefix)?;
        }
        session.save_changes().await?;
    }
    let name = store
        .subscriptions()
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users as u where startsWith(id(u), 'users/favorite/')"),
        )
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).max_docs_per_batch(15))?;
    let (mut received, mut run) = collect(&worker);
    for _ in 0..50 {
        let (id, _) = next(&mut received, &mut run).await;
        assert!(id.starts_with("users/favorite/"), "{id}");
    }
    Ok(())
}

// Node SubscriptionsBasicTest: canUpdateSubscriptionPinToMentorNodeByName
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_pin_to_mentor_node() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created")
                .mentor_node("A"),
        )
        .await?;
    let state = subscriptions.subscriptions(0, 5).await?.remove(0);
    assert_eq!(state.mentor_node.as_deref(), Some("A"));
    assert!(!state.pin_to_mentor_node);

    subscriptions
        .update(SubscriptionUpdateOptions::new(name).pin_to_mentor_node(true))
        .await?;
    let new_states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(new_states.len(), 1);
    assert_eq!(new_states[0].subscription_id, state.subscription_id);
    assert!(new_states[0].pin_to_mentor_node);
    Ok(())
}

// Node SubscriptionsBasicTest: canUpdateDisabledByName
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_disabled() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .query("from Users")
                .name("Created"),
        )
        .await?;
    let state = subscriptions.subscriptions(0, 5).await?.remove(0);
    assert!(!state.disabled);

    subscriptions
        .update(SubscriptionUpdateOptions::new(name).disabled(true))
        .await?;
    let new_states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(new_states.len(), 1);
    assert_eq!(new_states[0].subscription_id, state.subscription_id);
    assert!(new_states[0].disabled);
    Ok(())
}

// Node SubscriptionsBasicTest: canCreateByUpdateSubscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_a_subscription_by_updating_it() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    let mut query = "from Users".to_owned();
    let mut name = "Created".to_owned();
    let mut id = 1000;
    assert!(subscriptions.subscriptions(0, 5).await?.is_empty());

    subscriptions
        .update(
            SubscriptionUpdateOptions::new(&name)
                .query(&query)
                .create_new(true),
        )
        .await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].subscription_name.as_deref(), Some(name.as_str()));
    assert_eq!(states[0].query.as_deref(), Some(query.as_str()));

    subscriptions
        .update(
            SubscriptionUpdateOptions::with_id(id)
                .query(&query)
                .create_new(true),
        )
        .await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 2);
    let state = states
        .iter()
        .find(|s| s.subscription_name.as_deref() == Some(id.to_string().as_str()))
        .expect("the subscription named after its id");
    assert_eq!(state.query.as_deref(), Some(query.as_str()));
    assert_eq!(state.subscription_id, id);

    id += 1;
    name.push_str("New");
    let mut options = SubscriptionUpdateOptions::new(&name)
        .query(&query)
        .create_new(true);
    options.id = Some(id);
    subscriptions.update(options).await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 3);
    let state = states
        .iter()
        .find(|s| s.subscription_name.as_deref() == Some(name.as_str()))
        .expect("the new subscription");
    assert_eq!(state.query.as_deref(), Some(query.as_str()));
    assert_eq!(state.subscription_id, id);

    let old_id = id;
    id += 1;
    query.push_str(" where Age > 322");
    let mut options = SubscriptionUpdateOptions::new(&name)
        .query(&query)
        .create_new(true);
    options.id = Some(id);
    subscriptions.update(options).await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 3);
    let state = states
        .iter()
        .find(|s| s.subscription_name.as_deref() == Some(name.as_str()))
        .expect("the updated subscription");
    assert_eq!(state.query.as_deref(), Some(query.as_str()));
    assert_eq!(state.subscription_id, old_id);
    Ok(())
}

// Node SubscriptionsBasicTest: canCreateDisabledSubscriptionByUpdateSubscriptionAndThenUpdate
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_a_disabled_subscription_by_updating_it() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    subscriptions
        .update(
            SubscriptionUpdateOptions::new("Created")
                .query("from Users")
                .disabled(true)
                .create_new(true),
        )
        .await?;
    let states = subscriptions.subscriptions(0, 5).await?;
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].subscription_name.as_deref(), Some("Created"));
    assert_eq!(states[0].query.as_deref(), Some("from Users"));
    assert!(states[0].disabled);
    Ok(())
}

// Python test_ravenDB_11166: can use subscription with includes
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_hold_the_included_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Person {
                name: "Arava".into(),
                ..Person::default()
            },
            "people/1",
        )?;
        session
            .store(Dog {
                name: "Oscar".into(),
                owner: "people/1".into(),
                ..Dog::default()
            })
            .await?;
        session.save_changes().await?;
    }
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Dogs include Owner"))
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let sender = sender.clone();
        async move {
            assert!(batch.number_of_items_in_batch() > 0);
            let mut session = batch.open_session()?;
            for item in batch.items() {
                let owner = item.result()?.read().owner.clone();
                let person = session.load::<Person>(owner).await?.expect("the owner");
                assert_eq!(person.read().name, "Arava");
                let dog = session.load::<Dog>(item.id()).await?.expect("the dog");
                assert!(dog.ptr_eq(item.result()?));
                assert_eq!(session.advanced().number_of_requests(), 0);
            }
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    Ok(())
}

// Python test_ravenDB_12257: can use subscription includes via strongly typed api
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn includes_from_the_include_builder() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(
        &store,
        vec![
            ("categories/1", Company::default()),
            ("suppliers/1", Company::default()),
        ],
    )
    .await?;
    put(
        &store,
        vec![(
            "products/1",
            Product {
                category: "categories/1".into(),
                supplier: "suppliers/1".into(),
                ..Product::default()
            },
        )],
    )
    .await?;
    let name = store
        .subscriptions()
        .create_for::<Product>(SubscriptionCreationOptions::new().includes(|builder| {
            builder
                .include_documents("Category")
                .include_documents("Supplier")
        }))
        .await?;
    let state = store.subscriptions().subscription_state(&name).await?;
    assert_eq!(
        state.query.as_deref(),
        Some("from 'Products' as doc\ninclude doc.Category,doc.Supplier")
    );
    let worker = store
        .subscriptions()
        .subscription_worker::<Product>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Product>| {
        let sender = sender.clone();
        async move {
            let mut session = batch.open_session()?;
            for item in batch.items() {
                let product = item.result()?.get();
                assert!(session.load::<Company>(product.category).await?.is_some());
                assert!(session.load::<Company>(product.supplier).await?.is_some());
                let loaded = session
                    .load::<Product>(item.id())
                    .await?
                    .expect("the product");
                assert!(loaded.ptr_eq(item.result()?));
                assert_eq!(session.advanced().number_of_requests(), 0);
            }
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    Ok(())
}

// Python test_RavenDB_27689: can create subscription with include documents and counters. The
// counters are read from the batch, and from a session opened from it without a request.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batches_carry_the_included_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("people/1", Person::default())]).await?;
    put(
        &store,
        vec![(
            "dogs/1",
            Dog {
                owner: "people/1".into(),
                ..Dog::default()
            },
        )],
    )
    .await?;
    store
        .operations()
        .send(CounterBatchOperation::new(CounterBatch::new(vec![
            DocumentCountersOperation::new(
                "dogs/1",
                vec![
                    CounterOperation::increment("Pros", 3),
                    CounterOperation::increment("Cons", 1),
                ],
            ),
        ])))
        .await?;
    let name = store
        .subscriptions()
        .create_for::<Dog>(SubscriptionCreationOptions::new().includes(|builder| {
            builder
                .include_documents("Owner")
                .include_counters(["Pros", "Cons"])
        }))
        .await?;
    let query = store
        .subscriptions()
        .subscription_state(&name)
        .await?
        .query
        .unwrap_or_default();
    assert_eq!(query.matches("include ").count(), 1, "{query}");

    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut batches) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let _ = sender.send(batch);
        async { Ok::<(), Error>(()) }
    });
    let batch = next(&mut batches, &mut run).await;
    assert!(
        batch
            .includes()
            .iter()
            .any(|includes| includes.contains_key("people/1"))
    );
    let includes = &batch.counter_includes()[0];
    let counters = includes.counters["dogs/1"]
        .as_array()
        .expect("the counters");
    let total = |name: &str| {
        counters
            .iter()
            .find(|c| c["CounterName"] == name)
            .and_then(|c| c["TotalValue"].as_i64())
    };
    assert_eq!(total("Pros"), Some(3));
    assert_eq!(total("Cons"), Some(1));
    assert_eq!(includes.included_counter_names["dogs/1"].len(), 2);
    let mut session = batch.open_session()?;
    let dog = session.load::<Dog>("dogs/1").await?.expect("the dog");
    let owner = dog.read().owner.clone();
    assert!(session.load::<Person>(owner).await?.is_some());
    // The session holds the included counters too.
    assert_eq!(session.counters_for("dogs/1").get("Pros").await?, Some(3));
    assert_eq!(session.counters_for("dogs/1").get("Cons").await?, Some(1));
    assert_eq!(session.advanced().number_of_requests(), 0);
    Ok(())
}

// Node/Java SubscriptionsBasicTest: canCreateSubscriptionWithIncludeTimeSeries_LastRangeByTime.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batches_carry_the_included_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new().includes(|builder| {
            builder.include_time_series(
                "StockPrice",
                TimeSeriesRangeType::Last,
                TimeValue::from_months(1),
            )
        }))
        .await?;
    put(
        &store,
        vec![(
            "companies/1",
            Company {
                name: Some("HR".into()),
                ..Company::default()
            },
        )],
    )
    .await?;
    let now = chrono::Utc::now();
    let mut operation = TimeSeriesOperation::new("StockPrice");
    operation.append(AppendOperation::new(now, vec![10.0]));
    store
        .operations()
        .send(TimeSeriesBatchOperation::new("companies/1", operation))
        .await?;

    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name))?;
    let (sender, mut batches) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Company>| {
        let _ = sender.send(batch);
        async { Ok::<(), Error>(()) }
    });
    // The first batch may come before the time series is appended.
    loop {
        let batch = next(&mut batches, &mut run).await;
        let entries = batch
            .time_series_includes()
            .iter()
            .filter_map(|includes| includes.get("companies/1"))
            .filter_map(|series| series.get("StockPrice"))
            .filter_map(|ranges| ranges.as_array())
            .flatten()
            .filter_map(|range| range["Entries"].as_array())
            .flatten()
            .count();
        if entries == 1 {
            // A session opened from the batch reads the included entries without a request.
            // The server keeps timestamps to the millisecond.
            let at =
                chrono::DurationRound::duration_trunc(now, chrono::TimeDelta::milliseconds(1))?;
            let mut session = batch.open_session()?;
            let read = session
                .time_series_for("companies/1", "StockPrice")?
                .get()
                .from(at)
                .to(at)
                .await?
                .expect("the time series");
            assert_eq!(read.len(), 1);
            assert_eq!(read[0].values, [10.0]);
            assert_eq!(session.advanced().number_of_requests(), 0);
            break;
        }
    }
    Ok(())
}

/// Gives a counter of `document` a value.
async fn increment(store: &DocumentStore, document: &str, counters: &[(&str, i64)]) -> Result<()> {
    store
        .operations()
        .send(CounterBatchOperation::new(CounterBatch::new(vec![
            DocumentCountersOperation::new(
                document,
                counters
                    .iter()
                    .map(|(name, delta)| CounterOperation::increment(*name, *delta))
                    .collect(),
            ),
        ])))
        .await?;
    Ok(())
}

// SubscriptionBatch.LoadDataToSession (C# behavior): with every counter included
// (`counters()`), a batch session knows all the counters of the batch's documents, so it
// also knows which ones don't exist, all without a request.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_hold_every_included_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(
        &store,
        vec![("dogs/1", Dog::default()), ("dogs/2", Dog::default())],
    )
    .await?;
    increment(&store, "dogs/1", &[("Pros", 3), ("Cons", 1)]).await?;
    increment(&store, "dogs/2", &[("Pros", 7)]).await?;
    let name = store
        .subscriptions()
        .create_for::<Dog>(
            SubscriptionCreationOptions::new().includes(|builder| builder.include_all_counters()),
        )
        .await?;
    assert_eq!(
        store
            .subscriptions()
            .subscription_state(&name)
            .await?
            .query
            .as_deref(),
        Some("from 'Dogs' as doc\ninclude counters()")
    );

    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let sender = sender.clone();
        async move {
            assert_eq!(batch.number_of_items_in_batch(), 2);
            let mut session = batch.open_session()?;
            let first = session.counters_for("dogs/1").get_all().await?;
            assert_eq!(first.len(), 2, "{first:?}");
            assert_eq!(first["Pros"], Some(3));
            assert_eq!(first["Cons"], Some(1));
            assert_eq!(session.counters_for("dogs/1").get("Pros").await?, Some(3));
            // Every counter is known, so a missing one needs no request either.
            assert_eq!(session.counters_for("dogs/1").get("Missing").await?, None);
            // The same through the tracked document.
            let dog = session.load::<Dog>("dogs/2").await?.expect("the dog");
            let second = session.counters_for_entity(&dog).get_all().await?;
            assert_eq!(second.len(), 1, "{second:?}");
            assert_eq!(second["Pros"], Some(7));
            assert_eq!(session.advanced().number_of_requests(), 0);
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// SubscriptionBatch.LoadDataToSession (C# behavior): a counter the subscription includes by
// name and the document doesn't have is registered as missing, so asking for it makes no
// request; a counter the subscription doesn't include does.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_know_the_missing_included_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("dogs/1", Dog::default())]).await?;
    increment(&store, "dogs/1", &[("Pros", 3), ("Other", 5)]).await?;
    let name = store
        .subscriptions()
        .create_for::<Dog>(
            SubscriptionCreationOptions::new()
                .includes(|builder| builder.include_counters(["Pros", "Cons"])),
        )
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let sender = sender.clone();
        async move {
            let mut session = batch.open_session()?;
            assert_eq!(session.counters_for("dogs/1").get("Pros").await?, Some(3));
            assert_eq!(session.counters_for("dogs/1").get("Cons").await?, None);
            assert_eq!(session.advanced().number_of_requests(), 0);
            // Not included: the session asks the server.
            assert_eq!(session.counters_for("dogs/1").get("Other").await?, Some(5));
            assert_eq!(session.advanced().number_of_requests(), 1);
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// SubscriptionBatch.LoadDataToSession (C# behavior): one session holds the batch's included
// documents, counters and time series together.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_hold_documents_counters_and_time_series_together() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("people/1", Person::default())]).await?;
    put(
        &store,
        vec![(
            "dogs/1",
            Dog {
                owner: "people/1".into(),
                ..Dog::default()
            },
        )],
    )
    .await?;
    increment(&store, "dogs/1", &[("Walks", 12)]).await?;
    let now = chrono::Utc::now();
    let mut operation = TimeSeriesOperation::new("Weight");
    operation.append(AppendOperation::new(
        now - chrono::TimeDelta::minutes(2),
        vec![8.5],
    ));
    operation.append(AppendOperation::new(
        now - chrono::TimeDelta::minutes(1),
        vec![8.7],
    ));
    store
        .operations()
        .send(TimeSeriesBatchOperation::new("dogs/1", operation))
        .await?;
    let name = store
        .subscriptions()
        .create_for::<Dog>(SubscriptionCreationOptions::new().includes(|builder| {
            builder
                .include_documents("Owner")
                .include_counter("Walks")
                .include_time_series("Weight", TimeSeriesRangeType::Last, TimeValue::from_days(1))
        }))
        .await?;

    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let sender = sender.clone();
        async move {
            assert_eq!(batch.number_of_includes(), 1);
            assert_eq!(batch.counter_includes().len(), 1);
            assert_eq!(batch.time_series_includes().len(), 1);
            let mut session = batch.open_session()?;
            let dog = session.load::<Dog>("dogs/1").await?.expect("the dog");
            assert!(dog.ptr_eq(batch.items()[0].result()?));
            let owner = dog.read().owner.clone();
            assert!(session.load::<Person>(owner).await?.is_some());
            assert_eq!(session.counters_for("dogs/1").get("Walks").await?, Some(12));
            // The included range is the series' last day.
            let entries = session
                .time_series_for("dogs/1", "Weight")?
                .get()
                .from(now - chrono::TimeDelta::minutes(3))
                .to(now)
                .await?
                .expect("the time series");
            let values: Vec<f64> = entries.iter().map(|entry| entry.values[0]).collect();
            assert_eq!(values, [8.5, 8.7]);
            assert_eq!(session.advanced().number_of_requests(), 0);
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// SubscriptionBatch.LoadDataToSession (C# behavior): a session that doesn't track gets
// nothing from the batch, so it asks the server.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_without_tracking_hold_nothing() -> TestResult {
    use ravendb_client::documents::session::SessionOptions;

    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("dogs/1", Dog::default())]).await?;
    increment(&store, "dogs/1", &[("Pros", 3)]).await?;
    let name = store
        .subscriptions()
        .create_for::<Dog>(
            SubscriptionCreationOptions::new().includes(|builder| builder.include_all_counters()),
        )
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Dog>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Dog>| {
        let sender = sender.clone();
        async move {
            let mut session = batch.open_session_with(SessionOptions::new().no_tracking(true))?;
            let dog = session.load::<Dog>("dogs/1").await?.expect("the dog");
            assert!(!dog.ptr_eq(batch.items()[0].result()?));
            assert_eq!(session.advanced().number_of_requests(), 1);
            assert_eq!(session.counters_for("dogs/1").get("Pros").await?, Some(3));
            assert_eq!(session.advanced().number_of_requests(), 2);
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// SubscriptionWorker.SetLocalRequestExecutor (C# behavior): the store's request events are
// registered on the executor of the batch sessions, so their requests raise them. Here the
// events are registered on each executor through `on_request_executor_created`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_raise_the_request_events_of_the_store() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let executors = Arc::new(AtomicUsize::new(0));
    let (seen, created) = (requests.clone(), executors.clone());
    let _registration = store.on_request_executor_created(move |executor| {
        created.fetch_add(1, Ordering::SeqCst);
        let seen = seen.clone();
        // Dropping the handle keeps the handler.
        let _ = executor.on_before_request(move |args| {
            seen.lock().unwrap().push(args.url.to_owned());
        });
    });
    put(&store, vec![("users/1", User::default())]).await?;
    assert_eq!(executors.load(Ordering::SeqCst), 1);
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let sender = sender.clone();
        async move {
            let mut session = batch.open_session()?;
            assert!(session.load::<User>("users/not-there").await?.is_none());
            assert_eq!(session.advanced().number_of_requests(), 1);
            let _ = sender.send(());
            Ok::<(), Error>(())
        }
    });
    next(&mut done, &mut run).await;
    // The worker's executor went through the handler, and so did the session's request.
    assert_eq!(executors.load(Ordering::SeqCst), 2);
    let loads = requests
        .lock()
        .unwrap()
        .iter()
        .filter(|url| url.contains("users%2Fnot-there"))
        .count();
    assert_eq!(loads, 1, "{:?}", requests.lock().unwrap());
    worker.close().await;
    run.await?;
    Ok(())
}

/// `POST /databases/{db}/subscriptions/try?pageSize=…` with a [`SubscriptionTryout`] as its
/// body: the server endpoint the DTO is for. No client has a command for it (the C# type is
/// internal), so the test brings its own.
struct TrySubscriptionCommand {
    tryout: SubscriptionTryout,
    response: Option<Vec<u8>>,
}

impl RavenCommand for TrySubscriptionCommand {
    type Result = Option<Vec<u8>>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/subscriptions/try?pageSize=10",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&self.tryout)?))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.response = response.map(<[u8]>::to_vec);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.response
    }
}

// SubscriptionTryout (C# DTO): the server reads it as this client writes it, and answers
// with the documents the subscription would send.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_server_accepts_a_subscription_tryout() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(
        &store,
        vec![("users/1", User::aged(31)), ("users/2", User::aged(12))],
    )
    .await?;
    let executor = store.request_executor(None)?;
    let try_out = |tryout: SubscriptionTryout| {
        let executor = executor.clone();
        async move {
            let mut command = TrySubscriptionCommand {
                tryout,
                response: None,
            };
            executor.execute(&mut command, None).await?;
            let body = command.into_result().expect("a response");
            let json: serde_json::Value = serde_json::from_slice(&body)?;
            let ids: Vec<String> = json["Results"]
                .as_array()
                .expect("the results")
                .iter()
                .map(|document| {
                    document["@metadata"]["@id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                })
                .collect();
            Ok::<_, Box<dyn std::error::Error>>(ids)
        }
    };
    let adults = try_out(SubscriptionTryout::new("from Users where Age > 18")).await?;
    assert_eq!(adults, ["users/1"]);
    // From the last document on, nothing is left to send.
    let none = try_out(SubscriptionTryout::new("from Users").change_vector("LastDocument")).await?;
    assert!(none.is_empty(), "{none:?}");
    // Nothing was created.
    assert!(store.subscriptions().subscriptions(0, 10).await?.is_empty());
    Ok(())
}

// Node/Java SubscriptionsBasicTest: canGetSubscriptionsFromDatabase
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_subscriptions_from_the_database() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let subscriptions = store.subscriptions();
    assert!(subscriptions.subscriptions(0, 10).await?.is_empty());
    subscriptions
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let states = subscriptions.subscriptions(0, 10).await?;
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].query.as_deref(), Some("from 'Users' as doc"));

    let name = states[0].subscription_name.clone().unwrap_or_default();
    let worker = subscriptions.subscription_worker::<User>(options(&name))?;
    put_new(&store, vec![User::default()]).await?;
    let (sender, mut sizes) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let _ = sender.send(batch.number_of_items_in_batch());
        async { Ok::<(), Error>(()) }
    });
    assert_eq!(next(&mut sizes, &mut run).await, 1);
    Ok(())
}

// Node SubscriptionsBasicTest: subscriptionsBatchSizeShouldIgnoreSkippedItems (with loads in
// place of the query)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_save_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Users where Count > 0"))
        .await?;
    let ids: Vec<String> = (1..=10).map(|i| format!("users/{i}")).collect();
    put(
        &store,
        ids.iter()
            .map(|id| {
                (
                    id.as_str(),
                    User {
                        count: 1,
                        ..User::default()
                    },
                )
            })
            .collect(),
    )
    .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).max_docs_per_batch(2))?;
    let run = worker.run(|batch: SubscriptionBatch<User>| async move {
        let mut session = batch.open_session()?;
        for item in batch.items() {
            item.result()?.write().count -= 1;
        }
        session.save_changes().await
    });

    let mut remaining = usize::MAX;
    let deadline = tokio::time::Instant::now() + WAIT;
    while remaining > 0 && tokio::time::Instant::now() < deadline {
        let mut session = store.open_session()?;
        let users = session.load_many::<User, _, _>(&ids).await?;
        remaining = users
            .values()
            .flatten()
            .filter(|user| user.read().count > 0)
            .count();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(remaining, 0);
    worker.close().await;
    run.await?;
    Ok(())
}

// Node SubscriptionsBasicTest: canUseNestedPropertiesInSubscriptionCriteria
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn nested_properties_in_the_criteria() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for i in 0..10 {
            session
                .store(PersonWithAddress {
                    address: Address {
                        street: "1st Street".into(),
                        zip_code: if i % 2 == 0 { "999" } else { "12345" }.into(),
                    },
                    ..PersonWithAddress::default()
                })
                .await?;
            session
                .store(PersonWithAddress {
                    address: Address {
                        street: "2nd Street".into(),
                        zip_code: "12345".into(),
                    },
                    ..PersonWithAddress::default()
                })
                .await?;
            session.store(Company::default()).await?;
        }
        session.save_changes().await?;
    }
    store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query(
            "from PersonWithAddresses where Address.Street = '1st Street' and Address.ZipCode != '999'",
        ))
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<PersonWithAddress>(options(&name).max_docs_per_batch(5))?;
    let (mut received, mut run) = collect(&worker);
    for _ in 0..5 {
        let (_, person) = next(&mut received, &mut run).await;
        assert_eq!(person.address.street, "1st Street");
        assert_eq!(person.address.zip_code, "12345");
    }
    Ok(())
}

// Node SubscriptionsBasicTest: shouldIncrementFailingTests (a session in place of bulk insert)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn failing_batches_are_acknowledged_when_errors_are_ignored() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let count = 50;
    put(
        &store,
        (0..count)
            .map(|i| {
                (
                    "companies/",
                    Company {
                        name: Some(format!("Something Inc. #{i}")),
                        ..Company::default()
                    },
                )
            })
            .collect(),
    )
    .await?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<Company>(
        options(&name)
            .max_docs_per_batch(1)
            .ignore_subscriber_errors(true),
    )?;
    let acknowledged = Arc::new(AtomicUsize::new(0));
    let last_change_vector = Arc::new(std::sync::Mutex::new(None));
    let (counter, last) = (acknowledged.clone(), last_change_vector.clone());
    let _registration = worker.on_after_acknowledgment(move |batch: SubscriptionBatch<Company>| {
        counter.fetch_add(batch.number_of_items_in_batch(), Ordering::SeqCst);
        *last.lock().unwrap() = batch.last_sent_change_vector_in_batch().map(str::to_owned);
        async {}
    });
    let run = worker.run(|_| async { Err::<(), _>(fake_error()) });
    assert!(wait_until(|| acknowledged.load(Ordering::SeqCst) >= count).await);

    let last = last_change_vector.lock().unwrap().clone();
    assert!(last.is_some());
    let state = store.subscriptions().subscription_state(&name).await?;
    assert_eq!(state.change_vector_for_next_batch_starting_point, last);
    worker.close().await;
    run.await?;
    Ok(())
}

// Node SubscriptionsBasicTest: afterAcknowledgment async handler sees the batch until its
// promise settles
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_acknowledgment_handlers_see_the_batch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_new(&store, vec![User::named("John")]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (sender, mut sizes) = unbounded_channel();
    let _registration = worker.on_after_acknowledgment(move |batch: SubscriptionBatch<User>| {
        let sender = sender.clone();
        async move {
            tokio::task::yield_now().await;
            let _ = sender.send(batch.items().len());
        }
    });
    let mut run = worker.run(|_| async { Ok::<(), Error>(()) });
    assert_eq!(next(&mut sizes, &mut run).await, 1);
    Ok(())
}

// Node SubscriptionsBasicTest: canUpdateSubscriptionToStartFromBeginningOfTime
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_update_can_restart_from_the_beginning_of_time() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let count = 10;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<User>(
        options(&name).time_to_wait_before_connection_retry(Duration::from_millis(16)),
    )?;
    let connections = Arc::new(AtomicUsize::new(0));
    let processed = Arc::new(AtomicUsize::new(0));
    let retries = Arc::new(std::sync::Mutex::new(Vec::new()));
    let counter = connections.clone();
    let _established = worker.on_established_subscription_connection(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let errors = retries.clone();
    let _retry = worker.on_subscription_connection_retry(move |error| {
        errors.lock().unwrap().push(error.to_string());
    });
    let total = processed.clone();
    let run = worker.run(move |batch: SubscriptionBatch<User>| {
        total.fetch_add(batch.number_of_items_in_batch(), Ordering::SeqCst);
        async { Ok::<(), Error>(()) }
    });
    for i in 0..count {
        put_new(
            &store,
            vec![User {
                name: Some(format!("EGR_{i}")),
                age: if i < count / 2 { 18 } else { 19 },
                ..User::default()
            }],
        )
        .await?;
    }
    assert!(wait_until(|| processed.load(Ordering::SeqCst) == count as usize).await);

    let new_query = "from Users where Age > 18";
    store
        .subscriptions()
        .update(
            SubscriptionUpdateOptions::new(&name)
                .query(new_query)
                .change_vector("BeginningOfTime"),
        )
        .await?;
    let state = store.subscriptions().subscription_state(&name).await?;
    assert_eq!(state.query.as_deref(), Some(new_query));
    assert!(wait_until(|| connections.load(Ordering::SeqCst) > 1).await);
    assert!(
        wait_until(|| processed.load(Ordering::SeqCst) == (count + count / 2) as usize).await,
        "processed {}",
        processed.load(Ordering::SeqCst)
    );
    for error in retries.lock().unwrap().iter() {
        if error.starts_with("Subscription With Id") {
            assert!(
                error.contains("query has been modified, connection must be restarted"),
                "{error}"
            );
        }
    }
    worker.close().await;
    run.await?;
    Ok(())
}

// Node/Java SubscriptionsBasicTest: canUseEmoji
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_emoji() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let user_name = "user_\u{1F621}\u{1F621}\u{1F92C}\u{1F600}😡😡🤬😀";
    put(&store, vec![("users/1", User::named(user_name))]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(
            SubscriptionCreationOptions::new()
                .name("name_\u{1F621}\u{1F621}\u{1F92C}\u{1F600}😡😡🤬😀"),
        )
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (mut received, mut run) = collect(&worker);
    let (_, user) = next(&mut received, &mut run).await;
    assert_eq!(user.name.as_deref(), Some(user_name));
    Ok(())
}

// Node SubscriptionsBasicTest: subscriptions_WithWaitForFree_ShouldNotDisconnectOnStreamTimeout
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn waiting_workers_do_not_time_out() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Users where Count > 0"))
        .await?;
    put_new(
        &store,
        (0..10)
            .map(|_| User {
                count: 1,
                ..User::default()
            })
            .collect(),
    )
    .await?;
    let worker_options = SubscriptionWorkerOptions::new(&name)
        .time_to_wait_before_connection_retry(Duration::from_secs(40))
        .max_erroneous_period(Duration::from_secs(3600))
        .strategy(SubscriptionOpeningStrategy::WaitForFree)
        .with_connection_stream_timeout(Duration::from_secs(15))?;
    let process = |batch: SubscriptionBatch<User>| async move {
        let mut session = batch.open_session()?;
        for item in batch.items() {
            item.result()?.write().count -= 1;
        }
        session.save_changes().await
    };
    let first = store
        .subscriptions()
        .subscription_worker::<User>(worker_options.clone())?;
    let (sender, mut established) = unbounded_channel();
    let _established = first.on_established_subscription_connection(move || {
        let _ = sender.send(());
    });
    let mut first_run = first.run(process);
    next(&mut established, &mut first_run).await;

    let errors = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let mut waiting = Vec::new();
    for _ in 0..2 {
        let worker = store
            .subscriptions()
            .subscription_worker::<User>(worker_options.clone())?;
        let sink = errors.clone();
        let retry = worker.on_subscription_connection_retry(move |e| {
            sink.lock().unwrap().push(e.to_string());
        });
        let sink = errors.clone();
        let unexpected = worker.on_unexpected_subscription_error(move |e| {
            sink.lock().unwrap().push(e.to_string());
        });
        let run = worker.run(process);
        waiting.push((worker, run, retry, unexpected));
    }
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert_eq!(*errors.lock().unwrap(), Vec::<String>::new());
    for (worker, run, ..) in &waiting {
        worker.close().await;
        assert!(!format!("{run:?}").is_empty());
    }
    for (_, run, ..) in waiting {
        run.await?;
    }
    first.close().await;
    first_run.await?;
    Ok(())
}

// Node SubscriptionsBasicTest: acknowledgeSubscriptionBatchWhenDBisBeingDeletedShouldThrow
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deleting_the_database_stops_the_worker() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<serde_json::Value>(options(&name))?;
    put_new(
        &store,
        vec![User {
            name: Some("EGR".into()),
            age: 39,
            ..User::default()
        }],
    )
    .await?;
    let run = worker.run(|_| async { Ok::<(), Error>(()) });
    store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(db.name(), true))
        .await?;
    let error = tokio::time::timeout(Duration::from_secs(60), run)
        .await?
        .unwrap_err();
    match &error {
        Error::SubscriptionDoesNotExist { message, .. } => assert!(
            message.contains("is being deleted") || message.contains("does not exist"),
            "{message}"
        ),
        Error::DatabaseDoesNotExist { message, .. } => {
            assert!(message.contains(db.name()), "{message}")
        }
        other => panic!("unexpected error: {other:?}"),
    }
    Ok(())
}

// Node SubscriptionWorkerDisposeTest: disposeAsync resolves after the worker ended (and
// disposing twice is a no-op)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn close_waits_for_the_worker() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("users/1", User::default())]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;
    // OnDisposed (C# event): runs once, when the worker is closed.
    let closed = Arc::new(AtomicUsize::new(0));
    let counter = closed.clone();
    let _registration = worker.on_closed(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(closed.load(Ordering::SeqCst), 0);

    worker.close().await;
    assert!(format!("{run:?}").contains("running: false"), "{run:?}");
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    worker.close().await;
    worker.close_without_waiting().await;
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    run.await?;
    Ok(())
}

// Node SubscriptionWorkerDisposeTest: disposeAsync(false) does not wait for the worker to end
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn close_without_waiting_stops_the_worker() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("users/1", User::default())]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;

    worker.close_without_waiting().await;
    tokio::time::timeout(WAIT, run).await??;
    Ok(())
}

// Node SubscriptionWorkerDisposeTest: disposeAsync of a worker that never ran emits end;
// Java SubscriptionsBasicTest: disposeSubscriptionWorkerShouldNotThrow (closed while connecting)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn workers_can_close_before_running_and_while_connecting() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let never_ran = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    never_ran.close().await;

    let connecting = store.subscriptions().subscription_worker::<User>(
        options(&name)
            .ignore_subscriber_errors(true)
            .strategy(SubscriptionOpeningStrategy::TakeOver),
    )?;
    let run = connecting.run(|_| async { Ok::<(), Error>(()) });
    connecting.close_without_waiting().await;
    tokio::time::timeout(WAIT, run).await??;

    // A worker runs once.
    let error = connecting
        .run(|_| async { Ok::<(), Error>(()) })
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "The subscription is already running");
    Ok(())
}

// Python test_closing_the_store: closing the store closes every worker that is still open
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn closing_the_store_closes_the_workers() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("users/1", User::default())]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let idle = store
        .subscriptions()
        .subscription_worker::<User>(options("never-started"))?;
    let (mut received, mut run) = collect(&worker);
    next(&mut received, &mut run).await;
    // OnDisposed (C# event): the store closes its workers, the idle one too.
    let closed = Arc::new(AtomicUsize::new(0));
    let (running, never_started) = (closed.clone(), closed.clone());
    let _running = worker.on_closed(move || {
        running.fetch_add(1, Ordering::SeqCst);
    });
    let _idle = idle.on_closed(move || {
        never_started.fetch_add(10, Ordering::SeqCst);
    });

    store.close().await;
    assert!(store.is_closed());
    tokio::time::timeout(WAIT, run).await??;
    assert_eq!(closed.load(Ordering::SeqCst), 11);
    drop(idle);
    Ok(())
}

// Node SubscriptionsCompressionTest: processesBatchesOverACompressedConnection and
// processesBatchesOverAPlainConnectionWhenCompressionIsDisabled
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn processes_batches_with_and_without_compression() -> TestResult {
    assert!(!DocumentConventions::default().disable_tcp_compression());
    let db = database().await?;
    for disable in [false, true] {
        let store = db
            .store_builder()?
            .conventions(
                DocumentConventions::builder()
                    .disable_tcp_compression(disable)
                    .build()?,
            )
            .initialize()?;
        let name = store
            .subscriptions()
            .create_for::<User>(SubscriptionCreationOptions::new())
            .await?;
        let worker = store
            .subscriptions()
            .subscription_worker::<User>(options(&name))?;
        let (mut received, mut run) = collect(&worker);
        let first = format!("users/{disable}/1");
        put(&store, vec![(first.as_str(), User::named("John"))]).await?;
        assert_eq!(
            next(&mut received, &mut run).await.1.name.as_deref(),
            Some("John")
        );
        let second = format!("users/{disable}/2");
        put(&store, vec![(second.as_str(), User::named("Jane"))]).await?;
        loop {
            let (id, user) = next(&mut received, &mut run).await;
            if id == second {
                assert_eq!(user.name.as_deref(), Some("Jane"));
                break;
            }
        }
        worker.close().await;
        run.await?;
        store.close().await;
    }
    Ok(())
}

// Python test_RDBC_948: subscription failover with invalid dns
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn workers_skip_an_unreachable_url() -> TestResult {
    let db = database().await?;
    let store = DocumentStore::builder()
        .urls(["http://thisnamedoesnotexist:8080", db.server_url()])
        .database(db.name())
        .initialize()?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (mut received, mut run) = collect(&worker);
    put_new(&store, vec![User::named("SubUser")]).await?;
    assert_eq!(
        next(&mut received, &mut run).await.1.name.as_deref(),
        Some("SubUser")
    );
    worker.close().await;
    run.await?;
    store.close().await;
    Ok(())
}

/// Turns revisions on for every collection. `false` (after a note) when the license refuses.
async fn enable_revisions(store: &DocumentStore) -> Result<bool> {
    let configuration = RevisionsConfiguration::new()
        .default_config(RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(51))
        .collection("Users", RevisionsCollectionConfiguration::new())
        .collection("Dons", RevisionsCollectionConfiguration::new());
    match store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(configuration))
        .await
    {
        Ok(_) => Ok(true),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a revisions test: the server's license refuses revisions");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

// Node RevisionsSubscriptionsTest: plain revisions subscriptions
// Needs a license: an unlicensed server refuses revisions subscriptions.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn plain_revisions_subscriptions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for_revisions::<User>(SubscriptionCreationOptions::new())
        .await?;
    if !enable_revisions(&store).await? {
        return Ok(());
    }
    for i in 0..10 {
        for j in 0..10 {
            let mut session = store.open_session()?;
            session.store_with_id(
                User::named(&format!("users{i} ver {j}")),
                format!("users/{i}"),
            )?;
            session.store_with_id(
                Company {
                    name: Some(format!("dons{i} ver {j}")),
                    ..Company::default()
                },
                format!("dons/{i}"),
            )?;
            session.save_changes().await?;
        }
    }
    let worker = store
        .subscriptions()
        .subscription_worker_for_revisions::<User>(options(&name))?;
    let (sender, mut received) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Revision<User>>| {
        let sender = sender.clone();
        async move {
            for item in batch.items() {
                assert!(item.is_revision());
                let revision = item.result()?.get();
                let _ = sender.send(format!(
                    "{:?}{:?}",
                    revision.current.and_then(|u| u.name),
                    revision.previous.and_then(|u| u.name)
                ));
            }
            Ok::<(), Error>(())
        }
    });
    let mut names = HashSet::new();
    while names.len() < 100 {
        names.insert(next(&mut received, &mut run).await);
    }
    Ok(())
}

// Node RevisionsSubscriptionsTest: revisions subscriptions with custom script
// Needs a license: an unlicensed server refuses revisions subscriptions.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn revisions_subscriptions_with_a_custom_script() -> TestResult {
    #[derive(Debug, Clone, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Projection {
        id: String,
        age: i32,
    }

    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query(
            "declare function match(d){ return d.Current.Age > d.Previous.Age; } \
             from Users (Revisions = true) as d where match(d) \
             select { Id: id(d.Current), Age: d.Current.Age }",
        ))
        .await?;
    if !enable_revisions(&store).await? {
        return Ok(());
    }
    for i in 0..10 {
        for j in 0..10 {
            put(&store, vec![(format!("users/{i}").as_str(), User::aged(j))]).await?;
        }
    }
    let worker = store
        .subscriptions()
        .subscription_worker::<serde_json::Value>(options(&name))?;
    let (sender, mut received) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<serde_json::Value>| {
        let sender = sender.clone();
        async move {
            for item in batch.items() {
                assert!(item.is_projection());
                let Ok(result) = item.result() else {
                    continue;
                };
                let projection: Projection =
                    serde_json::from_value(result.get()).expect("the projection");
                let _ = sender.send(format!("{}{}", projection.id, projection.age));
            }
            Ok::<(), Error>(())
        }
    });
    let mut seen = HashSet::new();
    while seen.len() < 90 {
        seen.insert(next(&mut received, &mut run).await);
    }
    Ok(())
}

/// The secured server, or `None` (after a note) when the environment doesn't name one.
async fn secured_server() -> std::result::Result<Option<TestServer>, Box<dyn std::error::Error>> {
    let secured = std::env::var(URL_ENV).is_ok_and(|url| url.starts_with("https://"))
        && std::env::var_os(CLIENT_CERT_ENV).is_some()
        && std::env::var_os(CA_CERT_ENV).is_some();
    if !secured {
        eprintln!(
            "skipping a TLS test: set {URL_ENV} to an https URL, with {CLIENT_CERT_ENV} and \
             {CA_CERT_ENV} (see `cargo xtask test-server up --secure`)"
        );
        return Ok(None);
    }
    Ok(Some(TestServer::shared().await?))
}

// Node SecuredSubscriptionsBasicTest: should stream all documents after subscription creation
// and should send all new and modified docs, over TLS with a client certificate
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn subscriptions_work_over_tls() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let certificate = Certificate::from_pem(std::fs::read(
        std::env::var_os(CLIENT_CERT_ENV).unwrap_or_default(),
    )?)?
    .with_trusted_ca(std::fs::read(
        std::env::var_os(CA_CERT_ENV).unwrap_or_default(),
    )?)?;
    let store = DocumentStore::builder()
        .urls([server.url()])
        .database(db.name())
        .certificate(certificate)
        .initialize()?;
    put(
        &store,
        vec![
            ("users/1", User::aged(31)),
            ("users/12", User::aged(27)),
            ("users/3", User::aged(25)),
        ],
    )
    .await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (mut received, mut run) = collect(&worker);
    for (id, age) in [("users/1", 31), ("users/12", 27), ("users/3", 25)] {
        let (received_id, user) = next(&mut received, &mut run).await;
        assert_eq!(received_id, id);
        assert_eq!(user.age, age);
    }
    put(&store, vec![("users/1", User::named("David"))]).await?;
    let (_, user) = next(&mut received, &mut run).await;
    assert_eq!(user.name.as_deref(), Some("David"));
    worker.close().await;
    run.await?;
    store.close().await;
    Ok(())
}

// SubscriptionBatch.OpenAsyncSession: one session per batch, without database, executor or
// cluster-wide transactions (C# behavior)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_follow_the_csharp_rules() -> TestResult {
    use ravendb_client::documents::session::{SessionOptions, TransactionMode};

    let db = database().await?;
    let store = db.store()?;
    put(&store, vec![("users/1", User::default())]).await?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (sender, mut messages) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let sender = sender.clone();
        async move {
            let mut other_database = SessionOptions::new();
            other_database.database = Some("other".into());
            let mut cluster_wide = SessionOptions::new();
            cluster_wide.transaction_mode = TransactionMode::ClusterWide;
            let errors = [other_database, cluster_wide]
                .into_iter()
                .map(|options| batch.open_session_with(options).unwrap_err().to_string())
                .collect::<Vec<_>>();
            let _session = batch.open_session()?;
            let again = batch.open_session().unwrap_err().to_string();
            let _ = sender.send((errors, again));
            Ok::<(), Error>(())
        }
    });
    let (errors, again) = next(&mut messages, &mut run).await;
    assert_eq!(
        errors,
        [
            "Cannot set 'Database' when session is opened in subscription.",
            "Cannot set 'TransactionMode' when session is opened in subscription. Only 'SingleNode' mode is supported.",
        ]
    );
    assert_eq!(
        again,
        "Session can only be opened once per each Subscription batch"
    );
    Ok(())
}

// --- RavenDB 7.2: the worker's status (Node.js RavenDB_27175.ts) ---

/// The worker's status changes, through a channel.
fn status_changes<T: Send + Sync + 'static>(
    worker: &SubscriptionWorker<T>,
) -> UnboundedReceiver<SubscriptionWorkerStatus> {
    let (sender, receiver) = unbounded_channel();
    let _registration = worker.on_state_changed(move |status| {
        let _ = sender.send(status.clone());
    });
    receiver
}

/// The next status change to `state`, skipping the others (Node's `nextStatus`).
async fn next_status(
    changes: &mut UnboundedReceiver<SubscriptionWorkerStatus>,
    state: SubscriptionWorkerState,
) -> SubscriptionWorkerStatus {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let status = tokio::time::timeout_at(deadline, changes.recv())
            .await
            .unwrap_or_else(|_| panic!("no {state} status within {WAIT:?}"))
            .expect("the worker is gone");
        if status.state() == state {
            return status;
        }
    }
}

/// A batch processor that does nothing.
fn run_idle<T: Send + Sync + 'static>(worker: &SubscriptionWorker<T>) -> SubscriptionRun {
    worker.run(|_batch: SubscriptionBatch<T>| async { Ok::<(), Error>(()) })
}

/// Changes the subscription's query: the server drops the worker's connection, and the
/// worker reconnects (Node's `dropConnectionAllowingReconnect`).
async fn drop_connection_allowing_reconnect(store: &DocumentStore, name: &str) -> Result<()> {
    store
        .subscriptions()
        .update(SubscriptionUpdateOptions::new(name).query("from Companies"))
        .await?;
    Ok(())
}

// Node RavenDB_27175: canBeNotifiedOnReconnectionOfAnIdleSubscription
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_be_notified_on_reconnection_of_an_idle_subscription() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<Company>(
        options(&name).time_to_wait_before_connection_retry(Duration::from_millis(16)),
    )?;
    let (established, mut connections) = unbounded_channel();
    let _established = worker.on_established_subscription_connection(move || {
        let _ = established.send(());
    });
    let (retried, mut retries) = unbounded_channel();
    let _retried = worker.on_subscription_connection_retry(move |_| {
        let _ = retried.send(());
    });
    let mut run = run_idle(&worker);

    next(&mut connections, &mut run).await;
    drop_connection_allowing_reconnect(&store, &name).await?;
    next(&mut retries, &mut run).await;
    next(&mut connections, &mut run).await;
    worker.close().await;
    run.await?;
    Ok(())
}

// Node RavenDB_27175: statusFollowsTheWorkerFromConnectingThroughProcessing
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_follows_the_worker_from_connecting_through_processing() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_new(&store, vec![Company::default()]).await?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name))?;
    assert_eq!(worker.status().state(), SubscriptionWorkerState::NotStarted);
    assert!(worker.status().error().is_none());
    assert!(worker.status().failing_since_utc().is_none());

    let observed = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&observed);
    let _registration = worker.on_state_changed(move |status| {
        recorded.lock().unwrap().push(status.state());
    });
    let (processing, mut states_while_processing) = unbounded_channel();
    let seen = Arc::clone(&observed);
    let mut run = worker.run(move |_batch: SubscriptionBatch<Company>| {
        let state = seen.lock().unwrap().last().copied();
        let _ = processing.send(state);
        async { Ok::<(), Error>(()) }
    });

    let state = next(&mut states_while_processing, &mut run).await;
    assert_eq!(state, Some(SubscriptionWorkerState::Processing));
    assert!(
        wait_until(|| worker.status().state() == SubscriptionWorkerState::WaitingForDocuments)
            .await
    );
    assert_eq!(
        observed.lock().unwrap()[..3],
        [
            SubscriptionWorkerState::Connecting,
            SubscriptionWorkerState::WaitingForDocuments,
            SubscriptionWorkerState::Processing,
        ]
    );
    worker.close().await;
    run.await?;
    Ok(())
}

// Node RavenDB_27175: statusReportsRetryingWithTheFailureThatCausedIt
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_reports_retrying_with_the_failure_that_caused_it() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<Company>(
        options(&name).time_to_wait_before_connection_retry(Duration::from_secs(1)),
    )?;
    let mut changes = status_changes(&worker);
    let run = run_idle(&worker);

    next_status(&mut changes, SubscriptionWorkerState::WaitingForDocuments).await;
    assert_eq!(
        worker.status().state(),
        SubscriptionWorkerState::WaitingForDocuments
    );
    assert!(worker.status().error().is_none());

    drop_connection_allowing_reconnect(&store, &name).await?;
    let status = next_status(&mut changes, SubscriptionWorkerState::Retrying).await;
    let error = status.error().expect("the failure");
    assert!(
        matches!(**error, Error::SubscriptionClosed { .. }),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains(&format!("The subscription {name} query has been modified")),
        "{error}"
    );
    assert!(status.failing_since_utc().is_some());
    assert!(
        status.to_string().starts_with("Retrying since "),
        "{status}"
    );

    next_status(&mut changes, SubscriptionWorkerState::WaitingForDocuments).await;
    assert!(worker.status().error().is_none());
    worker.close().await;
    run.await?;
    Ok(())
}

// Node RavenDB_27175: statusIsFaultedWithTheFailureWhenTheWorkerGivesUp
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_is_faulted_with_the_failure_when_the_worker_gives_up() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options("no-such-subscription"))?;
    let error = stopped(run_idle(&worker)).await;
    assert!(
        matches!(error, Error::SubscriptionDoesNotExist { .. }),
        "{error:?}"
    );
    let check = |status: SubscriptionWorkerStatus| {
        assert_eq!(status.state(), SubscriptionWorkerState::Faulted);
        // A copy of the run's error: `Error` can't be cloned.
        let failure = status.error().expect("the failure");
        assert!(matches!(**failure, Error::SubscriptionDoesNotExist { .. }));
        assert_eq!(failure.to_string(), error.to_string());
        assert!(status.failing_since_utc().is_some());
    };
    check(worker.status());
    worker.close().await;
    check(worker.status());
    Ok(())
}

// Node RavenDB_27175: statusIsStoppedAfterDispose
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_is_stopped_after_close() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name))?;
    let (established, mut connections) = unbounded_channel();
    let _established = worker.on_established_subscription_connection(move || {
        let _ = established.send(());
    });
    let mut run = run_idle(&worker);
    next(&mut connections, &mut run).await;

    worker.close().await;
    run.await?;
    assert_eq!(worker.status().state(), SubscriptionWorkerState::Stopped);
    assert!(worker.status().error().is_none());
    Ok(())
}

// Node RavenDB_27175: statusIsStoppedAfterDisposingAWorkerThatWasNeverRun
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_is_stopped_after_closing_a_worker_that_never_ran() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name))?;
    assert_eq!(worker.status().state(), SubscriptionWorkerState::NotStarted);
    worker.close().await;
    assert_eq!(worker.status().state(), SubscriptionWorkerState::Stopped);
    Ok(())
}

// Node RavenDB_27175: statusIsStoppedWhenDisposedWhileProcessingABatch
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn status_is_stopped_when_closed_while_processing_a_batch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_new(&store, vec![Company::default()]).await?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<Company>(options(&name))?;
    let observed = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&observed);
    let _registration = worker.on_state_changed(move |status| {
        recorded.lock().unwrap().push(status.state());
    });
    let (received, mut batches) = unbounded_channel();
    let release = Arc::new(tokio::sync::Notify::new());
    let acknowledge = Arc::clone(&release);
    let mut run = worker.run(move |_batch: SubscriptionBatch<Company>| {
        let _ = received.send(());
        let acknowledge = Arc::clone(&acknowledge);
        async move {
            acknowledge.notified().await;
            Ok::<(), Error>(())
        }
    });
    next(&mut batches, &mut run).await;

    let reported_before_close = observed.lock().unwrap().len();
    worker.close_without_waiting().await;
    release.notify_one();
    tokio::time::timeout(WAIT, run).await??;
    assert_eq!(
        observed.lock().unwrap()[reported_before_close..],
        [SubscriptionWorkerState::Stopped]
    );
    assert!(worker.status().error().is_none());
    Ok(())
}

/// `POST /admin/databases/{disable|enable}`: the client doesn't have
/// `ToggleDatabasesStateOperation` yet.
struct ToggleDatabase {
    database: String,
    disable: bool,
}

impl RavenCommand for ToggleDatabase {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let toggle = if self.disable { "disable" } else { "enable" };
        let url = format!("{}/admin/databases/{toggle}", node.url);
        Ok(
            RavenRequest::new(http::Method::POST, url).with_body(RequestBody::json(
                &serde_json::json!({ "DatabaseNames": [self.database] }),
            )?),
        )
    }

    fn into_result(self) {}
}

async fn toggle_database(store: &DocumentStore, disable: bool) -> Result<()> {
    let mut command = ToggleDatabase {
        database: store.database().unwrap_or_default().to_owned(),
        disable,
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

// Node RavenDB_27175: failingSinceUtcSurvivesTheRetryCycleAndIsClearedOnRecovery. Node makes
// the worker fail with a test hook; here the database is disabled until the worker has
// retried, then enabled again.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn failing_since_survives_the_retry_cycle_and_clears_on_recovery() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create_for::<Company>(SubscriptionCreationOptions::new())
        .await?;
    let worker = store.subscriptions().subscription_worker::<Company>(
        SubscriptionWorkerOptions::new(&name)
            .time_to_wait_before_connection_retry(Duration::from_millis(100))
            .max_erroneous_period(Duration::from_secs(60)),
    )?;
    let mut changes = status_changes(&worker);
    let run = run_idle(&worker);
    let connected = next_status(&mut changes, SubscriptionWorkerState::WaitingForDocuments).await;
    assert!(connected.failing_since_utc().is_none());

    toggle_database(&store, true).await?;
    let first = next_status(&mut changes, SubscriptionWorkerState::Retrying).await;
    let failing_since = first.failing_since_utc().expect("failing");
    let later = next_status(&mut changes, SubscriptionWorkerState::Retrying).await;
    assert!(later.since_utc() > first.since_utc());
    assert_eq!(later.failing_since_utc(), Some(failing_since));

    toggle_database(&store, false).await?;
    let connecting = next_status(&mut changes, SubscriptionWorkerState::Connecting).await;
    assert_eq!(connecting.failing_since_utc(), Some(failing_since));
    let recovered = next_status(&mut changes, SubscriptionWorkerState::WaitingForDocuments).await;
    assert!(recovered.failing_since_utc().is_none());
    assert!(worker.status().failing_since_utc().is_none());
    worker.close().await;
    run.await?;
    Ok(())
}

// --- RavenDB 7.2: batch sessions with WritesAndReads ---

// Node RavenDB_25154_Subscriptions: subscription_WithTrackAllEntities_ShouldTrackMissingDocuments
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_with_writes_and_reads_track_missing_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Users"))
        .await?;
    put(&store, vec![("users/1-A", User::named("Jerry"))]).await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name).max_docs_per_batch(10))?;
    let (outcome, mut outcomes) = unbounded_channel();
    let first = Arc::new(AtomicBool::new(true));
    let background_store = store.clone();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let outcome = outcome.clone();
        let store = background_store.clone();
        let first = first.swap(false, Ordering::AcqRel);
        async move {
            if !first {
                return Ok(());
            }
            let mut session = batch.open_session_with(
                SessionOptions::new()
                    .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads),
            )?;
            assert!(session.load::<User>("users/missing-A").await?.is_none());
            {
                let mut background = store.open_session()?;
                background.store_with_id(User::named("Missing User"), "users/missing-A")?;
                background.save_changes().await?;
            }
            let _ = outcome.send(session.save_changes().await);
            Ok::<(), Error>(())
        }
    });

    let error = next(&mut outcomes, &mut run)
        .await
        .expect_err("the save fails");
    assert!(error.is_concurrency(), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("Document 'users/missing-A' has been modified"),
        "{error}"
    );
    worker.close().await;
    run.await?;
    Ok(())
}

// The port's own: a batch's documents are tracked with their change vectors (C#'s
// `RegisterExternalLoadedIntoTheSession` adds them to the tracked entities in 7.2), so a
// `WritesAndReads` batch session notices one changed in the background.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn batch_sessions_with_writes_and_reads_check_the_batch_documents() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Users"))
        .await?;
    put(&store, vec![("users/1-A", User::named("Jerry"))]).await?;
    let worker = store
        .subscriptions()
        .subscription_worker::<User>(options(&name))?;
    let (outcome, mut outcomes) = unbounded_channel();
    let first = Arc::new(AtomicBool::new(true));
    let background_store = store.clone();
    let mut run = worker.run(move |batch: SubscriptionBatch<User>| {
        let outcome = outcome.clone();
        let store = background_store.clone();
        let first = first.swap(false, Ordering::AcqRel);
        async move {
            if !first {
                return Ok(());
            }
            // Without WritesAndReads, the same save succeeds: only written documents are
            // checked.
            let mut session = batch.open_session_with(
                SessionOptions::new()
                    .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads),
            )?;
            {
                let mut background = store.open_session()?;
                let user = background.load::<User>("users/1-A").await?.expect("stored");
                user.write().age = 31;
                background.save_changes().await?;
            }
            session.store_with_id(User::named("Tom"), "users/2-A")?;
            let _ = outcome.send(session.save_changes().await);
            Ok::<(), Error>(())
        }
    });

    let error = next(&mut outcomes, &mut run)
        .await
        .expect_err("the save fails");
    assert!(error.is_concurrency(), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("Document 'users/1-A' has been modified"),
        "{error}"
    );
    let mut session = store.open_session()?;
    assert!(session.load::<User>("users/2-A").await?.is_none());
    worker.close().await;
    run.await?;
    Ok(())
}
