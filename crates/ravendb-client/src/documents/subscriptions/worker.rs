//! Port of `Raven.Client/Documents/Subscriptions/AbstractSubscriptionWorker.cs` and
//! `SubscriptionWorker.cs`: the worker that connects to a subscription over TCP, receives its
//! batches, runs the batch processor and acknowledges each batch (ADR-0011).
//!
//! The worker reports what it's doing through [`SubscriptionWorker::status`] and
//! [`SubscriptionWorker::on_state_changed`] (RavenDB 7.2, `worker_status.rs`).
//!
//! `AbstractSubscriptionWorker`'s virtual methods (`TrySetRedirectNodeOnConnectToServerAsync`,
//! `HandleSubscriberError`, `SendAckAsync`, `PrepareBatchAsync`, `CheckIfShouldReconnectWorker`
//! and the `Handle…` methods, `GetTimeToWaitBeforeConnectionRetry`, `TrySetRedirectNode`) are
//! here with `SubscriptionWorker<T>`'s behavior. Their other implementation is the server's
//! `ShardedSubscriptionWorker`, which an orchestrator node uses to read from each shard; a
//! client never runs it. A worker on a sharded database talks to an orchestrator with the same
//! protocol as on a regular one.
//!
//! Not ported: the internal `ForTestingPurposesOnly` (`SimulateUnexpectedException`) and the
//! internal `SubscriptionTcpVersion` override, which only C#'s tests set.

use super::batch::{BatchFromServer, CounterIncludes, ItemOps, SubscriptionBatch};
use super::connection::SubscriptionNegotiator;
use super::document_subscriptions::WorkerControl;
use super::messages::{
    ClientMessage, ClientMessageType, ConnectionStatus, ServerMessage, ServerMessageType,
};
use super::worker_status::{SubscriptionWorkerState, SubscriptionWorkerStatus};
use super::{SubscriptionOpeningStrategy, SubscriptionWorkerOptions};
use crate::documents::DocumentStore;
use crate::documents::EventRegistration;
use crate::documents::changes::replicate;
use crate::documents::commands::GetTcpInfoForRemoteTaskCommand;
use crate::documents::events::Event;
use crate::exceptions::{BoxError, Error, Result};
use crate::http::{NodeSelector, RavenCommand, RequestExecutor, ServerNode};
use crate::serde::format_time_span;
use crate::server_wide::commands::{GetTcpInfoCommand, TcpConnectionInfo};
use crate::server_wide::tcp::SUBSCRIPTION_TCP_VERSION;
use crate::util::tcp_json_stream::{JsonReader, JsonStream, JsonWriter};
use crate::util::tcp_utils::{SocketOptions, aggregate_message, connect_secured_tcp_socket};
use chrono::{DateTime, Utc};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// The batch processor, type-erased.
type Processor<T> = Box<
    dyn FnMut(SubscriptionBatch<T>) -> BoxFuture<'static, std::result::Result<(), BoxError>> + Send,
>;

/// An `after_acknowledgment` handler.
type AfterAcknowledgment<T> =
    Arc<dyn Fn(SubscriptionBatch<T>) -> BoxFuture<'static, ()> + Send + Sync>;

/// The writing half of the connection, shared with the task that acknowledges a batch;
/// `None` once the connection is closed (C#'s `CloseTcpClient`).
type SharedWriter = Arc<tokio::sync::Mutex<Option<JsonWriter>>>;

/// How many recent errors a failing worker reports (C#'s `_recentExceptions`).
const RECENT_ERRORS: usize = 10;

/// Port of `SubscriptionWorker<T>`: processes the batches of a subscription.
///
/// Create one with
/// [`DocumentSubscriptions::subscription_worker`](super::DocumentSubscriptions::subscription_worker),
/// then call [`run`](Self::run) with the batch processor. The worker reconnects after
/// errors it can recover from (the node went down, the subscription moved to another node)
/// and stops on the others (the subscription was deleted, the processor failed). Closing it
/// with [`close`](Self::close) stops it; dropping every handle to it (the worker and the
/// future [`run`](Self::run) returns) stops it too, without waiting.
///
/// ```no_run
/// use ravendb_client::documents::subscriptions::SubscriptionWorkerOptions;
/// use ravendb_client::{DocumentStore, Error};
///
/// # async fn demo(store: DocumentStore) -> ravendb_client::Result<()> {
/// let worker = store
///     .subscriptions()
///     .subscription_worker::<serde_json::Value>(SubscriptionWorkerOptions::new("orders"))?;
/// let run = worker.run(|batch| async move {
///     for item in batch.items() {
///         println!("{}", item.id());
///     }
///     Ok::<_, Error>(())
/// });
/// // ... later
/// worker.close().await;
/// run.await?;
/// # Ok(()) }
/// ```
pub struct SubscriptionWorker<T: 'static> {
    handle: Arc<WorkerHandle<T>>,
}

impl<T: 'static> fmt::Debug for SubscriptionWorker<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shared = &self.handle.shared;
        f.debug_struct("SubscriptionWorker")
            .field("subscription_name", &shared.options.subscription_name())
            .field("worker_id", &shared.options.worker_id())
            .field("database", &shared.database)
            .finish_non_exhaustive()
    }
}

/// Stops the worker when the last handle goes (the worker and the futures of `run`).
struct WorkerHandle<T: 'static> {
    shared: Arc<WorkerShared<T>>,
}

impl<T: 'static> Drop for WorkerHandle<T> {
    fn drop(&mut self) {
        self.shared.cancel();
    }
}

pub(crate) struct WorkerShared<T: 'static> {
    store: DocumentStore,
    database: String,
    options: SubscriptionWorkerOptions,
    ops: ItemOps<T>,
    /// Port of `_processingCts`: `true` once the worker must stop.
    cancel: watch::Sender<bool>,
    /// `true` while no subscription task runs.
    finished: watch::Sender<bool>,
    state: Mutex<WorkerState>,
    /// Port of `_status` and `_failingSinceUtc`.
    status: Mutex<StatusCell>,
    on_state_changed: Event<SubscriptionWorkerStatus>,
    on_established_subscription_connection: Event<()>,
    on_connection_retry: Event<Error>,
    on_unexpected_error: Event<Error>,
    on_closed: Event<()>,
    after_acknowledgment: Mutex<Vec<(u64, AfterAcknowledgment<T>)>>,
    next_handler_id: AtomicU64,
    registry_id: Mutex<Option<u64>>,
}

/// The worker's current status, and when it started failing (C#'s `_failingSinceUtc`).
struct StatusCell {
    current: SubscriptionWorkerStatus,
    failing_since: Option<DateTime<Utc>>,
}

#[derive(Default)]
struct WorkerState {
    started: bool,
    disposed: bool,
    redirect_node: Option<ServerNode>,
    local_executor: Option<Arc<RequestExecutor>>,
    subscription_tcp_version: Option<i32>,
    last_connection_failure: Option<Instant>,
    forced_topology_update_attempts: usize,
}

/// What to do after an error (C#'s `CheckIfShouldReconnectWorker` result).
enum Decision {
    Reconnect(Option<ServerNode>),
    Stop,
}

impl<T: Send + Sync + 'static> SubscriptionWorker<T> {
    pub(crate) fn new(
        store: DocumentStore,
        database: String,
        options: SubscriptionWorkerOptions,
        ops: ItemOps<T>,
    ) -> Self {
        let shared = Arc::new(WorkerShared {
            store,
            database,
            options,
            ops,
            cancel: watch::Sender::new(false),
            finished: watch::Sender::new(true),
            state: Mutex::new(WorkerState::default()),
            status: Mutex::new(StatusCell {
                current: SubscriptionWorkerStatus::new(
                    SubscriptionWorkerState::NotStarted,
                    None,
                    Utc::now(),
                    None,
                ),
                failing_since: None,
            }),
            on_state_changed: Event::new(),
            on_established_subscription_connection: Event::new(),
            on_connection_retry: Event::new(),
            on_unexpected_error: Event::new(),
            on_closed: Event::new(),
            after_acknowledgment: Mutex::new(Vec::new()),
            next_handler_id: AtomicU64::new(0),
            registry_id: Mutex::new(None),
        });
        let control: Arc<dyn WorkerControl> = shared.clone();
        let id = shared
            .store
            .subscription_registry()
            .register(Arc::downgrade(&control));
        *lock(&shared.registry_id) = Some(id);
        Self {
            handle: Arc::new(WorkerHandle { shared }),
        }
    }

    /// Port of `SubscriptionName`.
    pub fn subscription_name(&self) -> &str {
        self.handle.shared.options.subscription_name()
    }

    /// Port of `WorkerId`.
    pub fn worker_id(&self) -> &str {
        self.handle.shared.options.worker_id()
    }

    /// The worker's options.
    pub fn options(&self) -> &SubscriptionWorkerOptions {
        &self.handle.shared.options
    }

    /// The database the subscription belongs to.
    pub fn database(&self) -> &str {
        &self.handle.shared.database
    }

    /// Port of `Status` (RavenDB 7.2): what the worker is doing, with the failure that led
    /// there.
    ///
    /// ```no_run
    /// use ravendb_client::documents::subscriptions::{
    ///     SubscriptionWorkerOptions, SubscriptionWorkerState,
    /// };
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let worker = store
    ///     .subscriptions()
    ///     .subscription_worker::<serde_json::Value>(SubscriptionWorkerOptions::new("orders"))?;
    /// assert_eq!(worker.status().state(), SubscriptionWorkerState::NotStarted);
    /// let _registration = worker.on_state_changed(|status| {
    ///     if let Some(failing_since) = status.failing_since_utc() {
    ///         eprintln!("the worker has been failing since {failing_since}: {status}");
    ///     }
    /// });
    /// # Ok(()) }
    /// ```
    pub fn status(&self) -> SubscriptionWorkerStatus {
        self.handle.shared.status()
    }

    /// Port of `OnStateChanged` (RavenDB 7.2): runs `handler` with the new status each time
    /// the worker's state, error or failing-since time changes. It runs on the worker's task,
    /// so it should return quickly; a panic in it is caught and logged, as C# catches the
    /// handler's exceptions. C# also passes the worker; here the handler belongs to the
    /// worker it was registered on.
    pub fn on_state_changed(
        &self,
        handler: impl Fn(&SubscriptionWorkerStatus) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.handle.shared.on_state_changed.add(handler)
    }

    /// Port of `CurrentNodeTag`: the node the worker connects to, once it knows.
    pub fn current_node_tag(&self) -> Option<String> {
        self.handle
            .shared
            .state()
            .redirect_node
            .as_ref()
            .and_then(|node| node.cluster_tag.clone())
    }

    /// Port of `Run(Func<TBatch, Task>)`: starts the worker in the background with
    /// `processor`, which runs once per batch; the batch is acknowledged when its future
    /// completes. The next batch is read while the processor runs.
    ///
    /// The returned future completes when the worker stops: `Ok` after
    /// [`close`](Self::close), the error otherwise. A processor error stops the worker with
    /// [`Error::SubscriberError`] (unless the options ignore subscriber errors). A worker runs
    /// once: running it again fails.
    ///
    /// It needs a Tokio runtime; the future fails without one.
    pub fn run<F, Fut, E>(&self, mut processor: F) -> SubscriptionRun
    where
        F: FnMut(SubscriptionBatch<T>) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let keepalive: Arc<dyn Any + Send + Sync> = self.handle.clone();
        let shared = Arc::clone(&self.handle.shared);
        {
            let mut state = shared.state();
            if state.started {
                return SubscriptionRun::failed(
                    Error::invalid_operation("The subscription is already running"),
                    keepalive,
                );
            }
            state.started = true;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return SubscriptionRun::failed(
                Error::invalid_operation(
                    "A subscription worker runs on a Tokio runtime; call run inside one",
                ),
                keepalive,
            );
        };
        let processor: Processor<T> = Box::new(move |batch| {
            let future = processor(batch);
            async move { future.await.map_err(Into::into) }.boxed()
        });
        shared.finished.send_replace(false);
        let task = runtime.spawn(async move {
            // Port of `RunSubscriptionAsync`'s handling around `RunSubscriptionInternalAsync`.
            let result = shared
                .run_subscription(Arc::new(Mutex::new(processor)))
                .await;
            if let Err(error) = &result
                && !shared.state().disposed
            {
                shared.set_state(
                    SubscriptionWorkerState::Faulted,
                    Some(Arc::new(replicate(error))),
                );
            }
            if shared.status().state() != SubscriptionWorkerState::Faulted {
                shared.set_state(SubscriptionWorkerState::Stopped, None);
            }
            shared.finished.send_replace(true);
            result
        });
        SubscriptionRun {
            task: Some(task),
            error: None,
            _keepalive: keepalive,
        }
    }

    /// Port of `DisposeAsync()`: stops the worker, closes its connection and waits (up to
    /// 60 seconds) for the batch being processed. Closing twice does nothing.
    pub async fn close(&self) {
        self.handle.shared.close(true).await;
    }

    /// Port of `DisposeAsync(waitForSubscriptionTask: false)`: stops the worker and closes
    /// its connection without waiting for the batch being processed.
    pub async fn close_without_waiting(&self) {
        self.handle.shared.close(false).await;
    }

    /// Port of `AfterAcknowledgment`: runs `handler` with each batch once the server has
    /// confirmed its acknowledgment (so the batch's documents won't be sent again). The worker
    /// waits for the handler's future before reading on.
    pub fn on_after_acknowledgment<H, Fut>(&self, handler: H) -> EventRegistration
    where
        H: Fn(SubscriptionBatch<T>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let shared = &self.handle.shared;
        let id = shared.next_handler_id.fetch_add(1, Ordering::Relaxed);
        let handler: AfterAcknowledgment<T> = Arc::new(move |batch| handler(batch).boxed());
        lock(&shared.after_acknowledgment).push((id, handler));
        let weak = Arc::downgrade(shared);
        EventRegistration::new(move || {
            if let Some(shared) = weak.upgrade() {
                lock(&shared.after_acknowledgment).retain(|(other, _)| *other != id);
            }
        })
    }

    /// Port of `OnEstablishedSubscriptionConnection` (public since RavenDB 7.2): runs
    /// `handler` each time the worker's connection is accepted, after the worker's state
    /// became [`WaitingForDocuments`](SubscriptionWorkerState::WaitingForDocuments).
    pub fn on_established_subscription_connection(
        &self,
        handler: impl Fn() + Send + Sync + 'static,
    ) -> EventRegistration {
        self.handle
            .shared
            .on_established_subscription_connection
            .add(move |()| handler())
    }

    /// Port of `OnSubscriptionConnectionRetry`: runs `handler` with the error each time the
    /// worker is about to reconnect after one.
    pub fn on_subscription_connection_retry(
        &self,
        handler: impl Fn(&Error) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.handle.shared.on_connection_retry.add(handler)
    }

    /// Port of `OnUnexpectedSubscriptionError`: runs `handler` with errors the worker doesn't
    /// recognize (it reconnects after them).
    pub fn on_unexpected_subscription_error(
        &self,
        handler: impl Fn(&Error) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.handle.shared.on_unexpected_error.add(handler)
    }

    /// Port of `OnDisposed`: runs `handler` once, when the worker has been closed by
    /// [`close`](Self::close) or [`close_without_waiting`](Self::close_without_waiting), or by
    /// the store closing. With `close`, the handler runs after the wait for the batch being
    /// processed (or when the `close` future is dropped before that). A worker that is only
    /// dropped doesn't run it.
    pub fn on_closed(&self, handler: impl Fn() + Send + Sync + 'static) -> EventRegistration {
        self.handle.shared.on_closed.add(move |()| handler())
    }
}

/// The future [`SubscriptionWorker::run`] returns: completes when the worker stops, with
/// `Ok` after [`SubscriptionWorker::close`] and the error that stopped it otherwise.
///
/// The worker runs in the background whether or not this future is polled; dropping it
/// (and every handle to the worker) stops the worker.
#[must_use = "the future reports why the worker stopped"]
pub struct SubscriptionRun {
    task: Option<JoinHandle<Result<()>>>,
    error: Option<Error>,
    _keepalive: Arc<dyn Any + Send + Sync>,
}

impl fmt::Debug for SubscriptionRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubscriptionRun")
            .field(
                "running",
                &self.task.as_ref().is_some_and(|t| !t.is_finished()),
            )
            .finish_non_exhaustive()
    }
}

impl SubscriptionRun {
    fn failed(error: Error, keepalive: Arc<dyn Any + Send + Sync>) -> Self {
        Self {
            task: None,
            error: Some(error),
            _keepalive: keepalive,
        }
    }
}

impl Future for SubscriptionRun {
    type Output = Result<()>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        let Some(task) = self.task.as_mut() else {
            return Poll::Ready(self.error.take().map_or_else(
                || Err(Error::invalid_operation("The run already completed")),
                Err,
            ));
        };
        match Pin::new(task).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(result) => {
                self.task = None;
                self.error = Some(Error::invalid_operation("The run already completed"));
                Poll::Ready(match result {
                    Ok(result) => result,
                    Err(e) => Err(Error::invalid_operation(format!(
                        "The subscription worker's task failed: {e}"
                    ))),
                })
            }
        }
    }
}

impl<T: Send + Sync + 'static> WorkerControl for WorkerShared<T> {
    fn close_worker(self: Arc<Self>) -> BoxFuture<'static, ()> {
        async move { self.close(true).await }.boxed()
    }
}

/// A worker dropped without [`SubscriptionWorker::close`] still leaves the store's registry
/// and closes its node's request executor.
impl<T: 'static> Drop for WorkerShared<T> {
    fn drop(&mut self) {
        if let Some(id) = lock(&self.registry_id).take() {
            self.store.subscription_registry().remove(id);
        }
        if let Some(executor) = lock(&self.state).local_executor.take() {
            executor.close();
        }
    }
}

impl<T: 'static> WorkerShared<T> {
    fn state(&self) -> MutexGuard<'_, WorkerState> {
        lock(&self.state)
    }

    fn cancel(&self) {
        self.cancel.send_replace(true);
    }

    fn is_cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    /// Completes when the worker must stop.
    async fn cancelled(&self) {
        let mut cancel = self.cancel.subscribe();
        let _ = cancel.wait_for(|cancelled| *cancelled).await;
    }

    fn status(&self) -> SubscriptionWorkerStatus {
        lock(&self.status).current.clone()
    }

    /// Port of `SetState`: records the new state and raises `on_state_changed`, unless
    /// nothing changed.
    fn set_state(&self, state: SubscriptionWorkerState, error: Option<Arc<Error>>) {
        let status = {
            let mut cell = lock(&self.status);
            let now = Utc::now();
            match state {
                // Talking to the server: whatever went wrong before is over.
                SubscriptionWorkerState::WaitingForDocuments
                | SubscriptionWorkerState::Processing => cell.failing_since = None,
                // Keep the first failure, to tell how long the worker has been failing.
                SubscriptionWorkerState::Retrying | SubscriptionWorkerState::Faulted => {
                    cell.failing_since.get_or_insert(now);
                }
                // Connecting is a step of every retry, so it carries the streak over.
                _ => {}
            }
            if cell
                .current
                .same_as(state, error.as_ref(), cell.failing_since)
            {
                return;
            }
            let status = SubscriptionWorkerStatus::new(state, error, now, cell.failing_since);
            cell.current = status.clone();
            status
        };
        let raised = std::panic::catch_unwind(AssertUnwindSafe(|| {
            self.on_state_changed.invoke(&status);
        }));
        if raised.is_err() {
            tracing::error!(
                subscription = self.options.subscription_name(),
                "an on_state_changed handler panicked"
            );
        }
    }
}

/// The end of `DisposeAsync`: closes the worker's request executor, takes the worker out of
/// the store's registry, reports `Stopped` for a worker that never ran and runs the
/// `on_closed` handlers (C#'s `finally { SetState(Stopped); OnDisposed(this); }`).
struct FinishClose<'a, T: 'static> {
    shared: &'a WorkerShared<T>,
    /// Whether the worker was run (C#'s `_subscriptionTask != null`).
    started: bool,
}

impl<T: 'static> Drop for FinishClose<'_, T> {
    fn drop(&mut self) {
        let shared = self.shared;
        let executor = shared.state().local_executor.take();
        if let Some(executor) = executor {
            executor.close();
        }
        if let Some(id) = lock(&shared.registry_id).take() {
            shared.store.subscription_registry().remove(id);
        }
        if !self.started {
            // A worker that never ran has no task to report it.
            shared.set_state(SubscriptionWorkerState::Stopped, None);
        }
        shared.on_closed.invoke(&());
    }
}

impl<T: Send + Sync + 'static> WorkerShared<T> {
    /// Port of `DisposeAsync(waitForSubscriptionTask)`.
    async fn close(&self, wait: bool) {
        let started = {
            let mut state = self.state();
            if state.disposed {
                return;
            }
            state.disposed = true;
            state.started
        };
        // The rest of the disposal runs when this future completes, and also when it is
        // dropped while it waits (the store gives its workers 3 seconds; in C# the disposal
        // goes on in the background then).
        let _finish = FinishClose {
            shared: self,
            started,
        };
        // Cancelling also disconnects: the task drops the connection when it sees it.
        self.cancel();
        if wait {
            let mut finished = self.finished.subscribe();
            if tokio::time::timeout(Duration::from_secs(60), finished.wait_for(|done| *done))
                .await
                .is_err()
            {
                tracing::info!(
                    subscription = self.options.subscription_name(),
                    "the subscription worker wasn't done after 60 seconds, cannot hold its disposal any longer"
                );
            }
        }
    }

    /// Port of `RunSubscriptionInternalAsync`.
    async fn run_subscription(self: &Arc<Self>, processor: Arc<Mutex<Processor<T>>>) -> Result<()> {
        let mut recent: VecDeque<Error> = VecDeque::new();
        while !self.is_cancelled() {
            self.set_state(SubscriptionWorkerState::Connecting, None);
            tracing::info!(
                subscription = self.options.subscription_name(),
                "connecting to server..."
            );
            let error = match self.process_subscription(&processor).await {
                Ok(()) => continue,
                Err(error) => error,
            };
            if self.is_cancelled() {
                // Closed while connecting or processing: not an error.
                return Ok(());
            }
            tracing::info!(
                subscription = self.options.subscription_name(),
                %error,
                "the subscription task failed"
            );
            match self.check_if_should_reconnect(&error) {
                Ok(Decision::Reconnect(redirect)) => {
                    self.state().redirect_node = redirect;
                    // Set before waiting, so that it holds for the whole retry delay.
                    let error = Arc::new(error);
                    self.set_state(SubscriptionWorkerState::Retrying, Some(Arc::clone(&error)));
                    if !self
                        .wait(self.options.time_to_wait_before_connection_retry)
                        .await
                    {
                        return Ok(());
                    }
                    if self.state().redirect_node.is_none() {
                        self.try_set_redirect_node().await;
                    }
                    self.on_connection_retry.invoke(&error);
                    push_recent(&mut recent, replicate(&error));
                }
                Ok(Decision::Stop) => {
                    tracing::info!(
                        subscription = self.options.subscription_name(),
                        %error,
                        "the subscription connection was shut down because of an error"
                    );
                    return Err(error);
                }
                Err(new_error) => {
                    push_recent(&mut recent, error);
                    let mut inner = vec![new_error];
                    inner.extend(recent);
                    return Err(Error::Aggregate {
                        message: aggregate_message("One or more errors occurred.", &inner),
                        inner,
                    });
                }
            }
        }
        Ok(())
    }

    /// Waits `duration` unless the worker is closed first; `false` when it was.
    async fn wait(&self, duration: Duration) -> bool {
        tokio::select! {
            () = tokio::time::sleep(duration) => !self.is_cancelled(),
            () = self.cancelled() => false,
        }
    }

    /// Port of `TrySetRedirectNode`: the next node of the topology, round robin, unless it
    /// has failures (`GetRequestedNode(tag, throwIfContainsFailures: true)`); then the
    /// redirect node stays empty and the topology decides.
    async fn try_set_redirect_node(&self) {
        let Ok(executor) = self.store.request_executor(Some(&self.database)) else {
            return;
        };
        let Some(nodes) = executor.topology_nodes().filter(|nodes| !nodes.is_empty()) else {
            return;
        };
        let index = {
            let mut state = self.state();
            let index = state.forced_topology_update_attempts % nodes.len();
            state.forced_topology_update_attempts += 1;
            index
        };
        let Some(tag) = nodes[index].cluster_tag.clone() else {
            return;
        };
        let requested = executor
            .requested_node(&tag)
            .await
            .and_then(|(index, node)| {
                assert_node_has_no_failures(executor.node_selector().as_deref(), index, &tag)?;
                Ok(node)
            });
        match requested {
            Ok(node) => self.state().redirect_node = Some(node),
            Err(error) => tracing::info!(
                subscription = self.options.subscription_name(),
                %error,
                "could not select the redirect node, will keep it empty"
            ),
        }
    }

    /// Port of `AssertLastConnectionFailure`.
    fn assert_last_connection_failure(&self) -> Result<()> {
        let mut state = self.state();
        match state.last_connection_failure {
            None => {
                state.last_connection_failure = Some(Instant::now());
                Ok(())
            }
            Some(since) if since.elapsed() > self.options.max_erroneous_period => {
                Err(Error::SubscriptionInvalidState {
                    message: format!(
                        "Subscription connection was in invalid state for more than {} and therefore will be terminated",
                        format_time_span(&self.options.max_erroneous_period)
                    ),
                })
            }
            Some(_) => Ok(()),
        }
    }

    /// Port of `CheckIfShouldReconnectWorker`. `Err` is a new error to report with the recent
    /// ones (C# throws it).
    fn check_if_should_reconnect(&self, error: &Error) -> Result<Decision> {
        let current = || self.state().redirect_node.clone();
        if let Error::Aggregate { inner, .. } = error {
            for error in inner {
                if let Decision::Reconnect(_) = self.check_if_should_reconnect(error)? {
                    return Ok(Decision::Reconnect(current()));
                }
            }
            // HandleAggregateException.
            return Ok(Decision::Stop);
        }
        match error {
            Error::SubscriptionDoesNotBelongToNode {
                appropriate_node,
                message,
                reasons,
            } => {
                let Some(appropriate_node) = appropriate_node else {
                    self.assert_last_connection_failure()?;
                    return Ok(Decision::Reconnect(None));
                };
                let node = self
                    .store
                    .request_executor(Some(&self.database))
                    .ok()
                    .and_then(|executor| executor.topology_nodes())
                    .and_then(|nodes| {
                        nodes
                            .into_iter()
                            .find(|node| node.cluster_tag.as_deref() == Some(appropriate_node))
                    });
                match node {
                    Some(node) => Ok(Decision::Reconnect(Some(node))),
                    None => {
                        let inner = vec![
                            Error::SubscriptionDoesNotBelongToNode {
                                message: message.clone(),
                                appropriate_node: Some(appropriate_node.clone()),
                                reasons: reasons.clone(),
                            },
                            Error::invalid_operation(format!(
                                "Could not redirect to {appropriate_node}, because it was not found in local topology, even after retrying"
                            )),
                        ];
                        Err(Error::Aggregate {
                            message: aggregate_message("One or more errors occurred.", &inner),
                            inner,
                        })
                    }
                }
            }
            Error::DatabaseDisabled { .. } | Error::AllTopologyNodesDown { .. } => {
                self.assert_last_connection_failure()?;
                Ok(Decision::Reconnect(current()))
            }
            // We failed to talk to a node: forget it and let the topology redirect us.
            Error::NodeIsPassive { .. } => Ok(Decision::Reconnect(None)),
            Error::SubscriptionChangeVectorUpdateConcurrency { .. } => {
                Ok(Decision::Reconnect(current()))
            }
            Error::SubscriptionClosed { can_reconnect, .. } => {
                if *can_reconnect {
                    Ok(Decision::Reconnect(current()))
                } else {
                    self.cancel();
                    Ok(Decision::Stop)
                }
            }
            Error::SubscriptionMessageType { .. } => self.unexpected(error),
            Error::SubscriptionInUse { .. }
            | Error::SubscriptionDoesNotExist { .. }
            | Error::SubscriptionInvalidState { .. }
            | Error::DatabaseDoesNotExist { .. }
            | Error::Authorization { .. }
            | Error::SubscriberError { .. }
            | Error::NotSupportedInSharding { .. } => {
                self.cancel();
                Ok(Decision::Stop)
            }
            // Any other RavenException; transport failures and timeouts aren't one.
            error if error.is_raven() => {
                self.cancel();
                Ok(Decision::Stop)
            }
            error => self.unexpected(error),
        }
    }

    /// The `default` branch of `CheckIfShouldReconnectWorker`.
    fn unexpected(&self, error: &Error) -> Result<Decision> {
        self.on_unexpected_error.invoke(error);
        self.assert_last_connection_failure()?;
        Ok(Decision::Reconnect(self.state().redirect_node.clone()))
    }

    /// Port of `ProcessSubscriptionAsync`: one connection, from connecting until it fails or
    /// the worker is closed (`Ok`).
    async fn process_subscription(
        self: &Arc<Self>,
        processor: &Arc<Mutex<Processor<T>>>,
    ) -> Result<()> {
        if self.is_cancelled() {
            return Ok(());
        }
        let stream = tokio::select! {
            stream = self.connect_to_server() => stream?,
            () = self.cancelled() => return Ok(()),
        };
        let (mut reader, writer) = stream.into_split();
        let status: ServerMessage = tokio::select! {
            message = reader.read() => message?,
            () = self.cancelled() => return Ok(()),
        };
        if self.is_cancelled() {
            return Ok(());
        }
        if status.message_type != ServerMessageType::ConnectionStatus
            || status.status != ConnectionStatus::Accepted
        {
            self.assert_connection_state(&status)?;
        }
        self.state().last_connection_failure = None;
        if self.is_cancelled() {
            return Ok(());
        }
        // Set before raising the event, so that a handler reading the status sees the worker
        // connected.
        self.set_state(SubscriptionWorkerState::WaitingForDocuments, None);
        self.on_established_subscription_connection.invoke(&());
        let writer: SharedWriter = Arc::new(tokio::sync::Mutex::new(Some(writer)));
        let mut subscriber: Option<JoinHandle<Result<()>>> = None;
        let result = self
            .process_batches(&mut reader, &writer, processor, &mut subscriber)
            .await;
        // C#'s `finally`: disconnect, then give the batch being processed 15 seconds.
        if let Some(mut writer) = writer.lock().await.take() {
            writer.shutdown().await;
        }
        drop(reader);
        if let Some(subscriber) = subscriber {
            let _ = tokio::time::timeout(Duration::from_secs(15), subscriber).await;
        }
        result
    }

    /// Port of `ProcessSubscriptionInternalAsync` and `PrepareBatchAsync`.
    async fn process_batches(
        self: &Arc<Self>,
        reader: &mut JsonReader,
        writer: &SharedWriter,
        processor: &Arc<Mutex<Processor<T>>>,
        subscriber: &mut Option<JoinHandle<Result<()>>>,
    ) -> Result<()> {
        let mut last_batch: Option<SubscriptionBatch<T>> = None;
        loop {
            if self.is_cancelled() {
                return Ok(());
            }
            // Read the next batch while the processor works on the previous one.
            let incoming = {
                let read = self.read_single_batch(reader, last_batch.as_ref());
                tokio::pin!(read);
                match subscriber.as_mut() {
                    None => match self.read_or_wait(&mut read).await {
                        Some(batch) => batch?,
                        None => tokio::select! {
                            batch = &mut read => batch?,
                            () = self.cancelled() => return Ok(()),
                        },
                    },
                    Some(running) => {
                        tokio::select! {
                            done = &mut *running => {
                                *subscriber = None;
                                // If the processor failed, we shut down.
                                joined(done)?;
                                // The processor is done: only the server is left to wait
                                // for, unless its batch already arrived.
                                match self.read_or_wait(&mut read).await {
                                    Some(batch) => batch?,
                                    None => tokio::select! {
                                        batch = &mut read => batch?,
                                        () = self.cancelled() => return Ok(()),
                                    },
                                }
                            }
                            batch = &mut read => {
                                let batch = batch?;
                                tokio::select! {
                                    done = &mut *running => {
                                        *subscriber = None;
                                        joined(done)?;
                                    }
                                    () = self.cancelled() => return Ok(()),
                                }
                                batch
                            }
                            () = self.cancelled() => return Ok(()),
                        }
                    }
                }
            };
            if self.is_cancelled() {
                return Ok(());
            }
            self.set_state(SubscriptionWorkerState::Processing, None);
            let executor = self.local_executor()?;
            // C# initializes the connection's one batch object again, which keeps
            // `LastSentChangeVectorInBatch` when the new batch has no documents.
            let previous_change_vector = last_batch
                .as_ref()
                .and_then(|batch| batch.last_sent_change_vector_in_batch())
                .map(str::to_owned);
            let batch = SubscriptionBatch::initialize(
                incoming,
                self.ops,
                self.store.clone(),
                self.database.clone(),
                executor,
                previous_change_vector,
            )?;
            last_batch = Some(batch.clone());
            *subscriber = Some(tokio::spawn(Self::notify_subscriber(
                Arc::clone(self),
                Arc::clone(processor),
                batch,
                Arc::clone(writer),
            )));
        }
    }

    /// C#'s `if (readFromServer.IsCompleted == false) SetState(WaitingForDocuments)`: polls
    /// the read once; its output if it's done, otherwise `None` after reporting the worker
    /// waiting (unless it's closing).
    async fn read_or_wait<F: Future + Unpin>(&self, read: &mut F) -> Option<F::Output> {
        let ready = std::future::poll_fn(|cx| {
            Poll::Ready(match Pin::new(&mut *read).poll(cx) {
                Poll::Ready(output) => Some(output),
                Poll::Pending => None,
            })
        })
        .await;
        if ready.is_none() && !self.is_cancelled() {
            self.set_state(SubscriptionWorkerState::WaitingForDocuments, None);
        }
        ready
    }

    fn local_executor(&self) -> Result<Arc<RequestExecutor>> {
        self.state()
            .local_executor
            .clone()
            .ok_or_else(|| Error::invalid_operation("The subscription has no connection"))
    }

    /// The processor's task (C#'s `Task.Run` in `ProcessSubscriptionInternalAsync`): runs
    /// the processor, then acknowledges the batch.
    async fn notify_subscriber(
        shared: Arc<Self>,
        processor: Arc<Mutex<Processor<T>>>,
        batch: SubscriptionBatch<T>,
        writer: SharedWriter,
    ) -> Result<()> {
        let started =
            std::panic::catch_unwind(AssertUnwindSafe(|| (lock(&processor))(batch.clone())));
        let outcome = match started {
            Ok(future) => match AssertUnwindSafe(future).catch_unwind().await {
                Ok(outcome) => outcome,
                Err(panic) => Err(panic_error(&*panic)),
            },
            Err(panic) => Err(panic_error(&*panic)),
        };
        if let Err(error) = outcome {
            tracing::info!(
                subscription = shared.options.subscription_name(),
                %error,
                "the subscriber threw an exception on a document batch"
            );
            // Port of HandleSubscriberError.
            if !shared.options.ignore_subscriber_errors {
                return Err(Error::SubscriberError {
                    message: format!(
                        "Subscriber threw an exception in subscription '{}'",
                        shared.options.subscription_name()
                    ),
                    source: Some(error),
                });
            }
        }
        // Port of SendAckAsync: a closed connection means the worker is closing.
        let mut writer = writer.lock().await;
        if let Some(writer) = writer.as_mut() {
            writer
                .write(&ClientMessage {
                    message_type: ClientMessageType::Acknowledge,
                    change_vector: batch.last_sent_change_vector_in_batch().map(str::to_owned),
                })
                .await?;
        }
        Ok(())
    }

    /// Port of `ReadSingleSubscriptionBatchFromServerAsync`.
    async fn read_single_batch(
        &self,
        reader: &mut JsonReader,
        last_batch: Option<&SubscriptionBatch<T>>,
    ) -> Result<BatchFromServer> {
        let mut batch = BatchFromServer::default();
        loop {
            let message: ServerMessage = reader.read().await?;
            match &message.message_type {
                ServerMessageType::Data => batch.messages.push(message),
                ServerMessageType::Includes => {
                    batch.includes.push(message.includes.unwrap_or_default());
                }
                ServerMessageType::CounterIncludes => {
                    batch.counter_includes.push(CounterIncludes {
                        counters: message.counter_includes.unwrap_or_default(),
                        included_counter_names: message.included_counter_names.unwrap_or_default(),
                    })
                }
                ServerMessageType::TimeSeriesIncludes => batch
                    .time_series_includes
                    .push(message.time_series_includes.unwrap_or_default()),
                ServerMessageType::EndOfBatch => return Ok(batch),
                ServerMessageType::Confirm => {
                    if let Some(acknowledged) = last_batch {
                        let handlers: Vec<AfterAcknowledgment<T>> =
                            lock(&self.after_acknowledgment)
                                .iter()
                                .map(|(_, handler)| Arc::clone(handler))
                                .collect();
                        for handler in handlers {
                            handler(acknowledged.clone()).await;
                        }
                    }
                    batch.messages.clear();
                }
                ServerMessageType::ConnectionStatus => self.assert_connection_state(&message)?,
                ServerMessageType::Error => {
                    return Err(Error::invalid_operation(format!(
                        "Connection terminated by server. Exception: {}",
                        message.exception.as_deref().unwrap_or("None")
                    )));
                }
                other => {
                    return Err(Error::invalid_argument(format!(
                        "Unrecognized message '{other}' type received from server"
                    )));
                }
            }
        }
    }

    /// Port of `AssertConnectionState`.
    fn assert_connection_state(&self, message: &ServerMessage) -> Result<()> {
        let name = self.options.subscription_name();
        let exception = message.exception.as_deref().unwrap_or_default();
        let server_message = message.message.clone().unwrap_or_default();
        if message.message_type == ServerMessageType::Error {
            if exception.contains("DatabaseDoesNotExistException") {
                let database = &self.database;
                return Err(Error::DatabaseDoesNotExist {
                    message: if server_message.trim().is_empty() {
                        format!("Database '{database}' does not exist.")
                    } else {
                        format!("Database '{database}' does not exist. {server_message}")
                    },
                });
            }
            if exception.contains("NotSupportedInShardingException") {
                return Err(Error::NotSupportedInSharding {
                    message: server_message,
                });
            }
            if exception.contains("DatabaseDisabledException") {
                return Err(Error::DatabaseDisabled {
                    message: server_message,
                });
            }
        }
        if message.message_type != ServerMessageType::ConnectionStatus {
            let mut text = format!(
                "Server returned illegal type message when expecting connection status, was: {}",
                message.message_type
            );
            if message.message_type == ServerMessageType::Error {
                text.push_str(&format!(". Exception: {exception}"));
            }
            return Err(Error::SubscriptionMessageType { message: text });
        }
        let data = message.data.as_ref();
        match &message.status {
            ConnectionStatus::Accepted => Ok(()),
            ConnectionStatus::InUse => Err(Error::SubscriptionInUse {
                message: format!(
                    "Subscription With Id '{name}' cannot be opened, because it's in use and the connection strategy is {}",
                    self.options.strategy
                ),
            }),
            ConnectionStatus::Closed => {
                let flag = |key: &str| {
                    data.and_then(|d| d.get(key))
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false)
                };
                Err(Error::SubscriptionClosed {
                    message: format!("Subscription With Id '{name}' was closed.  {exception}"),
                    can_reconnect: flag("CanReconnect"),
                    no_docs_left: flag("NoDocsLeft"),
                })
            }
            ConnectionStatus::Invalid => Err(Error::SubscriptionInvalidState {
                message: format!(
                    "Subscription With Id '{name}' cannot be opened, because it is in invalid state. {exception}"
                ),
            }),
            ConnectionStatus::NotFound => Err(Error::SubscriptionDoesNotExist {
                message: format!(
                    "Subscription With Id '{name}' cannot be opened, because it does not exist. {exception}"
                ),
            }),
            ConnectionStatus::Redirect => {
                if self.options.strategy == SubscriptionOpeningStrategy::WaitForFree
                    && let Some(ticks) = data
                        .and_then(|d| d.get("RegisterConnectionDurationInTicks"))
                        .and_then(serde_json::Value::as_i64)
                {
                    // This worker waited for free for more than the erroneous period.
                    let waited = Duration::from_micros(u64::try_from(ticks / 10).unwrap_or(0));
                    if waited >= self.options.max_erroneous_period {
                        self.state().last_connection_failure = None;
                    }
                }
                let text = |key: &str| {
                    data.and_then(|d| d.get(key)).and_then(|value| match value {
                        serde_json::Value::Null => None,
                        serde_json::Value::String(text) => Some(text.clone()),
                        other => Some(other.to_string()),
                    })
                };
                let appropriate_node = text("RedirectedTag");
                let current_node = text("CurrentTag");
                let mut reasons = HashMap::new();
                let mut reason_lines = Vec::new();
                if let Some(serde_json::Value::Array(items)) = data.and_then(|d| d.get("Reasons")) {
                    for item in items {
                        if let Some(object) = item.as_object()
                            && object.len() == 1
                            && let Some((tag, reason)) = object.iter().next()
                        {
                            let reason = match reason {
                                serde_json::Value::String(text) => text.clone(),
                                other => other.to_string(),
                            };
                            reason_lines.push(format!("{tag}:{reason}"));
                            reasons.insert(tag.clone(), reason);
                        }
                    }
                }
                Err(Error::SubscriptionDoesNotBelongToNode {
                    message: format!(
                        "Subscription With Id '{name}' cannot be processed by current node '{}', it will be redirected to {}]\nReasons:{}",
                        current_node.unwrap_or_default(),
                        appropriate_node.clone().unwrap_or_default(),
                        reason_lines.join("\n")
                    ),
                    appropriate_node,
                    reasons,
                })
            }
            ConnectionStatus::ConcurrencyReconnect => {
                Err(Error::SubscriptionChangeVectorUpdateConcurrency {
                    message: server_message,
                })
            }
            other => Err(Error::invalid_argument(format!(
                "Subscription '{name}' could not be opened, reason: {other}"
            ))),
        }
    }

    /// Port of `ConnectToServerAsync`.
    async fn connect_to_server(&self) -> Result<JsonStream> {
        let executor = self.store.request_executor(Some(&self.database))?;
        let mut command = GetTcpInfoForRemoteTaskCommand::new(
            format!("Subscription/{}", self.database),
            self.database.clone(),
            self.options.subscription_name(),
            true,
        );
        let redirect_node = self.state().redirect_node.clone();
        let (info, requested_node) = match redirect_node {
            Some(node) => {
                match executor
                    .execute_on_node(&mut command, &node, None, None, false)
                    .await
                {
                    Ok(()) => (command.result().cloned(), command.requested_node()),
                    Err(Error::ClientVersionMismatch { .. }) => (
                        Some(self.legacy_tcp_info(&executor, Some(&node)).await?),
                        Some(node),
                    ),
                    Err(error) => {
                        // We failed to talk to a node: forget it and let the topology
                        // redirect us to the current node.
                        self.state().redirect_node = None;
                        return Err(error);
                    }
                }
            }
            None => match executor.execute(&mut command, None).await {
                Ok(()) => {
                    let info = command.result().cloned();
                    if let Some(tag) = info.as_ref().and_then(|info| info.node_tag.clone()) {
                        self.state().redirect_node = executor
                            .topology_nodes()
                            .unwrap_or_default()
                            .into_iter()
                            .find(|node| node.cluster_tag.as_deref() == Some(tag.as_str()));
                    }
                    (info, command.requested_node())
                }
                Err(Error::ClientVersionMismatch { .. }) => {
                    let info = self.legacy_tcp_info(&executor, None).await?;
                    let node = executor.preferred_node().await.ok().map(|(_, node)| node);
                    (Some(info), node)
                }
                Err(error) => return Err(error),
            },
        };
        let info = info.ok_or_else(Error::invalid_response)?;
        let (version, current_node_tag) = {
            let state = self.state();
            (
                state
                    .subscription_tcp_version
                    .unwrap_or(SUBSCRIPTION_TCP_VERSION),
                state
                    .redirect_node
                    .as_ref()
                    .and_then(|n| n.cluster_tag.clone()),
            )
        };
        // Port of ShouldUseCompression.
        let compression = version >= 53_000 && !executor.conventions().disable_tcp_compression();
        let mut negotiator = SubscriptionNegotiator {
            database: &self.database,
            version,
            destination_node_tag: current_node_tag,
            compression,
        };
        let socket_options = SocketOptions {
            timeout: Some(self.options.connection_stream_timeout()),
            send_buffer_size: u32::try_from(self.options.send_buffer_size_in_bytes).ok(),
            receive_buffer_size: u32::try_from(self.options.receive_buffer_size_in_bytes).ok(),
        };
        let connected = connect_secured_tcp_socket(
            &info,
            executor.certificate(),
            socket_options,
            &mut negotiator,
        )
        .await?;
        tracing::debug!(
            subscription = self.options.subscription_name(),
            url = %connected.url,
            "connected to the subscription's node"
        );
        let features = connected.supported_features;
        if features.protocol_version <= 0 {
            return Err(Error::invalid_operation(format!(
                "{}: TCP negotiation resulted with an invalid protocol version:{}",
                self.options.subscription_name(),
                features.protocol_version
            )));
        }
        let mut stream = connected.stream;
        if features.data_compression {
            stream.enable_compression()?;
        }
        stream.write(&self.options).await?;
        // Port of SetLocalRequestExecutor(command.RequestedNode.Url, cert).
        let url = requested_node
            .map(|node| node.url)
            .ok_or_else(|| Error::invalid_operation("The subscription's node is unknown"))?;
        let local = RequestExecutor::create_for_single_node_without_configuration_updates(
            &url,
            &self.database,
            executor.certificate().cloned(),
            self.store.conventions().clone(),
        )?;
        // `_store.RegisterEvents(_subscriptionLocalRequestExecutor)`: the requests of batch
        // sessions raise the store's request events too.
        self.store.register_events(&local);
        let previous = self.state().local_executor.replace(local);
        if let Some(previous) = previous {
            previous.close();
        }
        Ok(stream)
    }

    /// Port of `LegacyTryGetTcpInfoAsync`, for servers that don't know the remote-task
    /// endpoint.
    async fn legacy_tcp_info(
        &self,
        executor: &RequestExecutor,
        node: Option<&ServerNode>,
    ) -> Result<TcpConnectionInfo> {
        let mut command = GetTcpInfoCommand::for_database(
            format!("Subscription/{}", self.database),
            &self.database,
        );
        let result = match node {
            Some(node) => {
                executor
                    .execute_on_node(&mut command, node, None, None, false)
                    .await
            }
            None => executor.execute(&mut command, None).await,
        };
        match result {
            Ok(()) => Ok(command.into_result()),
            Err(error) => {
                self.state().redirect_node = None;
                Err(error)
            }
        }
    }
}

/// The `throwIfContainsFailures` check of `RequestExecutor.GetRequestedNode`: a node with
/// recorded failures isn't one to redirect to.
fn assert_node_has_no_failures(
    selector: Option<&NodeSelector>,
    index: usize,
    node_tag: &str,
) -> Result<()> {
    if selector.is_some_and(|selector| !selector.node_is_available(index)) {
        return Err(Error::RequestedNodeUnavailable {
            message: format!(
                "Requested node {node_tag} currently unavailable, please try again later."
            ),
        });
    }
    Ok(())
}

fn push_recent(recent: &mut VecDeque<Error>, error: Error) {
    while recent.len() >= RECENT_ERRORS {
        recent.pop_front();
    }
    recent.push_back(error);
}

/// The processor task's result: a panic or cancellation counts as a processor failure.
fn joined(result: std::result::Result<Result<()>, tokio::task::JoinError>) -> Result<()> {
    match result {
        Ok(result) => result,
        Err(error) => Err(Error::invalid_operation(format!(
            "The subscription batch processor's task failed: {error}"
        ))),
    }
}

fn panic_error(panic: &(dyn Any + Send)) -> BoxError {
    let text = panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned());
    format!("the batch processor panicked: {text}").into()
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// A worker (kept alive: dropping it cancels the worker) and its state.
    fn shared(
        strategy: SubscriptionOpeningStrategy,
    ) -> (SubscriptionWorker<Value>, Arc<WorkerShared<Value>>) {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let worker = SubscriptionWorker::new(
            store,
            "db".into(),
            SubscriptionWorkerOptions::new("sub").strategy(strategy),
            ItemOps::documents(),
        );
        let shared = Arc::clone(&worker.handle.shared);
        (worker, shared)
    }

    fn message(value: Value) -> ServerMessage {
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn connection_statuses_become_the_csharp_errors() {
        let (_handle, worker) = shared(SubscriptionOpeningStrategy::OpenIfFree);
        let assert = |value: Value| worker.assert_connection_state(&message(value)).unwrap_err();

        let error = assert(json!({"Type": "ConnectionStatus", "Status": "InUse"}));
        assert!(matches!(error, Error::SubscriptionInUse { .. }));
        assert_eq!(
            error.to_string(),
            "Subscription With Id 'sub' cannot be opened, because it's in use and the connection strategy is OpenIfFree"
        );

        let error = assert(json!({"Type": "ConnectionStatus", "Status": "Closed",
            "Exception": "boom", "Data": {"CanReconnect": true, "NoDocsLeft": true}}));
        let Error::SubscriptionClosed {
            message,
            can_reconnect,
            no_docs_left,
            ..
        } = error
        else {
            panic!("expected SubscriptionClosed");
        };
        assert_eq!(message, "Subscription With Id 'sub' was closed.  boom");
        assert!(can_reconnect && no_docs_left);

        let error =
            assert(json!({"Type": "ConnectionStatus", "Status": "NotFound", "Exception": "x"}));
        assert_eq!(
            error.to_string(),
            "Subscription With Id 'sub' cannot be opened, because it does not exist. x"
        );
        let error = assert(json!({"Type": "ConnectionStatus", "Status": "Invalid"}));
        assert!(matches!(error, Error::SubscriptionInvalidState { .. }));
        let error = assert(
            json!({"Type": "ConnectionStatus", "Status": "ConcurrencyReconnect", "Message": "cv"}),
        );
        assert!(matches!(
            error,
            Error::SubscriptionChangeVectorUpdateConcurrency { .. }
        ));
        assert_eq!(error.to_string(), "cv");
        let error = assert(json!({"Type": "ConnectionStatus", "Status": "Strange"}));
        assert_eq!(
            error.to_string(),
            "Subscription 'sub' could not be opened, reason: Strange"
        );

        let error = assert(
            json!({"Type": "ConnectionStatus", "Status": "Redirect", "Data": {
            "RedirectedTag": "B", "CurrentTag": "A",
            "Reasons": [{"A": "not the mentor"}, {"C": "down"}]}}),
        );
        let Error::SubscriptionDoesNotBelongToNode {
            message,
            appropriate_node,
            reasons,
            ..
        } = error
        else {
            panic!("expected SubscriptionDoesNotBelongToNode");
        };
        assert_eq!(appropriate_node.as_deref(), Some("B"));
        assert_eq!(reasons.len(), 2);
        assert_eq!(
            message,
            "Subscription With Id 'sub' cannot be processed by current node 'A', it will be redirected to B]\nReasons:A:not the mentor\nC:down"
        );
    }

    #[tokio::test]
    async fn server_errors_become_the_csharp_errors() {
        let (_handle, worker) = shared(SubscriptionOpeningStrategy::OpenIfFree);
        let assert = |value: Value| worker.assert_connection_state(&message(value)).unwrap_err();

        let error = assert(json!({"Type": "Error",
            "Exception": "Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: …",
            "Message": "gone"}));
        assert!(matches!(error, Error::DatabaseDoesNotExist { .. }));
        assert_eq!(error.to_string(), "Database 'db' does not exist. gone");
        let error = assert(
            json!({"Type": "Error", "Exception": "DatabaseDisabledException", "Message": "off"}),
        );
        assert!(matches!(error, Error::DatabaseDisabled { .. }));
        let error = assert(json!({"Type": "Error", "Exception": "Other"}));
        assert!(matches!(error, Error::SubscriptionMessageType { .. }));
        assert_eq!(
            error.to_string(),
            "Server returned illegal type message when expecting connection status, was: Error. Exception: Other"
        );
        let error = assert(json!({"Type": "Data"}));
        assert_eq!(
            error.to_string(),
            "Server returned illegal type message when expecting connection status, was: Data"
        );
    }

    #[tokio::test]
    async fn errors_decide_whether_to_reconnect_like_csharp() {
        let (_handle, worker) = shared(SubscriptionOpeningStrategy::WaitForFree);
        let in_use = || Error::SubscriptionInUse {
            message: "in use".into(),
        };
        let transport = || Error::Timeout {
            message: "slow".into(),
        };

        let unexpected = Arc::new(AtomicU64::new(0));
        let counter = unexpected.clone();
        let _registration = worker.on_unexpected_error.add(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        assert!(matches!(
            worker.check_if_should_reconnect(&transport()),
            Ok(Decision::Reconnect(_))
        ));
        assert_eq!(unexpected.load(Ordering::SeqCst), 1);
        assert!(matches!(
            worker.check_if_should_reconnect(&Error::SubscriptionClosed {
                message: String::new(),
                can_reconnect: true,
                no_docs_left: false,
            }),
            Ok(Decision::Reconnect(_))
        ));
        let aggregate = Error::Aggregate {
            message: String::new(),
            // C# stops at the first inner error that reconnects (checking `in_use` would cancel).
            inner: vec![transport(), in_use()],
        };
        assert!(matches!(
            worker.check_if_should_reconnect(&aggregate),
            Ok(Decision::Reconnect(_))
        ));
        assert!(!worker.is_cancelled());

        let error = worker
            .check_if_should_reconnect(&Error::SubscriptionDoesNotBelongToNode {
                message: "moved".into(),
                appropriate_node: Some("Z".into()),
                reasons: HashMap::new(),
            })
            .err()
            .expect("no node Z in the topology");
        assert_eq!(
            error.to_string(),
            "One or more errors occurred. (moved) (Could not redirect to Z, because it was not found in local topology, even after retrying)"
        );

        worker.state().last_connection_failure =
            Some(Instant::now() - worker.options.max_erroneous_period - Duration::from_secs(1));
        let error = worker
            .check_if_should_reconnect(&transport())
            .err()
            .expect("failing for too long");
        assert!(matches!(error, Error::SubscriptionInvalidState { .. }));
        assert_eq!(
            error.to_string(),
            "Subscription connection was in invalid state for more than 00:05:00 and therefore will be terminated"
        );

        assert!(matches!(
            worker.check_if_should_reconnect(&in_use()),
            Ok(Decision::Stop)
        ));
        assert!(worker.is_cancelled());
    }

    #[test]
    fn a_failing_node_is_not_a_redirect_target() {
        use crate::http::Topology;

        let node = |tag: &str| ServerNode::new(format!("http://{tag}"), "db").with_cluster_tag(tag);
        let selector = NodeSelector::new(Topology::new(1, vec![node("A"), node("B")]));
        let (index, _) = selector.requested_node("B").unwrap();
        assert!(assert_node_has_no_failures(Some(&selector), index, "B").is_ok());
        selector.on_failed_request(index);
        let error = assert_node_has_no_failures(Some(&selector), index, "B").unwrap_err();
        assert!(matches!(error, Error::RequestedNodeUnavailable { .. }));
        assert_eq!(
            error.to_string(),
            "Requested node B currently unavailable, please try again later."
        );
        assert!(assert_node_has_no_failures(Some(&selector), 0, "A").is_ok());
        assert!(assert_node_has_no_failures(None, 0, "A").is_ok());
    }

    #[tokio::test]
    async fn a_worker_runs_once_and_closes_before_running() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let worker = SubscriptionWorker::<Value>::new(
            store.clone(),
            "db".into(),
            SubscriptionWorkerOptions::new("sub"),
            ItemOps::documents(),
        );
        assert_eq!(store.subscription_registry().len(), 1);
        let closed = Arc::new(AtomicU64::new(0));
        let counter = closed.clone();
        let _registration = worker.on_closed(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        worker.close().await;
        assert!(store.subscription_registry().len() == 0);
        // `OnDisposed` runs once, however often the worker is closed.
        worker.close().await;
        worker.close_without_waiting().await;
        assert_eq!(closed.load(Ordering::SeqCst), 1);

        let worker = SubscriptionWorker::<Value>::new(
            store.clone(),
            "db".into(),
            SubscriptionWorkerOptions::new("sub"),
            ItemOps::documents(),
        );
        let first = worker.run(|_| async { Ok::<(), Error>(()) });
        let second = worker.run(|_| async { Ok::<(), Error>(()) }).await;
        assert_eq!(
            second.unwrap_err().to_string(),
            "The subscription is already running"
        );
        let closed = Arc::new(AtomicU64::new(0));
        let counter = closed.clone();
        let removed = worker.on_closed(|| panic!("unregistered"));
        removed.unregister();
        let _registration = worker.on_closed(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        worker.close().await;
        assert_eq!(closed.load(Ordering::SeqCst), 1);
        first.await.unwrap();
        drop(worker);
        assert!(store.subscription_registry().len() == 0);

        // Dropping a worker isn't closing it; the store closing its workers is.
        let dropped = SubscriptionWorker::<Value>::new(
            store.clone(),
            "db".into(),
            SubscriptionWorkerOptions::new("sub"),
            ItemOps::documents(),
        );
        let counter = closed.clone();
        let _registration = dropped.on_closed(move || {
            counter.fetch_add(10, Ordering::SeqCst);
        });
        drop(dropped);
        let kept = SubscriptionWorker::<Value>::new(
            store.clone(),
            "db".into(),
            SubscriptionWorkerOptions::new("sub"),
            ItemOps::documents(),
        );
        let counter = closed.clone();
        let _registration = kept.on_closed(move || {
            counter.fetch_add(100, Ordering::SeqCst);
        });
        store.close().await;
        assert_eq!(closed.load(Ordering::SeqCst), 101);
    }

    /// 7.2: C#'s `DisposeAsync` ends with `SetState(Stopped); OnDisposed(this);`, so an
    /// `on_closed` handler sees a stopped worker, whether the worker ran or not.
    #[tokio::test]
    async fn a_closed_worker_is_stopped_before_on_closed_runs() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let worker = |store: &DocumentStore| {
            let worker = SubscriptionWorker::<Value>::new(
                store.clone(),
                "db".into(),
                SubscriptionWorkerOptions::new("sub"),
                ItemOps::documents(),
            );
            let events: Arc<Mutex<Vec<String>>> = Arc::default();
            let states = events.clone();
            let state_changes = worker.on_state_changed(move |status| {
                lock(&states).push(format!("{:?}", status.state()));
            });
            let closed = events.clone();
            let shared = Arc::downgrade(&worker.handle.shared);
            let on_closed = worker.on_closed(move || {
                let state = shared.upgrade().expect("the worker").status().state();
                lock(&closed).push(format!("closed while {state:?}"));
            });
            (worker, events, (state_changes, on_closed))
        };

        // Never run: closing reports `Stopped` itself.
        let (never_run, events, _registrations) = worker(&store);
        assert_eq!(
            never_run.status().state(),
            SubscriptionWorkerState::NotStarted
        );
        never_run.close().await;
        assert_eq!(*lock(&events), ["Stopped", "closed while Stopped"]);
        assert_eq!(never_run.status().state(), SubscriptionWorkerState::Stopped);
        never_run.close().await;
        assert_eq!(lock(&events).len(), 2);

        // Run: the worker's task reports `Stopped` when it ends, which `close` waits for.
        let (run, events, _registrations) = worker(&store);
        let task = run.run(|_| async { Ok::<(), Error>(()) });
        run.close().await;
        let events = lock(&events).clone();
        assert_eq!(
            events.last().map(String::as_str),
            Some("closed while Stopped"),
            "{events:?}"
        );
        assert_eq!(
            events.iter().filter(|event| *event == "Stopped").count(),
            1,
            "{events:?}"
        );
        task.await.unwrap();
        store.close().await;
    }

    /// The store waits 3 seconds for its workers and then drops their `close` futures.
    #[tokio::test]
    async fn an_abandoned_close_still_finishes() {
        let (worker, shared) = shared(SubscriptionOpeningStrategy::OpenIfFree);
        let store = shared.store.clone();
        let closed = Arc::new(AtomicU64::new(0));
        let counter = closed.clone();
        let _registration = worker.on_closed(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        // A worker whose task doesn't end.
        shared.finished.send_replace(false);
        let abandoned = tokio::time::timeout(Duration::from_millis(50), shared.close(true)).await;
        assert!(abandoned.is_err());
        assert_eq!(closed.load(Ordering::SeqCst), 1);
        assert_eq!(store.subscription_registry().len(), 0);
        assert!(shared.is_cancelled());
        // Closed already: nothing more happens.
        worker.close().await;
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }
}
