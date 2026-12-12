//! Protocol tests against an in-process fake server: a TCP listener that answers the few HTTP
//! requests the client sends (node info, health checks, operation states) and hands each
//! WebSocket connection to the test, which plays the server's side of the protocol.
//!
//! Scenarios follow the MIT Node.js client's `ChangesConnectionStateTest.ts` and
//! `ChangesTest.ts` (reference counting, confirmations, reconnects, errors, close).

use super::*;
use crate::DocumentStore;
use crate::documents::changes::{CounterChangeTypes, DocumentChangeTypes, IndexChangeTypes};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{OperationHandle, OperationResult, OperationStatusFetchMode};
use futures_util::StreamExt;
use serde_json::json;
use std::sync::atomic::AtomicUsize;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;

const WAIT: Duration = Duration::from_secs(10);

/// What the fake server answers to an HTTP request.
enum Route {
    /// Accept the WebSocket upgrade.
    Upgrade,
    /// Reply with status, headers and body.
    Reply(u16, Vec<(&'static str, String)>, String),
}

type Router = Arc<dyn Fn(&str) -> Route + Send + Sync>;

struct FakeServer {
    url: String,
    sockets: mpsc::UnboundedReceiver<FakeSocket>,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The default routes: node A, healthy, WebSocket upgrades accepted.
fn default_route(path: &str) -> Route {
    if path.starts_with("/cluster/node-info") {
        return Route::Reply(
            200,
            Vec::new(),
            r#"{"NodeTag":"A","ServerRole":"Member"}"#.to_owned(),
        );
    }
    if path.contains("/changes") {
        return Route::Upgrade;
    }
    Route::Reply(200, Vec::new(), String::new())
}

impl FakeServer {
    async fn start() -> Self {
        Self::with_routes(default_route).await
    }

    async fn with_routes(route: impl Fn(&str) -> Route + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (sender, sockets) = mpsc::unbounded_channel();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let route: Router = Arc::new(route);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (sender, log, route) = (sender.clone(), log.clone(), route.clone());
                tokio::spawn(async move {
                    let _ = serve(stream, sender, log, route).await;
                });
            }
        });
        Self {
            url,
            sockets,
            requests,
            task,
        }
    }

    /// The next WebSocket connection.
    async fn accept(&mut self) -> FakeSocket {
        tokio::time::timeout(WAIT, self.sockets.recv())
            .await
            .expect("a WebSocket connection")
            .expect("the server runs")
    }

    fn requests(&self) -> Vec<String> {
        lock(&self.requests).clone()
    }

    fn store(&self) -> DocumentStore {
        self.store_with(DocumentConventions::builder())
    }

    fn store_with(
        &self,
        conventions: crate::documents::conventions::DocumentConventionsBuilder,
    ) -> DocumentStore {
        DocumentStore::builder()
            .urls([self.url.as_str()])
            .database("db")
            .conventions(conventions.disable_topology_updates(true).build().unwrap())
            .initialize()
            .unwrap()
    }
}

async fn serve(
    stream: TcpStream,
    sockets: mpsc::UnboundedSender<FakeSocket>,
    log: Arc<Mutex<Vec<String>>>,
    route: Router,
) -> std::io::Result<()> {
    let mut stream = stream;
    let mut buffer = vec![0; 16 * 1024];
    let head = loop {
        let read = stream.peek(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        if let Some(end) = buffer[..read].windows(4).position(|w| w == b"\r\n\r\n") {
            break String::from_utf8_lossy(&buffer[..end + 4]).into_owned();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    lock(&log).push(path.clone());
    match route(&path) {
        Route::Upgrade => {
            let socket = tokio_tungstenite::accept_async(stream)
                .await
                .map_err(std::io::Error::other)?;
            let _ = sockets.send(FakeSocket { path, socket });
        }
        Route::Reply(status, headers, body) => {
            let mut request = vec![0; head.len()];
            stream.read_exact(&mut request).await?;
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            let mut body_in = vec![0; length];
            stream.read_exact(&mut body_in).await?;
            let mut response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("\r\n");
            response.push_str(&body);
            stream.write_all(response.as_bytes()).await?;
            stream.shutdown().await?;
        }
    }
    Ok(())
}

/// The server's side of one WebSocket connection.
struct FakeSocket {
    path: String,
    socket: WebSocketStream<TcpStream>,
}

impl FakeSocket {
    /// The next command the client sent.
    async fn command(&mut self) -> Value {
        loop {
            let message = tokio::time::timeout(WAIT, self.socket.next())
                .await
                .expect("a command")
                .expect("the connection is open")
                .expect("a message");
            if let Message::Text(text) = message {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    /// The next command, confirmed; returns its name and parameter.
    async fn confirm_next(&mut self) -> (String, Value) {
        let command = self.command().await;
        self.confirm(&command).await;
        (
            command["Command"].as_str().unwrap().to_owned(),
            command["Param"].clone(),
        )
    }

    async fn confirm(&mut self, command: &Value) {
        let id = command["CommandId"].as_i64().unwrap();
        self.send(json!([{"Type": "Confirm", "CommandId": id}]))
            .await;
    }

    async fn send(&mut self, value: Value) {
        self.socket
            .send(Message::text(value.to_string()))
            .await
            .unwrap();
    }

    async fn features(&mut self, topology_change: bool, aggressive_caching_change: bool) {
        self.send(json!([{
            "TopologyChange": topology_change,
            "AggressiveCachingChange": aggressive_caching_change
        }]))
        .await;
    }

    /// Whether the client sends nothing for a moment.
    async fn is_quiet(&mut self) -> bool {
        tokio::time::timeout(Duration::from_millis(300), self.socket.next())
            .await
            .is_err()
    }
}

fn document(kind: &str, id: &str, collection: &str) -> Value {
    json!({
        "Type": "DocumentChange",
        "Value": {"Type": kind, "Id": id, "CollectionName": collection, "ChangeVector": "A:1-x"}
    })
}

async fn next<T: DatabaseChange>(subscription: &mut ChangesSubscription<T>) -> Result<T> {
    tokio::time::timeout(WAIT, subscription.next())
        .await
        .expect("a change")
        .expect("the stream is open")
}

/// Whether the subscription has nothing to deliver right now.
async fn is_empty<T: DatabaseChange>(subscription: &mut ChangesSubscription<T>) -> bool {
    tokio::time::timeout(Duration::from_millis(200), subscription.next())
        .await
        .is_err()
}

#[tokio::test]
async fn subscriptions_share_one_watch_per_key() {
    // Node.js ChangesConnectionStateTest: "inc/dec are reference counted" and
    // ChangesTest "can subscribe to the same document twice".
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    let mut first = changes.for_document("users/1").unwrap();
    let mut second = changes.for_document("USERS/1").unwrap();
    let mut socket = server.accept().await;
    assert_eq!(
        socket.path,
        "/databases/db/changes?throttleconnection=false"
    );
    socket.features(false, true).await;

    let command = socket.command().await;
    assert_eq!(
        command,
        json!({"CommandId": 1, "Command": "watch-doc", "Param": "users/1"})
    );
    assert!(socket.is_quiet().await, "one watch per key");
    socket.confirm(&command).await;
    first.ensure_subscribed_now().await.unwrap();
    second.ensure_subscribed_now().await.unwrap();
    assert!(changes.is_connected());

    socket
        .send(json!([
            document("Put", "users/2", "Users"),
            document("Put", "Users/1", "Users")
        ]))
        .await;
    for subscription in [&mut first, &mut second] {
        let change = next(subscription).await.unwrap();
        assert_eq!(change.id.as_deref(), Some("Users/1"));
        assert_eq!(change.change_type, DocumentChangeTypes::Put);
        assert!(is_empty(subscription).await);
    }

    drop(first);
    assert!(socket.is_quiet().await, "the key still has a subscription");
    drop(second);
    assert_eq!(
        socket.command().await,
        json!({"CommandId": 2, "Command": "unwatch-doc", "Param": "users/1"})
    );

    // A new subscription for the key subscribes again, at once now that the socket is open.
    let third = changes.for_document("users/1").unwrap();
    let (command, param) = socket.confirm_next().await;
    assert_eq!((command.as_str(), param), ("watch-doc", json!("users/1")));
    third.ensure_subscribed_now().await.unwrap();
    store.close().await;
}

#[tokio::test]
async fn commands_carry_their_parameters() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    changes.ensure_connected_now().await.unwrap();
    let mut socket = server.accept().await;

    let _counter = changes.for_counter_of_document("users/1", "likes").unwrap();
    assert_eq!(
        socket.command().await,
        json!({
            "CommandId": 1,
            "Command": "watch-document-counter",
            "Param": null,
            "Params": ["users/1", "likes"]
        })
    );
    let _series = changes
        .for_time_series_of_document("users/1", "Heartrate")
        .unwrap();
    assert_eq!(
        socket.command().await["Params"],
        json!(["users/1", "Heartrate"])
    );
    let expected = [
        ("watch-docs", Value::Null),
        ("watch-indexes", Value::Null),
        ("watch-index", json!("Orders/ByName")),
        ("watch-prefix", json!("users/")),
        ("watch-collection", json!("Users")),
        ("watch-counters", Value::Null),
        ("watch-counter", json!("likes")),
        ("watch-document-counters", json!("users/1")),
        ("watch-all-timeseries", Value::Null),
        ("watch-timeseries", json!("Heartrate")),
        ("watch-all-document-timeseries", json!("users/1")),
    ];
    let _all = (
        changes.for_all_documents().unwrap(),
        changes.for_all_indexes().unwrap(),
        changes.for_index("Orders/ByName").unwrap(),
        changes.for_documents_starting_with("users/").unwrap(),
        changes.for_documents_in_collection("Users").unwrap(),
        changes.for_all_counters().unwrap(),
        changes.for_counter("likes").unwrap(),
        changes.for_counters_of_document("users/1").unwrap(),
        changes.for_all_time_series().unwrap(),
        changes.for_time_series("Heartrate").unwrap(),
        changes.for_all_time_series_of_document("users/1").unwrap(),
    );
    for (name, param) in expected {
        let command = socket.command().await;
        assert_eq!(command["Command"], name);
        assert_eq!(command["Param"], param, "{name}");
        assert!(command.get("Params").is_none(), "{name}");
    }

    let node = store.changes_for_node(None, "A").unwrap();
    assert_eq!(node.node_tag(), "A");
    let _operation = node.for_operation_id(42).unwrap();
    let _operations = node.for_all_operations().unwrap();
    let mut node_socket = server.accept().await;
    let mut names = vec![
        node_socket.command().await["Command"].clone(),
        node_socket.command().await["Command"].clone(),
    ];
    names.sort_by_key(ToString::to_string);
    assert_eq!(names, [json!("watch-operation"), json!("watch-operations")]);

    assert!(matches!(
        changes.for_document(" "),
        Err(Error::InvalidArgument { message }) if message.contains("docId")
    ));
    assert!(matches!(
        store.changes_for_node(None, ""),
        Err(Error::InvalidArgument { .. })
    ));
    store.close().await;
}

#[tokio::test]
async fn notifications_are_filtered_per_subscription() {
    // Node.js ChangesTest: "can obtain single document changes", "all documents",
    // "prefix", "collection", counters and time series filters.
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    let mut users = changes.for_documents_in_collection("users").unwrap();
    let mut prefix = changes.for_documents_starting_with("orders/").unwrap();
    let mut counter = changes.for_counter_of_document("users/1", "Likes").unwrap();
    let mut series = changes.for_all_time_series_of_document("users/1").unwrap();
    let mut index = changes.for_index("Users/ByName").unwrap();
    let mut socket = server.accept().await;
    socket.features(false, false).await;
    for _ in 0..5 {
        socket.confirm_next().await;
    }
    users.ensure_subscribed_now().await.unwrap();
    socket
        .send(json!([
            document("Put", "users/1", "Users"),
            document("Delete", "orders/1", "Orders"),
            {"Type": "CounterChange", "Value": {"Name": "likes", "Value": 3, "DocumentId": "users/1", "CollectionName": "Users", "ChangeVector": "A:2", "Type": "Increment"}},
            {"Type": "CounterChange", "Value": {"Name": "likes", "Value": 1, "DocumentId": "users/2", "Type": "Put"}},
            {"Type": "TimeSeriesChange", "Value": {"Name": "Heartrate", "From": "2024-01-01T00:00:00.0000000Z", "To": "2024-01-01T00:00:00.0000000Z", "DocumentId": "users/1", "Type": "Put", "CollectionName": "Users"}},
            {"Type": "IndexChange", "Value": {"Type": "BatchCompleted", "Name": "Users/ByName", "Etag": 5}},
            {"Type": "IndexChange", "Value": {"Type": "IndexAdded", "Name": "Other"}},
            {"Type": "SomethingNew", "Value": {}}
        ]))
        .await;

    assert_eq!(
        next(&mut users).await.unwrap().id.as_deref(),
        Some("users/1")
    );
    let deleted = next(&mut prefix).await.unwrap();
    assert_eq!(deleted.change_type, DocumentChangeTypes::Delete);
    assert_eq!(deleted.to_string(), "Delete on orders/1");
    let likes = next(&mut counter).await.unwrap();
    assert_eq!(
        (likes.value, likes.change_type),
        (3, CounterChangeTypes::Increment)
    );
    let heartrate = next(&mut series).await.unwrap();
    assert_eq!(heartrate.name.as_deref(), Some("Heartrate"));
    assert!(heartrate.from.is_some());
    let batch = next(&mut index).await.unwrap();
    assert_eq!(batch.change_type, IndexChangeTypes::BatchCompleted);
    // An unknown notification type is a processing error, reported to every subscription.
    for error in [
        next(&mut users).await.unwrap_err(),
        next(&mut prefix).await.unwrap_err(),
        next(&mut counter).await.unwrap_err(),
        next(&mut series).await.unwrap_err(),
        next(&mut index).await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::ChangeProcessing { .. }), "{error:?}");
    }
    // Nothing else matched: users/2's counter, the other index.
    for empty in [
        is_empty(&mut users).await,
        is_empty(&mut prefix).await,
        is_empty(&mut counter).await,
        is_empty(&mut series).await,
        is_empty(&mut index).await,
    ] {
        assert!(empty);
    }
    store.close().await;
}

#[tokio::test]
async fn server_errors_reach_streams_and_handlers() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    let errors = Arc::new(Mutex::new(Vec::new()));
    let log = errors.clone();
    let _registration = changes.on_error(move |error| lock(&log).push(error.to_string()));
    let mut all = changes.for_all_documents().unwrap();
    let mut socket = server.accept().await;
    socket.confirm_next().await;
    all.ensure_subscribed_now().await.unwrap();

    socket
        .send(json!([{"Type": "Error", "Exception": "Raven.Client.Exceptions.Database.DatabaseDisabledException: Database 'db' is disabled\n   at Somewhere()"}]))
        .await;
    let error = next(&mut all).await.unwrap_err();
    assert!(
        matches!(&error, Error::DatabaseDisabled { message } if message.contains("is disabled")),
        "{error:?}"
    );
    socket
        .send(json!([{"Type": "Error", "Exception": "System.InvalidOperationException: boom"}]))
        .await;
    let error = next(&mut all).await.unwrap_err();
    assert!(
        matches!(&error, Error::Server { type_name, message, .. } if type_name == "System.InvalidOperationException" && message.ends_with("boom")),
        "{error:?}"
    );
    // A notification that doesn't parse is a processing error; the stream goes on.
    socket
        .send(json!([{"Type": "DocumentChange", "Value": 5}]))
        .await;
    assert!(matches!(
        next(&mut all).await.unwrap_err(),
        Error::ChangeProcessing { .. }
    ));
    // Messages may be split across frames.
    let text = json!([document("Put", "users/9", "Users")]).to_string();
    let (head, tail) = text.split_at(10);
    socket.socket.send(Message::text(head)).await.unwrap();
    socket.socket.send(Message::text(tail)).await.unwrap();
    assert_eq!(next(&mut all).await.unwrap().id.as_deref(), Some("users/9"));
    assert_eq!(lock(&errors).len(), 3);
    store.close().await;
}

#[tokio::test]
async fn reconnects_and_subscribes_again() {
    // Node.js ChangesTest "should reconnect" (with a dropped socket instead of a restart).
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let log = statuses.clone();
    let _registration = changes.on_connection_status_changed(move |up| lock(&log).push(up));
    let mut all = changes.for_all_documents().unwrap();
    let index = changes.for_index("Orders/Totals").unwrap();
    let reconnects = changes.reconnects();
    let mut socket = server.accept().await;
    let mut first = vec![socket.confirm_next().await.0, socket.confirm_next().await.0];
    first.sort();
    assert_eq!(first, ["watch-docs", "watch-index"]);
    index.ensure_subscribed_now().await.unwrap();
    assert_eq!(*reconnects.borrow(), 1);

    drop(socket);
    // C#'s back-off: two seconds before the first retry.
    let mut socket = server.accept().await;
    let mut again = vec![socket.confirm_next().await.0, socket.confirm_next().await.0];
    again.sort();
    assert_eq!(again, first);
    changes.ensure_connected_now().await.unwrap();
    index.ensure_subscribed_now().await.unwrap();
    assert_eq!(*reconnects.borrow(), 2);
    assert_eq!(*lock(&statuses), [true, false, true]);
    // Without a node tag, the failure goes through HandleServerNotResponsive's health check.
    assert!(
        server
            .requests()
            .iter()
            .any(|path| path.ends_with("/healthcheck")),
        "{:?}",
        server.requests()
    );
    socket
        .send(json!([document("Put", "users/1", "Users")]))
        .await;
    assert_eq!(next(&mut all).await.unwrap().id.as_deref(), Some("users/1"));
    store.close().await;
    assert_eq!(lock(&statuses).last(), Some(&false));
}

#[tokio::test]
async fn closing_ends_streams_and_the_store_forgets_the_changes() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    assert_eq!(changes.id(), store.changes(Some("DB")).unwrap().id());
    let mut all = changes.for_all_documents().unwrap();
    let mut socket = server.accept().await;
    socket.confirm_next().await;
    all.ensure_subscribed_now().await.unwrap();

    changes.close().await;
    assert!(changes.is_closed());
    assert!(!changes.is_connected());
    assert!(
        tokio::time::timeout(WAIT, all.next())
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        all.ensure_subscribed_now().await,
        Err(Error::InvalidOperation { message }) if message.contains("disposed")
    ));
    assert!(matches!(
        changes.for_all_documents(),
        Err(Error::InvalidOperation { message }) if message.contains("disposed")
    ));
    assert!(matches!(
        changes.ensure_connected_now().await,
        Err(Error::InvalidOperation { .. })
    ));
    // The socket is closed.
    let closed = tokio::time::timeout(WAIT, async {
        loop {
            match socket.socket.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(closed.is_ok());

    let fresh = store.changes(None).unwrap();
    assert_ne!(fresh.id(), changes.id());
    let mut subscription = fresh.for_all_documents().unwrap();
    server.accept().await.confirm_next().await;
    subscription.ensure_subscribed_now().await.unwrap();
    // Closing the store closes its changes.
    store.close().await;
    assert!(fresh.is_closed());
    assert!(
        tokio::time::timeout(WAIT, subscription.next())
            .await
            .unwrap()
            .is_none()
    );
    assert!(store.changes(None).is_err());
}

#[tokio::test]
async fn topology_changes_are_watched_when_the_server_supports_them() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    changes.ensure_connected_now().await.unwrap();
    let mut socket = server.accept().await;
    socket.features(true, true).await;
    assert_eq!(
        socket.command().await,
        json!({"CommandId": 1, "Command": "watch-topology-change", "Param": ""})
    );
    let features = changes.supported_features().await.unwrap();
    assert!(features.topology_change && features.aggressive_caching_change);
    // A topology change notification asks the executor for the topology; with topology
    // updates off that does nothing, and nothing breaks.
    socket
        .send(json!([{"Type": "TopologyChange", "Value": {"Url": server.url, "Database": "db"}}]))
        .await;
    let all = changes.for_all_documents().unwrap();
    socket.confirm_next().await;
    all.ensure_subscribed_now().await.unwrap();
    store.close().await;
}

#[tokio::test]
async fn missing_databases_fail_for_good() {
    let missing = r#"{"Type":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException","Message":"Database 'db' does not exist.","Error":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: Database 'db' does not exist."}"#;
    let server = FakeServer::with_routes(move |path| {
        if path.starts_with("/databases/") {
            Route::Reply(
                503,
                vec![("Database-Missing", "db".to_owned())],
                missing.to_owned(),
            )
        } else {
            default_route(path)
        }
    })
    .await;
    let store = server.store();
    let changes = store.changes(None).unwrap();
    let errors = Arc::new(AtomicUsize::new(0));
    let count = errors.clone();
    let _registration = changes.on_error(move |error| {
        assert!(
            matches!(error, Error::DatabaseDoesNotExist { .. }),
            "{error:?}"
        );
        count.fetch_add(1, Ordering::SeqCst);
    });
    let all = changes.for_all_documents().unwrap();
    let error = tokio::time::timeout(WAIT, changes.ensure_connected_now())
        .await
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );
    assert!(matches!(
        all.ensure_subscribed_now().await,
        Err(Error::DatabaseDoesNotExist { .. })
    ));
    assert_eq!(errors.load(Ordering::SeqCst), 1);
    // The changes are closed, and the store forgets them.
    tokio::time::timeout(WAIT, async {
        while !changes.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_ne!(store.changes(None).unwrap().id(), changes.id());
    store.close().await;
}

fn state(status: &str, result: Value) -> String {
    json!({"Status": status, "Result": result, "Progress": null}).to_string()
}

fn bulk_result() -> Value {
    json!({"$type": "Raven.Client.Documents.Operations.BulkOperationResult, Raven.Client", "Total": 3, "Message": "done"})
}

#[tokio::test]
async fn operation_handles_follow_their_operation_through_changes() {
    let mut server = FakeServer::with_routes(|path| {
        if path.contains("/operations/state") {
            Route::Reply(200, Vec::new(), state("InProgress", Value::Null))
        } else {
            default_route(path)
        }
    })
    .await;
    let store = server.store();
    let executor = store.request_executor(None).unwrap();
    let progressed = Arc::new(AtomicUsize::new(0));
    let count = progressed.clone();
    let handle = OperationHandle::new(executor, 7, Some("A".to_owned())).on_progress(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let waiting = tokio::spawn(async move { handle.wait_for_completion().await });

    let mut socket = server.accept().await;
    let (command, param) = socket.confirm_next().await;
    assert_eq!((command.as_str(), param), ("watch-operation", json!("7")));
    // After subscribing, the handle reads the state once (the operation may be done).
    tokio::time::timeout(WAIT, async {
        while !server
            .requests()
            .iter()
            .any(|path| path.contains("/operations/state?id=7"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    socket
        .send(json!([
            {"Type": "OperationStatusChange", "Value": {"OperationId": 8, "State": {"Status": "Completed"}}},
            {"Type": "OperationStatusChange", "Value": {"OperationId": 7, "State": {"Status": "InProgress", "Progress": {"$type": "Raven.Client.Documents.Operations.DeterminateProgress, Raven.Client", "Processed": 1, "Total": 3}}}},
            {"Type": "OperationStatusChange", "Value": {"OperationId": 7, "State": {"Status": "Completed", "Result": bulk_result()}}}
        ]))
        .await;
    let result = tokio::time::timeout(WAIT, waiting)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(result, Some(OperationResult::Bulk(bulk)) if bulk.total == 3));
    assert_eq!(progressed.load(Ordering::SeqCst), 1);
    // The handle unsubscribes when done.
    assert_eq!(socket.command().await["Command"], "unwatch-operation");
    store.close().await;
}

#[tokio::test]
async fn operation_handles_poll_when_asked_to() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut server = FakeServer::with_routes(move |path| {
        if path.contains("/operations/state") {
            let status = if count.fetch_add(1, Ordering::SeqCst) == 0 {
                "InProgress"
            } else {
                "Completed"
            };
            Route::Reply(200, Vec::new(), state(status, bulk_result()))
        } else {
            default_route(path)
        }
    })
    .await;
    let store = server.store_with(
        DocumentConventions::builder()
            .operation_status_fetch_mode(OperationStatusFetchMode::Polling),
    );
    let executor = store.request_executor(None).unwrap();
    let handle = OperationHandle::new(executor.clone(), 3, Some("A".to_owned()));
    let result = tokio::time::timeout(WAIT, handle.wait_for_completion())
        .await
        .unwrap()
        .unwrap();
    assert!(result.is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // No WebSocket was opened.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), server.sockets.recv())
            .await
            .is_err()
    );
    // An executor that isn't the store's has no Changes API: it polls too.
    let standalone = RequestExecutor::create_for_single_node_without_configuration_updates(
        &server.url,
        "db",
        None,
        DocumentConventions::default(),
    )
    .unwrap();
    let handle = OperationHandle::new(standalone, 4, Some("A".to_owned()));
    assert!(
        tokio::time::timeout(WAIT, handle.wait_for_completion())
            .await
            .unwrap()
            .is_ok()
    );
    store.close().await;
}

#[tokio::test]
async fn aggressive_caching_changes_bump_the_cache_generation() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let executor = store.request_executor(None).unwrap();
    let before_listening = executor.cache().generation();
    let listening = {
        let store = store.clone();
        tokio::spawn(async move { store.listen_to_changes_and_update_the_cache("db").await })
    };
    let mut socket = server.accept().await;
    socket.features(false, true).await;
    let (command, _) = socket.confirm_next().await;
    assert_eq!(command, "watch-aggressive-caching");
    tokio::time::timeout(WAIT, listening)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    // Responses cached before listening are revalidated once.
    assert_eq!(executor.cache().generation(), before_listening + 1);
    // Listening again reuses the connection.
    store
        .listen_to_changes_and_update_the_cache("DB")
        .await
        .unwrap();
    assert_eq!(executor.cache().generation(), before_listening + 1);

    let generation = executor.cache().generation();
    socket
        .send(json!([{"Type": "AggressiveCacheChange", "Value": {}}]))
        .await;
    let bumped = tokio::time::timeout(WAIT, async {
        while executor.cache().generation() == generation {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(bumped.is_ok());

    // A dropped connection may have hidden changes: it invalidates the cache too.
    let generation = executor.cache().generation();
    drop(socket);
    let bumped = tokio::time::timeout(WAIT, async {
        while executor.cache().generation() == generation {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(bumped.is_ok());
    store.close().await;
}

#[tokio::test]
async fn servers_without_aggressive_caching_changes_use_document_and_index_changes() {
    let mut server = FakeServer::start().await;
    let store = server.store();
    let executor = store.request_executor(None).unwrap();
    let listening = {
        let store = store.clone();
        tokio::spawn(async move { store.listen_to_changes_and_update_the_cache("db").await })
    };
    let mut socket = server.accept().await;
    socket.features(false, false).await;
    let mut names = vec![socket.confirm_next().await.0, socket.confirm_next().await.0];
    names.sort();
    assert_eq!(names, ["watch-docs", "watch-indexes"]);
    tokio::time::timeout(WAIT, listening)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let generation = executor.cache().generation();
    // Only puts, deletes, completed batches and removed indexes invalidate.
    socket
        .send(json!([
            document("BulkInsertStarted", "", ""),
            {"Type": "IndexChange", "Value": {"Type": "IndexAdded", "Name": "x"}}
        ]))
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(executor.cache().generation(), generation);
    socket
        .send(json!([document("Put", "users/1", "Users")]))
        .await;
    let bumped = tokio::time::timeout(WAIT, async {
        while executor.cache().generation() == generation {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(bumped.is_ok());
    store.close().await;
}

#[test]
fn back_off_doubles_up_to_a_minute() {
    let mut delay = 1;
    let delays: Vec<_> = (0..8)
        .map(|_| {
            delay = next_reconnect_delay(delay);
            delay
        })
        .collect();
    assert_eq!(delays, [2, 4, 8, 16, 32, 60, 60, 60]);
}

#[test]
fn error_notifications_map_known_types() {
    let error = server_error(
        "Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: Database 'x' does not exist.\n   at A.B()",
        "http://a",
    );
    assert!(matches!(error, Error::DatabaseDoesNotExist { .. }));
    let error = server_error("something odd", "http://a");
    assert!(
        matches!(&error, Error::Server { type_name, .. } if type_name == "System.Exception"),
        "{error:?}"
    );
}

#[test]
fn options_compare_case_insensitively() {
    assert_eq!(
        DatabaseChangesOptions::new("Northwind", Some("A")),
        DatabaseChangesOptions::new("northwind", Some("a"))
    );
    assert_ne!(
        DatabaseChangesOptions::new("Northwind", None),
        DatabaseChangesOptions::new("Northwind", Some("A"))
    );
}

#[test]
fn commands_serialize_like_csharp() {
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let mut wire = Wire {
        outgoing: Some(sender),
        ..Wire::default()
    };
    let confirmation = wire
        .send(
            &WatchCommand::new("watch-doc", "unwatch-doc", Some("users/1".into())),
            "watch-doc",
            true,
        )
        .unwrap();
    assert_eq!(confirmation.map(|(id, _)| id), Some(1));
    assert_eq!(
        receiver.try_recv().unwrap(),
        r#"{"CommandId":1,"Command":"watch-doc","Param":"users/1"}"#
    );
    wire.send(&WatchCommand::with_values("w", "u", Vec::new()), "w", false)
        .unwrap();
    assert_eq!(
        receiver.try_recv().unwrap(),
        r#"{"CommandId":2,"Command":"w","Param":null}"#
    );
    assert!(wire.confirmations.contains_key(&1));
    assert!(!wire.confirmations.contains_key(&2));
    wire.outgoing = None;
    assert!(
        wire.send(&WatchCommand::new("w", "u", None), "w", true)
            .is_err()
    );
}

#[test]
fn changes_need_a_runtime() {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:1"])
        .database("db")
        .initialize()
        .unwrap();
    let changes = store.changes(None).unwrap();
    assert!(matches!(
        changes.for_all_documents(),
        Err(Error::InvalidOperation { message }) if message.contains("tokio runtime")
    ));
    assert!(format!("{changes:?}").contains("DatabaseChanges"));
}
