//! Port of `Raven.Client/Documents/Changes/AbstractDatabaseChanges.cs`, `DatabaseChanges.cs`,
//! `DatabaseChangesOptions.cs`, the reconnection hook of `AggressiveCacheDatabaseChanges.cs`
//! and the interfaces `IDatabaseChanges`/`ISingleNodeDatabaseChanges` (with
//! `IDocumentChanges`, `IIndexChanges`, `IOperationChanges`, `ICounterChanges`,
//! `ITimeSeriesChanges` and `IConnectableChanges`).
//!
//! One background task per [`DatabaseChanges`] (C#'s `DoWork`) owns the WebSocket: it picks
//! the node, connects, re-sends the active `watch-…` commands, reads notifications and hands
//! them to the subscriptions, and reconnects with C#'s back-off (2, 4, 8, … seconds, at most
//! 60) when the connection drops. Commands from subscriptions reach it through a channel, so
//! the order of `watch` and `unwatch` commands is the order of the calls.

use super::change_notification::{
    AggressiveCacheChange, ChangesSupportedFeatures, CounterChange, DocumentChange, IndexChange,
    TimeSeriesChange, TopologyChange,
};
use super::connection::{self, WebSocket};
use super::connection_state::{ConnectionState, Subscriber, WatchCommand};
use super::observable::{ChangesSubscription, DatabaseChange, Notification, Registration};
use super::{eq_ignore_case, replicate, require_value, starts_with_ignore_case};
use crate::documents::conventions::EntityType;
use crate::documents::events::{Event, EventRegistration};
use crate::documents::operations::OperationStatusChange;
use crate::exceptions::dispatcher::RAVEN_TYPES;
use crate::exceptions::{Error, Result};
use crate::http::{RequestExecutor, ServerNode, UpdateTopologyParameters};
use futures_util::{SinkExt as _, StreamExt as _};
use http::StatusCode;
use serde::Serialize;
use serde_json::Value;
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

/// How long a connection attempt may take (C#: 15 seconds).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a command waits for the server's confirmation (C#: 15 seconds).
const CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest wait between two connection attempts (C#: 60 seconds).
const MAX_RECONNECT_DELAY_SECONDS: u64 = 60;
/// How long `close` waits for the connection task to stop.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

static NEXT_CHANGES_ID: AtomicU64 = AtomicU64::new(1);

/// Runs once when the changes are disposed, with their [`id`](DatabaseChanges::id) (C#'s
/// `onDispose`: the store forgets them).
pub(crate) type OnDispose = Box<dyn FnOnce(u64) + Send>;

/// Port of the internal `DatabaseChangesOptions`: the key of the store's changes, compared
/// case-insensitively.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct DatabaseChangesOptions {
    database_name: String,
    node_tag: Option<String>,
}

impl DatabaseChangesOptions {
    pub(crate) fn new(database_name: &str, node_tag: Option<&str>) -> Self {
        Self {
            database_name: database_name.to_lowercase(),
            node_tag: node_tag.map(str::to_lowercase),
        }
    }
}

/// The Changes API of one database (C#'s `IDatabaseChanges`): change notifications pushed by
/// the server over one WebSocket.
///
/// Get it from [`DocumentStore::changes`](crate::DocumentStore::changes); the store keeps one
/// per database and closes it when the store closes. Clones are cheap and share the
/// connection.
///
/// The connection opens on first use (a `for_*` call or
/// [`ensure_connected_now`](Self::ensure_connected_now)) and reconnects by itself when it
/// drops, re-sending the active subscriptions. Each `for_*` method returns a
/// [`ChangesSubscription`], a stream of the matching changes.
///
/// ```no_run
/// use futures_util::StreamExt;
///
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let changes = store.changes(None)?;
/// changes.ensure_connected_now().await?;
/// let mut user = changes.for_document("users/1")?;
/// user.ensure_subscribed_now().await?;
/// if let Some(change) = user.next().await {
///     println!("{}", change?);
/// }
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct DatabaseChanges {
    inner: Arc<Inner>,
}

/// The node-specific Changes API (C#'s `ISingleNodeDatabaseChanges`): the changes of one node
/// of the database group, which adds the status changes of the operations running on that
/// node.
///
/// Get it from [`DocumentStore::changes_for_node`](crate::DocumentStore::changes_for_node). It
/// derefs to [`DatabaseChanges`] for everything else. It never fails over to another node.
#[derive(Clone)]
pub struct SingleNodeDatabaseChanges {
    changes: DatabaseChanges,
}

/// Port of the `_tcs` of `AbstractDatabaseChanges`: what `EnsureConnectedNow` waits for.
#[derive(Debug, Clone)]
enum ConnectStatus {
    Pending,
    Connected,
    Failed(Arc<Error>),
    Closed,
}

pub(crate) struct Inner {
    id: u64,
    request_executor: Arc<RequestExecutor>,
    database: String,
    node_tag: Option<String>,
    throttle_connection: bool,
    /// `AggressiveCacheDatabaseChanges.NotifyAboutReconnection`: report connection drops as
    /// errors.
    notify_about_reconnection: bool,
    shared: Mutex<Shared>,
    /// Port of `_cts`. Dropping it (with the last reference) stops the task too.
    cancel: watch::Sender<bool>,
    connection: watch::Sender<ConnectStatus>,
    /// Port of `_supportedFeaturesTcs`.
    supported_features: watch::Sender<Option<ChangesSupportedFeatures>>,
    /// Counts successful connections; operation handles re-read their state on each one
    /// (C#'s `OnReconnect` argument of `ConnectionStatusChanged`).
    reconnects: watch::Sender<u64>,
    connection_status_changed: Event<bool>,
    error: Event<Error>,
    on_dispose: Mutex<Option<OnDispose>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Shared {
    /// Set when the task starts (C#'s `EnsureRunning`); spawns the confirmation waiters.
    runtime: Option<tokio::runtime::Handle>,
    disposed: bool,
    /// Port of `_immediateConnection`: new subscriptions send their command at once.
    immediate_connection: bool,
    wire: Wire,
    /// Port of `States`, by lowercase name.
    states: HashMap<String, ConnectionState>,
    next_id: u64,
    /// Port of `_serverNode`.
    server_node: Option<ServerNode>,
}

/// The sending side of the connection: C#'s `SendAsync` state.
#[derive(Default)]
struct Wire {
    command_id: i64,
    /// Port of `_confirmations`.
    confirmations: HashMap<i64, oneshot::Sender<()>>,
    /// To the connection task; `None` while disconnected (C#'s `Connected == false`).
    outgoing: Option<mpsc::UnboundedSender<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CommandMessage<'a> {
    command_id: i64,
    command: &'a str,
    param: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a [String]>,
}

impl Wire {
    /// The synchronous part of C#'s `SendAsync`: numbers the command, registers its
    /// confirmation if asked to and queues it for the connection.
    fn send(
        &mut self,
        command: &WatchCommand,
        name: &str,
        confirm: bool,
    ) -> Result<Option<(i64, oneshot::Receiver<()>)>> {
        let Some(outgoing) = &self.outgoing else {
            return Err(not_connected());
        };
        self.command_id += 1;
        let id = self.command_id;
        let message = serde_json::to_string(&CommandMessage {
            command_id: id,
            command: name,
            param: command.value.as_deref(),
            params: command
                .values
                .as_deref()
                .filter(|values| !values.is_empty()),
        })
        .map_err(|e| Error::serialization("a Changes API command", e))?;
        let confirmation = confirm.then(|| {
            let (sender, receiver) = oneshot::channel();
            self.confirmations.insert(id, sender);
            (id, receiver)
        });
        if outgoing.send(message).is_err() {
            self.confirmations.remove(&id);
            return Err(not_connected());
        }
        Ok(confirmation)
    }
}

fn not_connected() -> Error {
    Error::InvalidOperation {
        message: "The Changes API WebSocket is not connected.".to_owned(),
    }
}

fn disposed_changes() -> Error {
    Error::InvalidOperation {
        message: "Cannot access a disposed object.\nObject name: 'DatabaseChanges'.".to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    fn is_cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    /// Port of `EnsureRunning`: starts the connection task on first use.
    fn ensure_running(self: &Arc<Self>) -> Result<()> {
        let runtime = {
            let mut shared = self.lock();
            if shared.disposed {
                return Err(disposed_changes());
            }
            if shared.runtime.is_some() {
                return Ok(());
            }
            let runtime = tokio::runtime::Handle::try_current().map_err(|_| {
                Error::invalid_operation("The Changes API must be used inside a tokio runtime.")
            })?;
            shared.runtime = Some(runtime.clone());
            runtime
        };
        let worker = Worker {
            inner: Arc::downgrade(self),
            cancel: self.cancel.subscribe(),
            executor: self.request_executor.clone(),
            database: self.database.clone(),
            node_tag: self.node_tag.clone(),
            throttle_connection: self.throttle_connection,
            notify_about_reconnection: self.notify_about_reconnection,
            client: None,
        };
        *lock(&self.worker) = Some(runtime.spawn(worker.run()));
        Ok(())
    }

    /// Port of `GetOrAddConnectionState` plus `ChangesObservable.Subscribe`.
    fn subscribe<T: DatabaseChange>(
        self: &Arc<Self>,
        name: &str,
        command: WatchCommand,
        filter: impl Fn(&T) -> bool + Send + 'static,
    ) -> Result<ChangesSubscription<T>> {
        self.ensure_running()?;
        let (sender, receiver) = mpsc::unbounded_channel::<Result<T>>();
        let key = name.to_lowercase();
        let mut shared = self.lock();
        if shared.disposed {
            return Err(disposed_changes());
        }
        shared.next_id += 1;
        let subscriber_id = shared.next_id;
        let state = self.get_or_add_state(&mut shared, &key, command);
        let changes = sender.clone();
        state.add_subscriber(Subscriber {
            id: subscriber_id,
            on_change: Box::new(move |notification| {
                if let Some(change) = T::from_notification(notification)
                    && filter(change)
                {
                    let _ = changes.send(Ok(change.clone()));
                }
            }),
            on_error: Box::new(move |error| {
                let _ = sender.send(Err(replicate(error)));
            }),
        });
        let status = state.status();
        let state_id = state.id;
        drop(shared);
        Ok(ChangesSubscription::new(
            receiver,
            status,
            Registration {
                changes: self.clone(),
                key,
                state_id,
                subscriber_id,
            },
        ))
    }

    /// Port of `GetOrAddConnectionState`: the state of `key`, created (and subscribed, when
    /// connected) if needed.
    fn get_or_add_state<'a>(
        self: &Arc<Self>,
        shared: &'a mut Shared,
        key: &str,
        command: WatchCommand,
    ) -> &'a mut ConnectionState {
        let Shared {
            runtime,
            immediate_connection,
            wire,
            states,
            next_id,
            ..
        } = shared;
        let mut is_new = false;
        let state = states.entry(key.to_owned()).or_insert_with(|| {
            is_new = true;
            *next_id += 1;
            ConnectionState::new(*next_id, command)
        });
        let status = self.connection.borrow().clone();
        if let ConnectStatus::Failed(error) = status {
            state.fail(error);
        } else if is_new && *immediate_connection {
            self.watch(wire, runtime.as_ref(), key, state);
        }
        state
    }

    /// Port of `counter.Set(counter.OnConnect())`: sends the state's `watch-…` command and
    /// records its confirmation in the state's status.
    fn watch(
        self: &Arc<Self>,
        wire: &mut Wire,
        runtime: Option<&tokio::runtime::Handle>,
        key: &str,
        state: &mut ConnectionState,
    ) {
        let generation = state.begin_attempt();
        let sent = wire.send(&state.command, state.command.watch, true);
        let (id, receiver) = match (sent, runtime) {
            (Ok(Some(confirmation)), Some(_)) => confirmation,
            (Err(error), _) => return state.end_attempt(generation, Err(Arc::new(error))),
            _ => return state.end_attempt(generation, Err(Arc::new(not_connected()))),
        };
        let Some(runtime) = runtime else {
            return;
        };
        let changes = Arc::downgrade(self);
        let key = key.to_owned();
        let state_id = state.id;
        runtime.spawn(async move {
            let result = wait_for_confirmation(id, receiver).await;
            if let Some(changes) = changes.upgrade()
                && let Some(state) = changes
                    .lock()
                    .states
                    .get_mut(&key)
                    .filter(|state| state.id == state_id)
            {
                state.end_attempt(generation, result.map_err(Arc::new));
            }
        });
    }

    /// Port of `ChangesObservable.DisposeInternal` and the state's `OnDisconnect`: the last
    /// subscription of a key sends `unwatch-…` (when connected) and removes the state.
    pub(super) fn unsubscribe(&self, key: &str, state_id: u64, subscriber_id: u64) {
        let mut shared = self.lock();
        let Shared { wire, states, .. } = &mut *shared;
        let Some(state) = states.get_mut(key).filter(|state| state.id == state_id) else {
            return;
        };
        if state.remove_subscriber(subscriber_id) != Some(0) {
            return;
        }
        if wire.outgoing.is_some() {
            // C# awaits the confirmation and ignores a failure: a dropped connection drops
            // the subscriptions with it.
            let _ = wire.send(&state.command, state.command.unwatch, false);
        }
        if let Some(mut state) = states.remove(key) {
            state.dispose();
        }
    }

    /// The connection is up: re-subscribe every state, then tell whoever waits (C#'s loop
    /// over `States` after `ConnectAsync`, and `ConnectionStatusChanged` with `OnReconnect`).
    fn on_connected(self: &Arc<Self>, outgoing: mpsc::UnboundedSender<String>) {
        {
            let mut shared = self.lock();
            if shared.disposed {
                return;
            }
            let Shared {
                runtime,
                immediate_connection,
                wire,
                states,
                ..
            } = &mut *shared;
            wire.outgoing = Some(outgoing);
            *immediate_connection = true;
            for (key, state) in states.iter_mut() {
                self.watch(wire, runtime.as_ref(), key, state);
            }
        }
        self.connection.send_replace(ConnectStatus::Connected);
        self.reconnects.send_modify(|count| *count += 1);
        self.connection_status_changed.invoke(&true);
    }

    /// The connection dropped: pending confirmations are canceled (C#'s `finally` block), and
    /// `EnsureConnectedNow` waits again.
    fn on_disconnected(&self, was_connected: bool) {
        {
            let mut shared = self.lock();
            shared.wire.outgoing = None;
            shared.wire.confirmations.clear();
            shared.immediate_connection = false;
        }
        self.connection.send_if_modified(|status| {
            if matches!(status, ConnectStatus::Connected) {
                *status = ConnectStatus::Pending;
                return true;
            }
            false
        });
        if was_connected {
            self.connection_status_changed.invoke(&false);
        }
    }

    /// The connection can't recover (C#'s `_tcs.TrySetException` after `NotifyAboutError`).
    fn fail(&self, error: Error) {
        let error = Arc::new(error);
        self.notify_about_error_shared(&error);
        self.connection.send_if_modified(|status| {
            if matches!(status, ConnectStatus::Closed | ConnectStatus::Failed(_)) {
                return false;
            }
            *status = ConnectStatus::Failed(error.clone());
            true
        });
    }

    /// Port of `NotifyAboutError`: the `OnError` handlers, then every subscription.
    fn notify_about_error(&self, error: Error) {
        self.notify_about_error_shared(&Arc::new(error));
    }

    fn notify_about_error_shared(&self, error: &Arc<Error>) {
        if self.is_cancelled() {
            return;
        }
        self.error.invoke(error);
        let mut shared = self.lock();
        for state in shared.states.values_mut() {
            state.error(error);
        }
    }

    /// Port of `Dispose` (without waiting for the task, which `close` does).
    fn dispose(&self) {
        let states = {
            let mut shared = self.lock();
            if shared.disposed {
                return;
            }
            shared.disposed = true;
            shared.wire.confirmations.clear();
            shared.wire.outgoing = None;
            shared.immediate_connection = false;
            std::mem::take(&mut shared.states)
        };
        self.cancel.send_replace(true);
        for (_, mut state) in states {
            state.dispose();
        }
        self.connection.send_if_modified(|status| {
            if matches!(status, ConnectStatus::Failed(_) | ConnectStatus::Closed) {
                return false;
            }
            *status = ConnectStatus::Closed;
            true
        });
        self.connection_status_changed.invoke(&false);
        let on_dispose = lock(&self.on_dispose).take();
        if let Some(on_dispose) = on_dispose {
            on_dispose(self.id);
        }
    }

    /// Port of the body of `ProcessChanges` for one parsed message: an array of notifications.
    fn process_message(self: &Arc<Self>, message: Value, url: &str) {
        match message {
            Value::Array(items) => {
                for item in items {
                    self.process_notification(item, url);
                }
            }
            item @ Value::Object(_) => self.process_notification(item, url),
            _ => {}
        }
    }

    fn process_notification(self: &Arc<Self>, item: Value, url: &str) {
        let Value::Object(mut json) = item else {
            return;
        };
        if matches!(json.get("TopologyChange"), Some(Value::Bool(_))) {
            match serde_json::from_value(Value::Object(json)) {
                Ok(features) => self.on_supported_features(features),
                Err(e) => self.notify_about_error(processing_error(&e)),
            }
            return;
        }
        let Some(Value::String(kind)) = json.remove("Type") else {
            return;
        };
        match kind.as_str() {
            "Error" => {
                let exception = json
                    .get("Exception")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.notify_about_error(server_error(exception, url));
            }
            "Confirm" => {
                if let Some(id) = json.get("CommandId").and_then(Value::as_i64)
                    && let Some(confirmation) = self.lock().wire.confirmations.remove(&id)
                {
                    let _ = confirmation.send(());
                }
            }
            _ => {
                let value = json.remove("Value").unwrap_or(Value::Null);
                if let Err(error) = self.notify_subscribers(&kind, value) {
                    self.notify_about_error(processing_error(&error));
                }
            }
        }
    }

    /// Port of `NotifySubscribers`.
    fn notify_subscribers(self: &Arc<Self>, kind: &str, value: Value) -> Result<()> {
        fn parse<T: serde::de::DeserializeOwned>(kind: &str, value: Value) -> Result<T> {
            serde_json::from_value(value).map_err(|e| Error::deserialization(kind, e))
        }
        let notification = match kind {
            "AggressiveCacheChange" => Notification::AggressiveCache,
            "DocumentChange" => Notification::Document(parse::<DocumentChange>(kind, value)?),
            "CounterChange" => Notification::Counter(parse::<CounterChange>(kind, value)?),
            "TimeSeriesChange" => Notification::TimeSeries(parse::<TimeSeriesChange>(kind, value)?),
            "IndexChange" => Notification::Index(parse::<IndexChange>(kind, value)?),
            "OperationStatusChange" => {
                Notification::Operation(parse::<OperationStatusChange>(kind, value)?)
            }
            "TopologyChange" => {
                let change = parse::<TopologyChange>(kind, value)?;
                let node = ServerNode::new(
                    change.url.unwrap_or_default(),
                    change.database.unwrap_or_default(),
                );
                self.update_topology(node, "topology-change-notification");
                return Ok(());
            }
            other => return Err(Error::not_supported(other)),
        };
        let shared = self.lock();
        for state in shared.states.values() {
            state.send(&notification);
        }
        Ok(())
    }

    /// The constructor's continuation on `GetSupportedFeaturesAsync`: when the server sends
    /// topology changes, watch them and refresh the topology once.
    fn on_supported_features(self: &Arc<Self>, features: ChangesSupportedFeatures) {
        let first = self.supported_features.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(features);
            true
        });
        if !first || !features.topology_change {
            return;
        }
        let server_node = {
            let mut shared = self.lock();
            if shared.disposed {
                return;
            }
            self.get_or_add_state(
                &mut shared,
                "topology",
                WatchCommand::new("watch-topology-change", "", Some(String::new())),
            );
            shared.server_node.clone()
        };
        if let Some(node) = server_node {
            self.update_topology(node, "watch-topology-change");
        }
    }

    /// Starts a forced topology update from `node` without waiting for it.
    fn update_topology(&self, node: ServerNode, debug_tag: &'static str) {
        let Some(runtime) = self.lock().runtime.clone() else {
            return;
        };
        let executor = self.request_executor.clone();
        runtime.spawn(async move {
            let _ = executor
                .update_topology(
                    UpdateTopologyParameters::new(node)
                        .with_timeout(Some(Duration::ZERO))
                        .with_force_update(true)
                        .with_debug_tag(debug_tag),
                )
                .await;
        });
    }
}

/// Waits for the server's `Confirm` of command `id` (the end of C#'s `SendAsync`).
async fn wait_for_confirmation(id: i64, receiver: oneshot::Receiver<()>) -> Result<()> {
    match tokio::time::timeout(CONFIRMATION_TIMEOUT, receiver).await {
        Ok(Ok(())) => Ok(()),
        // C#'s TaskCanceledException: the connection dropped or the changes were closed.
        Ok(Err(_)) => Err(Error::InvalidOperation {
            message: format!(
                "The Changes API connection closed before command #{id} was confirmed."
            ),
        }),
        Err(_) => Err(Error::Timeout {
            message: format!("Did not get a confirmation for command #{id}"),
        }),
    }
}

/// C#'s `ChangeProcessingException`, as subscriptions see it.
fn processing_error(error: &dyn fmt::Display) -> Error {
    Error::ChangeProcessing {
        message: format!("There was an error during notification processing: {error}"),
    }
}

/// Port of `ProcessErrorNotification`. The server sends the exception's `ToString()`
/// (`"Namespace.Type: message\n   at …"`); C# raises it as a plain `Exception`. Here a
/// `Raven.Client` exception type becomes its variant (as the exception dispatcher maps HTTP
/// errors) and anything else [`Error::Server`], with the whole text as the message.
fn server_error(exception: &str, url: &str) -> Error {
    let type_name = exception
        .lines()
        .next()
        .and_then(|line| line.split_once(':'))
        .map(|(name, _)| name.trim())
        .filter(|name| {
            !name.is_empty() && name.contains('.') && !name.contains(char::is_whitespace)
        });
    if let Some(name) = type_name
        && let Some((_, create)) = RAVEN_TYPES.iter().find(|(known, _)| *known == name)
    {
        return create(exception.to_owned());
    }
    tracing::debug!(url, exception, "error notification from the Changes API");
    Error::Server {
        type_name: type_name.unwrap_or("System.Exception").to_owned(),
        message: exception.to_owned(),
        status: StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Port of C#'s back-off: `timerInSec = Math.Min(timerInSec * 2, 60)`.
fn next_reconnect_delay(seconds: u64) -> u64 {
    (seconds * 2).min(MAX_RECONNECT_DELAY_SECONDS)
}

/// Waits until the changes are closed (or dropped).
async fn cancelled(cancel: &watch::Receiver<bool>) {
    let mut cancel = cancel.clone();
    let _ = cancel.wait_for(|cancelled| *cancelled).await;
}

/// How one connection ended.
enum Outcome {
    /// The changes were closed.
    Cancelled,
    /// The connection failed or dropped; reconnect.
    Dropped(Error),
}

/// Port of `DoWork`, `ProcessChanges` and `ReconnectClient`: the connection task. It holds
/// only a weak reference to the changes, so dropping every handle stops it.
struct Worker {
    inner: Weak<Inner>,
    cancel: watch::Receiver<bool>,
    executor: Arc<RequestExecutor>,
    database: String,
    node_tag: Option<String>,
    throttle_connection: bool,
    notify_about_reconnection: bool,
    client: Option<reqwest::Client>,
}

impl Worker {
    async fn run(mut self) {
        let selected = tokio::select! {
            biased;
            _ = cancelled(&self.cancel) => return,
            selected = self.select_node() => selected,
        };
        let (node_index, mut server_node) = match selected {
            Ok(selected) => selected,
            Err(error) => {
                if let Some(inner) = self.inner.upgrade() {
                    inner.connection_status_changed.invoke(&false);
                    inner.fail(error);
                    inner.dispose();
                }
                return;
            }
        };
        self.remember_node(&server_node);

        let mut delay = 1;
        let mut was_connected = false;
        let mut url = String::new();
        loop {
            if *self.cancel.borrow() {
                return;
            }
            let outcome = self
                .connect_and_process(&server_node, &mut url, &mut delay, &mut was_connected)
                .await;
            let error = match outcome {
                Outcome::Cancelled => return,
                Outcome::Dropped(error) => error,
            };
            tracing::debug!(url = %url, error = %error, "the Changes API connection dropped");
            {
                let Some(inner) = self.inner.upgrade() else {
                    return;
                };
                if self.notify_about_reconnection {
                    inner.notify_about_error(replicate(&error));
                }
                inner.on_disconnected(was_connected);
            }
            was_connected = false;
            let recovered = tokio::select! {
                biased;
                _ = cancelled(&self.cancel) => return,
                recovered = self.recover(&url, &server_node, node_index, &error) => recovered,
            };
            match recovered {
                // C# keeps the old node index here.
                Ok(Some(node)) => {
                    server_node = node;
                    self.remember_node(&server_node);
                }
                Ok(None) => {}
                Err(fatal) => {
                    if let Some(inner) = self.inner.upgrade() {
                        inner.fail(fatal);
                        inner.dispose();
                    }
                    return;
                }
            }
            delay = next_reconnect_delay(delay);
            tokio::select! {
                biased;
                _ = cancelled(&self.cancel) => return,
                _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
            }
        }
    }

    /// The node `DoWork` starts with: the requested node for node-specific changes (unless
    /// topology updates are off), otherwise the preferred node.
    async fn select_node(&self) -> Result<(usize, ServerNode)> {
        match &self.node_tag {
            Some(tag) if !self.executor.conventions().disable_topology_updates() => {
                self.executor.requested_node(tag).await
            }
            _ => self.executor.preferred_node().await,
        }
    }

    fn remember_node(&self, node: &ServerNode) {
        if let Some(inner) = self.inner.upgrade() {
            inner.lock().server_node = Some(node.clone());
        }
    }

    /// The `catch (Exception e)` block of `DoWork`: fail over (or refresh the node's topology
    /// for node-specific changes). `Ok(Some(node))` switches nodes; an error means the
    /// database is gone.
    async fn recover(
        &self,
        url: &str,
        node: &ServerNode,
        node_index: usize,
        error: &Error,
    ) -> Result<Option<ServerNode>> {
        let result = match &self.node_tag {
            // Without a node tag, fail over like any request.
            None => self
                .executor
                .handle_server_not_responsive(url, node, node_index, error)
                .await
                .map(Some),
            // With one, stay on the node: the operations it watches run there.
            Some(_) => self
                .executor
                .update_topology(
                    UpdateTopologyParameters::new(node.clone())
                        .with_timeout(Some(Duration::ZERO))
                        .with_force_update(true)
                        .with_debug_tag(format!(
                            "changes-api-connection-failure-{}",
                            self.database
                        )),
                )
                .await
                .map(|_| None),
        };
        match result {
            Err(error @ Error::DatabaseDoesNotExist { .. }) => Err(error),
            // The server may be down: keep trying until it is back.
            Err(_) => Ok(None),
            Ok(node) => Ok(node),
        }
    }

    fn client(&mut self) -> Result<reqwest::Client> {
        if let Some(client) = &self.client {
            return Ok(client.clone());
        }
        let client = connection::create_client(self.executor.certificate())?;
        self.client = Some(client.clone());
        Ok(client)
    }

    /// One pass of `DoWork`'s loop: connect, re-subscribe, then read until the connection
    /// drops.
    async fn connect_and_process(
        &mut self,
        server_node: &ServerNode,
        url: &mut String,
        delay: &mut u64,
        was_connected: &mut bool,
    ) -> Outcome {
        *url = connection::changes_url(&server_node.url, &self.database, self.throttle_connection);
        let client = match self.client() {
            Ok(client) => client,
            Err(error) => return Outcome::Dropped(error),
        };
        let connect = tokio::time::timeout(CONNECT_TIMEOUT, connection::connect(&client, url));
        let mut socket = tokio::select! {
            biased;
            _ = cancelled(&self.cancel) => return Outcome::Cancelled,
            connected = connect => match connected {
                Ok(Ok(socket)) => socket,
                Ok(Err(error)) => return Outcome::Dropped(error),
                Err(_) => {
                    return Outcome::Dropped(connection::failed(
                        url,
                        format!("Could not connect to {url} within {} seconds.", CONNECT_TIMEOUT.as_secs()),
                    ));
                }
            },
        };
        *delay = 1;
        *was_connected = true;
        let (outgoing, mut commands) = mpsc::unbounded_channel();
        match self.inner.upgrade() {
            Some(inner) => inner.on_connected(outgoing),
            None => return Outcome::Cancelled,
        }
        let outcome = self.process_changes(&mut socket, &mut commands, url).await;
        if matches!(outcome, Outcome::Cancelled) {
            let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
        }
        outcome
    }

    /// Port of `ProcessChanges`: sends queued commands and reads notifications until the
    /// connection drops or the changes are closed.
    async fn process_changes(
        &mut self,
        socket: &mut WebSocket,
        commands: &mut mpsc::UnboundedReceiver<String>,
        url: &str,
    ) -> Outcome {
        let mut buffer = Vec::new();
        loop {
            tokio::select! {
                biased;
                _ = cancelled(&self.cancel) => return Outcome::Cancelled,
                Some(command) = commands.recv() => {
                    if let Err(error) = socket.send(Message::text(command)).await {
                        return Outcome::Dropped(websocket_error(url, &error));
                    }
                }
                message = socket.next() => {
                    let data = match message {
                        None => {
                            return Outcome::Dropped(connection::failed(
                                url,
                                "The server closed the Changes API connection.".to_owned(),
                            ));
                        }
                        Some(Err(error)) => return Outcome::Dropped(websocket_error(url, &error)),
                        Some(Ok(Message::Text(text))) => text.as_bytes().to_vec(),
                        Some(Ok(Message::Binary(data))) => data.to_vec(),
                        Some(Ok(Message::Close(frame))) => {
                            let reason = frame
                                .map(|frame| format!(": {} {}", frame.code, frame.reason))
                                .unwrap_or_default();
                            return Outcome::Dropped(connection::failed(
                                url,
                                format!("The server closed the Changes API connection{reason}."),
                            ));
                        }
                        Some(Ok(_)) => continue,
                    };
                    buffer.extend_from_slice(&data);
                    if !self.process_buffer(&mut buffer, url) {
                        return Outcome::Cancelled;
                    }
                }
            }
        }
    }

    /// Parses the complete JSON values in `buffer` and processes them, keeping an incomplete
    /// trailing value for the next message (C# reads the messages as one stream). Returns
    /// false when the changes are gone.
    fn process_buffer(&self, buffer: &mut Vec<u8>, url: &str) -> bool {
        let Some(inner) = self.inner.upgrade() else {
            return false;
        };
        let mut consumed = 0;
        let mut messages = Vec::new();
        {
            let mut values = serde_json::Deserializer::from_slice(buffer).into_iter::<Value>();
            loop {
                match values.next() {
                    Some(Ok(value)) => {
                        consumed = values.byte_offset();
                        messages.push(value);
                    }
                    Some(Err(error)) if error.is_eof() => break,
                    Some(Err(error)) => {
                        consumed = buffer.len();
                        inner.notify_about_error(processing_error(&error));
                        break;
                    }
                    None => {
                        consumed = buffer.len();
                        break;
                    }
                }
            }
        }
        buffer.drain(..consumed);
        for message in messages {
            inner.process_message(message, url);
        }
        true
    }
}

fn websocket_error(url: &str, error: &dyn fmt::Display) -> Error {
    connection::failed(url, format!("The Changes API connection failed: {error}"))
}

impl DatabaseChanges {
    /// Port of the `DatabaseChanges` constructor. `on_dispose` runs once when the changes are
    /// closed or fail for good (the store forgets them).
    pub(crate) fn new(
        request_executor: Arc<RequestExecutor>,
        database: String,
        node_tag: Option<String>,
        on_dispose: Option<OnDispose>,
    ) -> Self {
        Self::create(request_executor, database, node_tag, on_dispose, false)
    }

    /// Port of `AggressiveCacheDatabaseChanges`: also reports connection drops as errors, so
    /// aggressively cached responses are invalidated.
    pub(crate) fn for_aggressive_cache(
        request_executor: Arc<RequestExecutor>,
        database: String,
        on_dispose: Option<OnDispose>,
    ) -> Self {
        Self::create(request_executor, database, None, on_dispose, true)
    }

    fn create(
        request_executor: Arc<RequestExecutor>,
        database: String,
        node_tag: Option<String>,
        on_dispose: Option<OnDispose>,
        notify_about_reconnection: bool,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                id: NEXT_CHANGES_ID.fetch_add(1, Ordering::Relaxed),
                request_executor,
                database,
                node_tag,
                throttle_connection: false,
                notify_about_reconnection,
                shared: Mutex::new(Shared::default()),
                cancel: watch::Sender::new(false),
                connection: watch::Sender::new(ConnectStatus::Pending),
                supported_features: watch::Sender::new(None),
                reconnects: watch::Sender::new(0),
                connection_status_changed: Event::new(),
                error: Event::new(),
                on_dispose: Mutex::new(on_dispose),
                worker: Mutex::new(None),
            }),
        }
    }

    /// Identifies this instance (the store forgets only the instance that closed).
    pub(crate) fn id(&self) -> u64 {
        self.inner.id
    }

    /// The database whose changes these are.
    pub fn database(&self) -> &str {
        &self.inner.database
    }

    /// Port of `Connected`: whether the WebSocket is open.
    pub fn is_connected(&self) -> bool {
        self.inner.lock().wire.outgoing.is_some()
    }

    /// Port of `EnsureConnectedNow`: connects if needed and waits until the WebSocket is open.
    ///
    /// While the server can't be reached it keeps waiting (the connection retries with a
    /// back-off); wrap it in a timeout if needed. Fails when the connection can't recover
    /// (for example [`Error::DatabaseDoesNotExist`]) or the changes were closed.
    pub async fn ensure_connected_now(&self) -> Result<()> {
        if let ConnectStatus::Failed(error) = &*self.inner.connection.borrow() {
            return Err(replicate(error));
        }
        self.inner.ensure_running()?;
        let mut status = self.inner.connection.subscribe();
        let status = match status
            .wait_for(|status| !matches!(status, ConnectStatus::Pending))
            .await
        {
            Ok(status) => status.clone(),
            Err(_) => ConnectStatus::Closed,
        };
        match status {
            ConnectStatus::Connected => Ok(()),
            ConnectStatus::Failed(error) => Err(replicate(&error)),
            ConnectStatus::Pending | ConnectStatus::Closed => Err(disposed_changes()),
        }
    }

    /// Port of the `ConnectionStatusChanged` event: `handler` runs with `true` each time the
    /// WebSocket (re)connects, and with `false` when it drops or the changes close.
    pub fn on_connection_status_changed(
        &self,
        handler: impl Fn(bool) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner
            .connection_status_changed
            .add(move |connected: &bool| handler(*connected))
    }

    /// Port of the `OnError` event: `handler` runs for each error the connection reports (an
    /// error notification from the server, a notification that can't be processed, or a
    /// failure the connection can't recover from). Subscriptions get the same errors.
    pub fn on_error(&self, handler: impl Fn(&Error) + Send + Sync + 'static) -> EventRegistration {
        self.inner.error.add(handler)
    }

    /// Port of `ForDocument`: changes of the document `id` (compared case-insensitively).
    pub fn for_document(&self, id: &str) -> Result<ChangesSubscription<DocumentChange>> {
        require_value(id, "docId")?;
        let expected = id.to_owned();
        self.inner.subscribe(
            &format!("docs/{id}"),
            WatchCommand::new("watch-doc", "unwatch-doc", Some(id.to_owned())),
            move |change: &DocumentChange| {
                change
                    .id
                    .as_deref()
                    .is_some_and(|id| eq_ignore_case(id, &expected))
            },
        )
    }

    /// Port of `ForAllDocuments`: changes of every document.
    pub fn for_all_documents(&self) -> Result<ChangesSubscription<DocumentChange>> {
        self.inner.subscribe(
            "all-docs",
            WatchCommand::new("watch-docs", "unwatch-docs", None),
            |_: &DocumentChange| true,
        )
    }

    /// Port of `ForDocumentsStartingWith`: changes of the documents whose id starts with
    /// `prefix` (case-insensitively).
    pub fn for_documents_starting_with(
        &self,
        prefix: &str,
    ) -> Result<ChangesSubscription<DocumentChange>> {
        require_value(prefix, "docIdPrefix")?;
        let expected = prefix.to_owned();
        self.inner.subscribe(
            &format!("prefixes/{prefix}"),
            WatchCommand::new("watch-prefix", "unwatch-prefix", Some(prefix.to_owned())),
            move |change: &DocumentChange| {
                change
                    .id
                    .as_deref()
                    .is_some_and(|id| starts_with_ignore_case(id, &expected))
            },
        )
    }

    /// Port of `ForDocumentsInCollection(string)`: changes of the documents in the collection
    /// `name` (compared case-insensitively).
    pub fn for_documents_in_collection(
        &self,
        name: &str,
    ) -> Result<ChangesSubscription<DocumentChange>> {
        require_value(name, "collectionName")?;
        let expected = name.to_owned();
        self.inner.subscribe(
            &format!("collections/{name}"),
            WatchCommand::new(
                "watch-collection",
                "unwatch-collection",
                Some(name.to_owned()),
            ),
            move |change: &DocumentChange| {
                change
                    .collection_name
                    .as_deref()
                    .is_some_and(|collection| eq_ignore_case(&expected, collection))
            },
        )
    }

    /// Port of `ForDocumentsInCollection<TEntity>()`: changes of the documents in the
    /// collection the conventions give `T`.
    pub fn for_documents_in_collection_of<T: ?Sized + Any>(
        &self,
    ) -> Result<ChangesSubscription<DocumentChange>> {
        let name = self
            .inner
            .request_executor
            .conventions()
            .collection_name(&EntityType::of::<T>())?
            .unwrap_or_default();
        self.for_documents_in_collection(&name)
    }

    /// Port of `ForIndex`: changes of the index `name` (compared case-insensitively).
    pub fn for_index(&self, name: &str) -> Result<ChangesSubscription<IndexChange>> {
        require_value(name, "indexName")?;
        let expected = name.to_owned();
        self.inner.subscribe(
            &format!("indexes/{name}"),
            WatchCommand::new("watch-index", "unwatch-index", Some(name.to_owned())),
            move |change: &IndexChange| {
                change
                    .name
                    .as_deref()
                    .is_some_and(|name| eq_ignore_case(name, &expected))
            },
        )
    }

    /// Port of `ForAllIndexes`: changes of every index.
    pub fn for_all_indexes(&self) -> Result<ChangesSubscription<IndexChange>> {
        self.inner.subscribe(
            "all-indexes",
            WatchCommand::new("watch-indexes", "unwatch-indexes", None),
            |_: &IndexChange| true,
        )
    }

    /// Port of `ForAllCounters`: changes of every counter.
    pub fn for_all_counters(&self) -> Result<ChangesSubscription<CounterChange>> {
        self.inner.subscribe(
            "all-counters",
            WatchCommand::new("watch-counters", "unwatch-counters", None),
            |_: &CounterChange| true,
        )
    }

    /// Port of `ForCounter`: changes of the counters named `name`, in any document.
    pub fn for_counter(&self, name: &str) -> Result<ChangesSubscription<CounterChange>> {
        require_value(name, "counterName")?;
        let expected = name.to_owned();
        self.inner.subscribe(
            &format!("counter/{name}"),
            WatchCommand::new("watch-counter", "unwatch-counter", Some(name.to_owned())),
            move |change: &CounterChange| {
                change
                    .name
                    .as_deref()
                    .is_some_and(|name| eq_ignore_case(&expected, name))
            },
        )
    }

    /// Port of `ForCounterOfDocument`: changes of the counter `name` of the document
    /// `document_id`.
    pub fn for_counter_of_document(
        &self,
        document_id: &str,
        name: &str,
    ) -> Result<ChangesSubscription<CounterChange>> {
        require_value(document_id, "documentId")?;
        require_value(name, "counterName")?;
        let (expected_document, expected_name) = (document_id.to_owned(), name.to_owned());
        self.inner.subscribe(
            &format!("document/{document_id}/counter/{name}"),
            WatchCommand::with_values(
                "watch-document-counter",
                "unwatch-document-counter",
                vec![document_id.to_owned(), name.to_owned()],
            ),
            move |change: &CounterChange| {
                change
                    .name
                    .as_deref()
                    .is_some_and(|name| eq_ignore_case(&expected_name, name))
                    && change
                        .document_id
                        .as_deref()
                        .is_some_and(|id| eq_ignore_case(&expected_document, id))
            },
        )
    }

    /// Port of `ForCountersOfDocument`: changes of every counter of the document
    /// `document_id`.
    pub fn for_counters_of_document(
        &self,
        document_id: &str,
    ) -> Result<ChangesSubscription<CounterChange>> {
        require_value(document_id, "documentId")?;
        let expected = document_id.to_owned();
        self.inner.subscribe(
            &format!("document/{document_id}/counter"),
            WatchCommand::new(
                "watch-document-counters",
                "unwatch-document-counters",
                Some(document_id.to_owned()),
            ),
            move |change: &CounterChange| {
                change
                    .document_id
                    .as_deref()
                    .is_some_and(|id| eq_ignore_case(&expected, id))
            },
        )
    }

    /// Port of `ForAllTimeSeries`: changes of every time series.
    pub fn for_all_time_series(&self) -> Result<ChangesSubscription<TimeSeriesChange>> {
        self.inner.subscribe(
            "all-timeseries",
            WatchCommand::new("watch-all-timeseries", "unwatch-all-timeseries", None),
            |_: &TimeSeriesChange| true,
        )
    }

    /// Port of `ForTimeSeries`: changes of the time series named `name`, in any document.
    pub fn for_time_series(&self, name: &str) -> Result<ChangesSubscription<TimeSeriesChange>> {
        require_value(name, "timeSeriesName")?;
        let expected = name.to_owned();
        self.inner.subscribe(
            &format!("timeseries/{name}"),
            WatchCommand::new(
                "watch-timeseries",
                "unwatch-timeseries",
                Some(name.to_owned()),
            ),
            move |change: &TimeSeriesChange| {
                change
                    .name
                    .as_deref()
                    .is_some_and(|name| eq_ignore_case(&expected, name))
            },
        )
    }

    /// Port of `ForTimeSeriesOfDocument(documentId, timeSeriesName)`: changes of the time
    /// series `name` of the document `document_id`.
    pub fn for_time_series_of_document(
        &self,
        document_id: &str,
        name: &str,
    ) -> Result<ChangesSubscription<TimeSeriesChange>> {
        require_value(document_id, "documentId")?;
        require_value(name, "timeSeriesName")?;
        let (expected_document, expected_name) = (document_id.to_owned(), name.to_owned());
        self.inner.subscribe(
            &format!("document/{document_id}/timeseries/{name}"),
            WatchCommand::with_values(
                "watch-document-timeseries",
                "unwatch-document-timeseries",
                vec![document_id.to_owned(), name.to_owned()],
            ),
            move |change: &TimeSeriesChange| {
                change
                    .name
                    .as_deref()
                    .is_some_and(|name| eq_ignore_case(&expected_name, name))
                    && change
                        .document_id
                        .as_deref()
                        .is_some_and(|id| eq_ignore_case(&expected_document, id))
            },
        )
    }

    /// Port of `ForTimeSeriesOfDocument(documentId)`: changes of every time series of the
    /// document `document_id`.
    pub fn for_all_time_series_of_document(
        &self,
        document_id: &str,
    ) -> Result<ChangesSubscription<TimeSeriesChange>> {
        require_value(document_id, "documentId")?;
        let expected = document_id.to_owned();
        self.inner.subscribe(
            &format!("document/{document_id}/timeseries"),
            WatchCommand::new(
                "watch-all-document-timeseries",
                "unwatch-all-document-timeseries",
                Some(document_id.to_owned()),
            ),
            move |change: &TimeSeriesChange| {
                change
                    .document_id
                    .as_deref()
                    .is_some_and(|id| eq_ignore_case(&expected, id))
            },
        )
    }

    /// Port of the internal `ForAggressiveCaching`: one notification per change that may
    /// invalidate aggressively cached responses.
    pub(crate) fn for_aggressive_caching(
        &self,
    ) -> Result<ChangesSubscription<AggressiveCacheChange>> {
        self.inner.subscribe(
            "aggressive-caching",
            WatchCommand::new(
                "watch-aggressive-caching",
                "unwatch-aggressive-caching",
                None,
            ),
            |_: &AggressiveCacheChange| true,
        )
    }

    /// Port of `GetSupportedFeaturesAsync`: what the server announced when the connection
    /// opened.
    pub(crate) async fn supported_features(&self) -> Result<ChangesSupportedFeatures> {
        let mut features = self.inner.supported_features.subscribe();
        match features.wait_for(Option::is_some).await {
            Ok(features) => Ok(features.unwrap_or_default()),
            Err(_) => Err(disposed_changes()),
        }
    }

    /// A receiver that changes each time the WebSocket (re)connects.
    pub(crate) fn reconnects(&self) -> watch::Receiver<u64> {
        self.inner.reconnects.subscribe()
    }

    /// Port of `Dispose`: unsubscribes everything (the subscriptions' streams end), closes the
    /// WebSocket and stops reconnecting. The store forgets these changes, so
    /// [`DocumentStore::changes`](crate::DocumentStore::changes) returns new ones afterwards.
    /// Calling it again does nothing.
    pub async fn close(&self) {
        self.inner.dispose();
        let worker = lock(&self.inner.worker).take();
        if let Some(worker) = worker {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, worker).await;
        }
    }

    /// Whether [`close`](Self::close) was called, or the connection failed for good.
    pub fn is_closed(&self) -> bool {
        self.inner.lock().disposed
    }
}

impl fmt::Debug for DatabaseChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseChanges")
            .field("database", &self.inner.database)
            .field("node_tag", &self.inner.node_tag)
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl SingleNodeDatabaseChanges {
    pub(crate) fn new(changes: DatabaseChanges) -> Self {
        Self { changes }
    }

    /// The node these changes come from.
    pub fn node_tag(&self) -> &str {
        self.changes.inner.node_tag.as_deref().unwrap_or_default()
    }

    /// The changes as [`DatabaseChanges`].
    pub fn as_database_changes(&self) -> &DatabaseChanges {
        &self.changes
    }

    /// Port of `ForOperationId`: status changes of the operation `operation_id` running on
    /// this node.
    pub fn for_operation_id(
        &self,
        operation_id: i64,
    ) -> Result<ChangesSubscription<OperationStatusChange>> {
        self.changes.inner.subscribe(
            &format!("operations/{operation_id}"),
            WatchCommand::new(
                "watch-operation",
                "unwatch-operation",
                Some(operation_id.to_string()),
            ),
            move |change: &OperationStatusChange| change.operation_id == operation_id,
        )
    }

    /// Port of `ForAllOperations`: status changes of every operation running on this node.
    pub fn for_all_operations(&self) -> Result<ChangesSubscription<OperationStatusChange>> {
        self.changes.inner.subscribe(
            "all-operations",
            WatchCommand::new("watch-operations", "unwatch-operations", None),
            |_: &OperationStatusChange| true,
        )
    }
}

impl Deref for SingleNodeDatabaseChanges {
    type Target = DatabaseChanges;

    fn deref(&self) -> &DatabaseChanges {
        &self.changes
    }
}

impl fmt::Debug for SingleNodeDatabaseChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SingleNodeDatabaseChanges")
            .field(&self.changes)
            .finish()
    }
}

#[cfg(test)]
mod tests;
