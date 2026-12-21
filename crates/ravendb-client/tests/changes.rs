//! The Changes API against a live server.
//!
//! Ported from the MIT reference clients:
//!
//! - Node.js `test/Ported/Server/Documents/Notifications/ChangesTest.ts` ("can obtain single
//!   document changes", "can obtain all documents changes", "can obtain single index
//!   changes", "can obtain all index changes", "can obtain notification about documents
//!   starting with", "can obtain notification about documents in collection", "doesn't crush
//!   the server if listening on non existing database", "disposes changes of a deleted
//!   database that has no error handler") and `SecuredChangesTest.ts` ("can connect using
//!   https"); the same scenarios are in Java's `ChangesTest.java` and Python's
//!   `test_changes.py`.
//! - Python `tests/database_changes/test_database_changes.py` (`test_for_document`,
//!   `test_subscribe_to_index_and_document`) for the counter, time-series and operation
//!   variants.
//!
//! Documents are written with raw commands, and the index with a minimal private command, so
//! these tests depend only on the Changes API.

use futures_util::StreamExt;
use ravendb_client::documents::changes::{
    ChangesSubscription, CounterChangeTypes, DatabaseChange, DocumentChangeTypes, IndexChangeTypes,
    TimeSeriesChangeTypes,
};
use ravendb_client::documents::commands::batches::{
    CommandData, CountersBatchCommandData, SingleNodeBatchCommand, TimeSeriesBatchCommandData,
};
use ravendb_client::documents::commands::{DeleteDocumentCommand, PutDocumentCommand};
use ravendb_client::documents::operations::counters::CounterOperation;
use ravendb_client::documents::operations::time_series::AppendOperation;
use ravendb_client::documents::operations::{
    DeleteByQueryOperation, GetStatisticsOperation, OperationResult, OperationStatus,
};
use ravendb_client::http::{RavenRequest, RequestBody, ResponseType, ServerNode};
use ravendb_client::prelude::*;
use ravendb_test_driver::{CA_CERT_ENV, CLIENT_CERT_ENV, TestServer, URL_ENV};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(15);

/// The next item of `subscription`; panics if there is none within 15 seconds.
async fn next<T: DatabaseChange>(subscription: &mut ChangesSubscription<T>) -> Result<T> {
    tokio::time::timeout(WAIT, subscription.next())
        .await
        .expect("a change within 15 seconds")
        .expect("the subscription is open")
}

/// Whether `subscription` delivers nothing for a moment.
async fn stays_quiet<T: DatabaseChange>(subscription: &mut ChangesSubscription<T>) -> bool {
    tokio::time::timeout(Duration::from_millis(500), subscription.next())
        .await
        .is_err()
}

async fn put(store: &DocumentStore, id: &str, collection: &str) -> Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "Name": id, "@metadata": { "@collection": collection } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn batch(store: &DocumentStore, commands: Vec<Box<dyn CommandData>>) -> Result<()> {
    let mut batch = SingleNodeBatchCommand::new(store.conventions(), commands);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await
}

/// A minimal command for `PUT /admin/indexes` and `POST /indexes/set-priority`, so these tests
/// don't depend on the index operations.
struct RawCommand {
    method: http::Method,
    path: &'static str,
    body: Value,
}

impl RavenCommand for RawCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!("{}/databases/{}{}", node.url, node.database, self.path);
        Ok(RavenRequest::new(self.method.clone(), url).with_body(RequestBody::json(&self.body)?))
    }

    fn into_result(self) {}
}

async fn put_users_by_name(store: &DocumentStore) -> Result<()> {
    let mut command = RawCommand {
        method: http::Method::PUT,
        path: "/admin/indexes",
        body: json!({ "Indexes": [{
            "Name": "Users/ByName",
            "Maps": ["from u in docs.Users select new { u.Name }"],
            "Type": "Map"
        }]}),
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn set_low_priority(store: &DocumentStore) -> Result<()> {
    let mut command = RawCommand {
        method: http::Method::POST,
        path: "/indexes/set-priority",
        body: json!({ "IndexNames": ["Users/ByName"], "Priority": "Low" }),
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

// Node ChangesTest "can obtain single document changes".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_single_document_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    changes.ensure_connected_now().await?;
    let mut user = changes.for_document("users/1")?;
    user.ensure_subscribed_now().await?;

    put(&store, "users/2", "Users").await?;
    put(&store, "users/1", "Users").await?;
    let change = next(&mut user).await?;
    assert_eq!(change.id.as_deref(), Some("users/1"));
    assert_eq!(change.change_type, DocumentChangeTypes::Put);
    assert_eq!(change.collection_name.as_deref(), Some("Users"));
    assert!(change.change_vector.is_some());
    assert!(stays_quiet(&mut user).await, "users/2 is filtered out");

    // After the subscription is dropped, nothing is delivered for it.
    drop(user);
    let mut all = changes.for_all_documents()?;
    all.ensure_subscribed_now().await?;
    let mut command = DeleteDocumentCommand::new("users/1", None);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let deleted = next(&mut all).await?;
    assert_eq!(deleted.change_type, DocumentChangeTypes::Delete);
    store.close().await;
    Ok(())
}

// Node ChangesTest "can obtain all documents changes".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_all_documents_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let mut all = changes.for_all_documents()?;
    all.ensure_subscribed_now().await?;
    assert!(changes.is_connected());

    put(&store, "users/1", "Users").await?;
    put(&store, "orders/1", "Orders").await?;
    let first = next(&mut all).await?;
    let second = next(&mut all).await?;
    assert_eq!(first.id.as_deref(), Some("users/1"));
    assert_eq!(second.id.as_deref(), Some("orders/1"));
    store.close().await;
    Ok(())
}

// Node ChangesTest "can obtain notification about documents starting with" and "... in
// collection".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_filter_by_prefix_and_collection() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let mut prefix = changes.for_documents_starting_with("users/")?;
    let mut collection = changes.for_documents_in_collection("Orders")?;
    prefix.ensure_subscribed_now().await?;
    collection.ensure_subscribed_now().await?;

    put(&store, "differentDocumentPrefix/1", "Users").await?;
    put(&store, "users/1", "Users").await?;
    put(&store, "orders/1", "Orders").await?;
    put(&store, "users/2", "Users").await?;

    assert_eq!(next(&mut prefix).await?.id.as_deref(), Some("users/1"));
    assert_eq!(next(&mut prefix).await?.id.as_deref(), Some("users/2"));
    let order = next(&mut collection).await?;
    assert_eq!(order.id.as_deref(), Some("orders/1"));
    assert_eq!(order.collection_name.as_deref(), Some("Orders"));
    assert!(stays_quiet(&mut prefix).await);
    assert!(stays_quiet(&mut collection).await);
    store.close().await;
    Ok(())
}

// Node ChangesTest "can obtain single index changes" and "can obtain all index changes";
// Python test_database_changes.py test_for_all_indexes.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_index_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let mut index = changes.for_index("Users/ByName")?;
    let mut all = changes.for_all_indexes()?;
    index.ensure_subscribed_now().await?;
    all.ensure_subscribed_now().await?;

    put_users_by_name(&store).await?;
    // The server starts a new index before it announces it, so the index's first batch can
    // complete (BatchCompleted) before IndexAdded arrives. As in the Python client's test, look
    // for IndexAdded among the changes.
    let mut saw_added = false;
    while !saw_added {
        let change = next(&mut all).await?;
        assert_eq!(change.name.as_deref(), Some("Users/ByName"));
        saw_added = change.change_type == IndexChangeTypes::IndexAdded;
    }

    set_low_priority(&store).await?;
    let mut saw_priority = false;
    while !saw_priority {
        let change = next(&mut index).await?;
        assert_eq!(change.name.as_deref(), Some("Users/ByName"));
        saw_priority = change.change_type == IndexChangeTypes::PriorityChanged;
    }
    store.close().await;
    Ok(())
}

// Python test_database_changes.py, with counters (CounterChange, all four filters).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_counter_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(&store, "users/1", "Users").await?;
    let changes = store.changes(None)?;
    let mut by_name = changes.for_counter("Likes")?;
    let mut of_document = changes.for_counter_of_document("users/1", "Likes")?;
    let mut counters_of_document = changes.for_counters_of_document("users/1")?;
    let mut all = changes.for_all_counters()?;
    for subscription in [&by_name, &of_document, &counters_of_document, &all] {
        subscription.ensure_subscribed_now().await?;
    }

    batch(
        &store,
        vec![Box::new(CountersBatchCommandData::new(
            "users/1",
            vec![CounterOperation::increment("Likes", 5)],
        )?)],
    )
    .await?;
    for subscription in [
        &mut by_name,
        &mut of_document,
        &mut counters_of_document,
        &mut all,
    ] {
        let change = next(subscription).await?;
        assert_eq!(change.name.as_deref(), Some("Likes"));
        assert_eq!(change.document_id.as_deref(), Some("users/1"));
        assert_eq!(change.value, 5);
        assert!(matches!(
            change.change_type,
            CounterChangeTypes::Put | CounterChangeTypes::Increment
        ));
    }

    batch(
        &store,
        vec![Box::new(CountersBatchCommandData::new(
            "users/1",
            vec![CounterOperation::increment("Dislikes", 1)],
        )?)],
    )
    .await?;
    assert_eq!(next(&mut all).await?.name.as_deref(), Some("Dislikes"));
    assert!(stays_quiet(&mut by_name).await);
    assert!(stays_quiet(&mut of_document).await);
    store.close().await;
    Ok(())
}

// Python test_database_changes.py, with time series (TimeSeriesChange, all four filters).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_time_series_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(&store, "users/1", "Users").await?;
    let changes = store.changes(None)?;
    let mut by_name = changes.for_time_series("Heartrate")?;
    let mut of_document = changes.for_time_series_of_document("users/1", "Heartrate")?;
    let mut all_of_document = changes.for_all_time_series_of_document("users/1")?;
    let mut all = changes.for_all_time_series()?;
    for subscription in [&by_name, &of_document, &all_of_document, &all] {
        subscription.ensure_subscribed_now().await?;
    }

    let now = chrono::Utc::now();
    batch(
        &store,
        vec![Box::new(TimeSeriesBatchCommandData::new(
            "users/1",
            "Heartrate",
            vec![AppendOperation::new(now, vec![70.0])],
            Vec::new(),
        )?)],
    )
    .await?;
    for subscription in [
        &mut by_name,
        &mut of_document,
        &mut all_of_document,
        &mut all,
    ] {
        let change = next(subscription).await?;
        assert_eq!(change.name.as_deref(), Some("Heartrate"));
        assert_eq!(change.document_id.as_deref(), Some("users/1"));
        assert_eq!(change.change_type, TimeSeriesChangeTypes::Put);
        assert!(change.from.is_some() && change.to.is_some());
    }
    store.close().await;
    Ok(())
}

// Python test_database_changes.py, with an operation: a delete by query reported through
// ForAllOperations, and an operation handle that waits through the Changes API.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_obtain_operation_changes() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(&store, "users/1", "Users").await?;
    put(&store, "users/2", "Users").await?;
    let (_, node) = store.request_executor(None)?.preferred_node().await?;
    let tag = node.cluster_tag.clone().expect("the node's tag");

    let node_changes = store.changes_for_node(None, &tag)?;
    let mut operations = node_changes.for_all_operations()?;
    operations.ensure_subscribed_now().await?;
    let operation = store
        .operations()
        .start(DeleteByQueryOperation::new("from Users"))
        .await?;
    assert_eq!(operation.node_tag(), Some(tag.as_str()));
    let result = operation.wait_for_completion().await?;
    let bulk = result
        .as_ref()
        .and_then(OperationResult::as_bulk)
        .expect("a bulk result");
    assert_eq!(bulk.total, 2);

    loop {
        let change = next(&mut operations).await?;
        assert_eq!(change.operation_id, operation.id());
        if change.state.status == OperationStatus::Completed {
            assert!(change.state.result.is_some());
            break;
        }
    }
    store.close().await;

    // A handle on a fresh store opens the node's Changes API by itself.
    let store = db.store()?;
    put(&store, "users/3", "Users").await?;
    let progressed = Arc::new(AtomicUsize::new(0));
    let count = progressed.clone();
    let operation = store
        .operations()
        .start(DeleteByQueryOperation::new("from Users"))
        .await?
        .on_progress(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
        });
    assert!(operation.wait_for_completion().await?.is_some());
    assert!(store.changes_for_node(None, &tag)?.is_connected());
    store.close().await;
    Ok(())
}

// Node ChangesTest "doesn't crush the server if listening on non existing database" (Java
// notificationOnWrongDatabase_ShouldNotCrashServer).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn listening_on_a_missing_database_fails_without_crashing_the_server() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(Some("no_such_db"))?;
    let errors = Arc::new(AtomicUsize::new(0));
    let count = errors.clone();
    let _registration = changes.on_error(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let error = changes.ensure_connected_now().await.unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );
    assert_eq!(errors.load(Ordering::SeqCst), 1);
    store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    store.close().await;
    Ok(())
}

// Node ChangesTest "disposes changes of a deleted database that has no error handler".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn changes_of_a_deleted_database_are_disposed() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let mut documents = changes.for_all_documents()?;
    documents.ensure_subscribed_now().await?;

    db.delete().await?;
    tokio::time::timeout(Duration::from_secs(60), async {
        while !changes.is_closed() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    // The stream reports why, then ends.
    let mut errors = Vec::new();
    while let Some(item) = tokio::time::timeout(WAIT, documents.next()).await? {
        errors.push(item.expect_err("no documents change"));
    }
    assert!(
        errors
            .iter()
            .any(|error| matches!(error, Error::DatabaseDoesNotExist { .. })),
        "{errors:?}"
    );
    assert!(!store.changes(None)?.is_closed(), "the store forgot them");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn closing_ends_subscriptions() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let log = statuses.clone();
    let _registration = changes.on_connection_status_changed(move |connected| {
        log.lock().unwrap().push(connected);
    });
    let mut documents = changes.for_all_documents()?;
    documents.ensure_subscribed_now().await?;

    store.close().await;
    assert!(changes.is_closed());
    assert!(
        tokio::time::timeout(WAIT, documents.next())
            .await?
            .is_none()
    );
    assert!(matches!(
        documents.ensure_subscribed_now().await,
        Err(Error::InvalidOperation { message, .. }) if message.contains("disposed")
    ));
    assert!(store.changes(None).is_err());
    assert_eq!(*statuses.lock().unwrap(), [true, false]);
    Ok(())
}

// Node ChangesTest's reconnection: the server restarts while subscribed. Uses a dedicated
// container, restarted with `docker restart` (its ports are fixed, so the URL stays valid).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reconnects_after_a_server_restart() -> TestResult {
    let server = TestServer::start().await?;
    let Some(container) = server.container_name().map(str::to_owned) else {
        eprintln!("skipping: the server isn't a container this test can restart");
        return Ok(());
    };
    let db = server.create_database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let reconnected = Arc::new(AtomicUsize::new(0));
    let count = reconnected.clone();
    let _registration = changes.on_connection_status_changed(move |connected| {
        if connected {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut documents = changes.for_document("users/1")?;
    documents.ensure_subscribed_now().await?;
    assert_eq!(reconnected.load(Ordering::SeqCst), 1);

    let status = tokio::task::spawn_blocking(move || {
        std::process::Command::new("docker")
            .args(["restart", "-t", "5", &container])
            .stdout(std::process::Stdio::null())
            .status()
    })
    .await??;
    assert!(status.success());
    tokio::time::timeout(Duration::from_secs(120), async {
        while reconnected.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await?;
    // The subscription was sent again on the new connection.
    tokio::time::timeout(Duration::from_secs(30), documents.ensure_subscribed_now()).await??;
    let mut attempts = 0;
    loop {
        attempts += 1;
        match put(&store, "users/1", "Users").await {
            Ok(()) => break,
            Err(_) if attempts < 30 => tokio::time::sleep(Duration::from_secs(1)).await,
            Err(error) => return Err(error.into()),
        }
    }
    let change = loop {
        // Skip the errors reported while the server was down.
        if let Ok(change) = next(&mut documents).await {
            break change;
        }
    };
    assert_eq!(change.id.as_deref(), Some("users/1"));
    store.close().await;
    Ok(())
}

// Node SecuredChangesTest "can connect using https" (Java changesWithHttps). Runs only when
// the test server is the TLS one (`cargo xtask test-server up --secure`).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_connect_using_https() -> TestResult {
    let secured = std::env::var(URL_ENV).is_ok_and(|url| url.starts_with("https://"))
        && std::env::var_os(CLIENT_CERT_ENV).is_some()
        && std::env::var_os(CA_CERT_ENV).is_some();
    if !secured {
        eprintln!(
            "skipping a TLS test: set {URL_ENV} to an https URL with {CLIENT_CERT_ENV} and {CA_CERT_ENV}"
        );
        return Ok(());
    }
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let changes = store.changes(None)?;
    let mut user = changes.for_document("users/1")?;
    user.ensure_subscribed_now().await?;
    put(&store, "users/1", "Users").await?;
    assert_eq!(next(&mut user).await?.id.as_deref(), Some("users/1"));
    store.close().await;
    Ok(())
}
