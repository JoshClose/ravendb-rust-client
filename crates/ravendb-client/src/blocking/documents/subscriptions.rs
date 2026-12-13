//! Blocking data subscriptions: [`DocumentSubscriptions`], [`SubscriptionWorker`],
//! [`SubscriptionRun`] and [`SubscriptionBatch`].
//!
//! A worker's batch processor is a plain closure. It runs on a thread of its own (one per
//! [`run`](SubscriptionWorker::run)), outside the store's runtime, so it can use the blocking
//! API: open a session from the batch, load, store, save. The worker itself (the connection,
//! reading the next batch, acknowledging) runs in the store's runtime, as in the async API.
//!
//! The options, criteria and state types are the async API's, from
//! [`crate::documents::subscriptions`].

use super::session::DocumentSession;
use crate::blocking::runtime::Runtime;
use crate::documents::EventRegistration;
use crate::documents::session::{Document, SessionOptions};
use crate::documents::subscriptions::{
    CounterIncludes, DocumentSubscriptions as AsyncDocumentSubscriptions, Revision,
    SubscriptionBatch as AsyncSubscriptionBatch, SubscriptionBatchItem,
    SubscriptionCreationOptions, SubscriptionRun as AsyncSubscriptionRun, SubscriptionState,
    SubscriptionUpdateOptions, SubscriptionWorker as AsyncSubscriptionWorker,
    SubscriptionWorkerOptions, SubscriptionWorkerStatus,
};
use crate::exceptions::{BoxError, Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::any::Any;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::oneshot;

/// The blocking form of [`crate::documents::subscriptions::DocumentSubscriptions`]: creates,
/// updates, deletes and lists subscriptions, and makes workers. From
/// [`DocumentStore::subscriptions`](crate::blocking::DocumentStore::subscriptions).
///
/// ```no_run
/// use ravendb_client::documents::subscriptions::{
///     SubscriptionCreationOptions, SubscriptionWorkerOptions,
/// };
///
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let subscriptions = store.subscriptions();
/// let name = subscriptions.create(SubscriptionCreationOptions::new().query("from Orders"))?;
///
/// let worker = subscriptions
///     .subscription_worker::<serde_json::Value>(SubscriptionWorkerOptions::new(&name))?;
/// let run = worker.run(|batch| {
///     for item in batch.items() {
///         println!("{}", item.id());
///     }
///     Ok::<_, ravendb_client::Error>(())
/// });
/// // ... later
/// worker.close();
/// run.wait()?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct DocumentSubscriptions {
    inner: AsyncDocumentSubscriptions,
    runtime: Runtime,
}

impl fmt::Debug for DocumentSubscriptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl DocumentSubscriptions {
    pub(crate) fn new(inner: AsyncDocumentSubscriptions, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`for_database`](AsyncDocumentSubscriptions::for_database) in the async API.
    #[must_use]
    pub fn for_database(&self, database: impl Into<String>) -> Self {
        Self::new(self.inner.for_database(database), self.runtime.clone())
    }

    /// Same as [`create`](AsyncDocumentSubscriptions::create) in the async API: creates a
    /// subscription and returns its name.
    pub fn create(&self, options: SubscriptionCreationOptions) -> Result<String> {
        self.runtime.block_on(self.inner.create(options))
    }

    /// Same as [`create_for`](AsyncDocumentSubscriptions::create_for) in the async API.
    pub fn create_for<T: Document>(&self, options: SubscriptionCreationOptions) -> Result<String> {
        self.runtime.block_on(self.inner.create_for::<T>(options))
    }

    /// Same as [`create_for_revisions`](AsyncDocumentSubscriptions::create_for_revisions) in
    /// the async API.
    pub fn create_for_revisions<T: Document>(
        &self,
        options: SubscriptionCreationOptions,
    ) -> Result<String> {
        self.runtime
            .block_on(self.inner.create_for_revisions::<T>(options))
    }

    /// Same as [`update`](AsyncDocumentSubscriptions::update) in the async API.
    pub fn update(&self, options: SubscriptionUpdateOptions) -> Result<String> {
        self.runtime.block_on(self.inner.update(options))
    }

    /// Same as [`delete`](AsyncDocumentSubscriptions::delete) in the async API.
    pub fn delete(&self, name: impl Into<String>) -> Result<()> {
        self.runtime.block_on(self.inner.delete(name))
    }

    /// Same as [`subscriptions`](AsyncDocumentSubscriptions::subscriptions) in the async API.
    pub fn subscriptions(&self, start: i32, take: i32) -> Result<Vec<SubscriptionState>> {
        self.runtime.block_on(self.inner.subscriptions(start, take))
    }

    /// Same as [`subscription_state`](AsyncDocumentSubscriptions::subscription_state) in the
    /// async API.
    pub fn subscription_state(&self, name: &str) -> Result<SubscriptionState> {
        self.runtime.block_on(self.inner.subscription_state(name))
    }

    /// Same as [`drop_connection`](AsyncDocumentSubscriptions::drop_connection) in the async
    /// API.
    pub fn drop_connection(&self, name: impl Into<String>) -> Result<()> {
        self.runtime.block_on(self.inner.drop_connection(name))
    }

    /// Same as
    /// [`drop_subscription_worker`](AsyncDocumentSubscriptions::drop_subscription_worker) in
    /// the async API.
    pub fn drop_subscription_worker<T: Send + Sync + 'static>(
        &self,
        worker: &SubscriptionWorker<T>,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.drop_subscription_worker(&worker.inner))
    }

    /// Same as [`enable`](AsyncDocumentSubscriptions::enable) in the async API.
    pub fn enable(&self, name: &str) -> Result<()> {
        self.runtime.block_on(self.inner.enable(name))
    }

    /// Same as [`disable`](AsyncDocumentSubscriptions::disable) in the async API.
    pub fn disable(&self, name: &str) -> Result<()> {
        self.runtime.block_on(self.inner.disable(name))
    }

    /// Same as [`subscription_worker`](AsyncDocumentSubscriptions::subscription_worker) in
    /// the async API: a worker for the subscription; start it with
    /// [`run`](SubscriptionWorker::run).
    pub fn subscription_worker<T: Document>(
        &self,
        options: impl Into<SubscriptionWorkerOptions>,
    ) -> Result<SubscriptionWorker<T>> {
        let worker = self
            .runtime
            .entered(|| self.inner.subscription_worker::<T>(options))?;
        Ok(SubscriptionWorker::new(worker, self.runtime.clone()))
    }

    /// Same as
    /// [`subscription_worker_for_revisions`](AsyncDocumentSubscriptions::subscription_worker_for_revisions)
    /// in the async API.
    pub fn subscription_worker_for_revisions<T: DeserializeOwned + Send + Sync + 'static>(
        &self,
        options: impl Into<SubscriptionWorkerOptions>,
    ) -> Result<SubscriptionWorker<Revision<T>>> {
        let worker = self
            .runtime
            .entered(|| self.inner.subscription_worker_for_revisions::<T>(options))?;
        Ok(SubscriptionWorker::new(worker, self.runtime.clone()))
    }
}

/// A batch handed to the processor thread, and where to send the processor's result.
type Job<T> = (
    AsyncSubscriptionBatch<T>,
    oneshot::Sender<std::result::Result<(), BoxError>>,
);

/// The blocking form of [`crate::documents::subscriptions::SubscriptionWorker`]: processes
/// the batches of a subscription with a synchronous processor.
///
/// Closing it with [`close`](Self::close) stops it; dropping it and its
/// [`SubscriptionRun`] stops it too, without waiting.
pub struct SubscriptionWorker<T: 'static> {
    inner: AsyncSubscriptionWorker<T>,
    runtime: Runtime,
}

impl<T: 'static> fmt::Debug for SubscriptionWorker<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: Send + Sync + 'static> SubscriptionWorker<T> {
    fn new(inner: AsyncSubscriptionWorker<T>, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async worker this one wraps.
    pub fn as_async(&self) -> &AsyncSubscriptionWorker<T> {
        &self.inner
    }

    /// Same as [`subscription_name`](AsyncSubscriptionWorker::subscription_name) in the async
    /// API.
    pub fn subscription_name(&self) -> &str {
        self.inner.subscription_name()
    }

    /// Same as [`worker_id`](AsyncSubscriptionWorker::worker_id) in the async API.
    pub fn worker_id(&self) -> &str {
        self.inner.worker_id()
    }

    /// Same as [`options`](AsyncSubscriptionWorker::options) in the async API.
    pub fn options(&self) -> &SubscriptionWorkerOptions {
        self.inner.options()
    }

    /// Same as [`database`](AsyncSubscriptionWorker::database) in the async API.
    pub fn database(&self) -> &str {
        self.inner.database()
    }

    /// Same as [`current_node_tag`](AsyncSubscriptionWorker::current_node_tag) in the async
    /// API.
    pub fn current_node_tag(&self) -> Option<String> {
        self.inner.current_node_tag()
    }

    /// Same as [`status`](AsyncSubscriptionWorker::status) in the async API (RavenDB 7.2).
    pub fn status(&self) -> SubscriptionWorkerStatus {
        self.inner.status()
    }

    /// Same as [`on_state_changed`](AsyncSubscriptionWorker::on_state_changed) in the async
    /// API (RavenDB 7.2). The handler runs on the store's runtime, like the worker's other
    /// event handlers, so it must not call the blocking API.
    pub fn on_state_changed(
        &self,
        handler: impl Fn(&SubscriptionWorkerStatus) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.on_state_changed(handler)
    }

    /// The blocking form of [`run`](AsyncSubscriptionWorker::run): starts the worker with
    /// `processor`, which runs once per batch on a thread of its own; the batch is
    /// acknowledged when it returns `Ok`. It returns right away; the returned
    /// [`SubscriptionRun`] reports why the worker stopped.
    ///
    /// The processor may use the blocking API (it runs outside the store's runtime). An `Err`
    /// (or a panic) stops the worker with [`Error::SubscriberError`], unless the options
    /// ignore subscriber errors. A worker runs once: running it again fails.
    ///
    /// # Panics
    ///
    /// Panics if the processor thread can't be started.
    pub fn run<F, E>(&self, mut processor: F) -> SubscriptionRun
    where
        F: FnMut(SubscriptionBatch<T>) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let (jobs, received) = mpsc::channel::<Job<T>>();
        let runtime = self.runtime.clone();
        let thread = thread::Builder::new()
            .name("ravendb-subscription".to_owned())
            .spawn(move || {
                // Ends when the worker drops the processor (it stopped).
                for (batch, reply) in received {
                    let batch = SubscriptionBatch::new(batch, runtime.clone());
                    let result = panic::catch_unwind(AssertUnwindSafe(|| processor(batch)));
                    let result = match result {
                        Ok(result) => result.map_err(Into::into),
                        Err(panic) => Err(panic_error(panic.as_ref())),
                    };
                    let _ = reply.send(result);
                }
            })
            .expect("could not start the subscription processor thread");
        let run = self.runtime.entered(|| {
            self.inner.run(move |batch| {
                let (reply, response) = oneshot::channel();
                let sent = jobs.send((batch, reply)).is_ok();
                async move {
                    if !sent {
                        return Err(stopped());
                    }
                    response.await.unwrap_or_else(|_| Err(stopped()))
                }
            })
        });
        SubscriptionRun {
            inner: run,
            runtime: self.runtime.clone(),
            thread: Some(thread),
        }
    }

    /// Same as [`close`](AsyncSubscriptionWorker::close) in the async API: stops the worker,
    /// closes its connection and waits until it stopped.
    pub fn close(&self) {
        self.runtime.block_on(self.inner.close());
    }

    /// Same as [`close_without_waiting`](AsyncSubscriptionWorker::close_without_waiting) in the
    /// async API.
    pub fn close_without_waiting(&self) {
        self.runtime.block_on(self.inner.close_without_waiting());
    }

    /// Same as [`on_after_acknowledgment`](AsyncSubscriptionWorker::on_after_acknowledgment)
    /// in the async API, with a synchronous handler that gets the async batch. The handler
    /// runs inside the store's runtime: it must not call the blocking API.
    pub fn on_after_acknowledgment<H>(&self, handler: H) -> EventRegistration
    where
        H: Fn(AsyncSubscriptionBatch<T>) + Send + Sync + 'static,
    {
        self.inner.on_after_acknowledgment(move |batch| {
            handler(batch);
            std::future::ready(())
        })
    }

    /// Same as [`on_established_subscription_connection`](AsyncSubscriptionWorker::on_established_subscription_connection) in the async API.
    /// The handler runs inside the store's runtime: it must not call the blocking API.
    pub fn on_established_subscription_connection(
        &self,
        handler: impl Fn() + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.on_established_subscription_connection(handler)
    }

    /// Same as
    /// [`on_subscription_connection_retry`](AsyncSubscriptionWorker::on_subscription_connection_retry)
    /// in the async API. The handler runs inside the store's runtime: it must not call the
    /// blocking API.
    pub fn on_subscription_connection_retry(
        &self,
        handler: impl Fn(&Error) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.on_subscription_connection_retry(handler)
    }

    /// Same as
    /// [`on_unexpected_subscription_error`](AsyncSubscriptionWorker::on_unexpected_subscription_error)
    /// in the async API. The handler runs inside the store's runtime: it must not call the
    /// blocking API.
    pub fn on_unexpected_subscription_error(
        &self,
        handler: impl Fn(&Error) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.on_unexpected_subscription_error(handler)
    }

    /// Same as [`on_closed`](AsyncSubscriptionWorker::on_closed) in the async API. The handler
    /// runs inside the store's runtime: it must not call the blocking API.
    pub fn on_closed(&self, handler: impl Fn() + Send + Sync + 'static) -> EventRegistration {
        self.inner.on_closed(handler)
    }
}

/// The error a processor result gets when the processor thread is gone.
fn stopped() -> BoxError {
    "the subscription processor thread stopped".into()
}

/// The error a panicking processor reports.
fn panic_error(panic: &(dyn Any + Send)) -> BoxError {
    let message = panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a non-string payload".to_owned());
    format!("the subscription processor panicked: {message}").into()
}

/// The blocking form of [`crate::documents::subscriptions::SubscriptionRun`]: a running
/// worker, from [`SubscriptionWorker::run`]. [`wait`](Self::wait) blocks until the worker
/// stops: `Ok` after [`SubscriptionWorker::close`], the error that stopped it otherwise.
///
/// The worker runs whether or not anyone waits; dropping this and the worker stops it.
#[must_use = "the run reports why the worker stopped"]
pub struct SubscriptionRun {
    inner: AsyncSubscriptionRun,
    runtime: Runtime,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for SubscriptionRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl SubscriptionRun {
    /// Blocks until the worker stops, and waits for the processor thread to finish.
    pub fn wait(mut self) -> Result<()> {
        let result = self.runtime.block_on(&mut self.inner);
        self.join();
        result
    }

    /// Waits at most `timeout` for the worker to stop: `None` if it is still running.
    pub fn wait_timeout(&mut self, timeout: Duration) -> Option<Result<()>> {
        let run = &mut self.inner;
        // The timer is created inside the runtime's context.
        let result = self
            .runtime
            .block_on(async move { tokio::time::timeout(timeout, run).await })
            .ok()?;
        self.join();
        Some(result)
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            // The processor thread can't wait for itself.
            if thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

/// The blocking form of [`crate::documents::subscriptions::SubscriptionBatch`]: the batch a
/// processor gets. [`open_session`](Self::open_session) opens a blocking session that tracks
/// the batch's documents.
pub struct SubscriptionBatch<T> {
    inner: AsyncSubscriptionBatch<T>,
    runtime: Runtime,
}

impl<T> Clone for SubscriptionBatch<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            runtime: self.runtime.clone(),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for SubscriptionBatch<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T> SubscriptionBatch<T> {
    fn new(inner: AsyncSubscriptionBatch<T>, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async form of the batch.
    pub fn as_async(&self) -> &AsyncSubscriptionBatch<T> {
        &self.inner
    }

    /// Same as [`items`](AsyncSubscriptionBatch::items) in the async API.
    pub fn items(&self) -> &[SubscriptionBatchItem<T>] {
        self.inner.items()
    }

    /// Same as
    /// [`number_of_items_in_batch`](AsyncSubscriptionBatch::number_of_items_in_batch) in the
    /// async API.
    pub fn number_of_items_in_batch(&self) -> usize {
        self.inner.number_of_items_in_batch()
    }

    /// Same as [`number_of_includes`](AsyncSubscriptionBatch::number_of_includes) in the async
    /// API.
    pub fn number_of_includes(&self) -> usize {
        self.inner.number_of_includes()
    }

    /// Same as
    /// [`last_sent_change_vector_in_batch`](AsyncSubscriptionBatch::last_sent_change_vector_in_batch)
    /// in the async API.
    pub fn last_sent_change_vector_in_batch(&self) -> Option<&str> {
        self.inner.last_sent_change_vector_in_batch()
    }

    /// Same as [`includes`](AsyncSubscriptionBatch::includes) in the async API.
    pub fn includes(&self) -> &[Map<String, Value>] {
        self.inner.includes()
    }

    /// Same as [`counter_includes`](AsyncSubscriptionBatch::counter_includes) in the async API.
    pub fn counter_includes(&self) -> &[CounterIncludes] {
        self.inner.counter_includes()
    }

    /// Same as [`time_series_includes`](AsyncSubscriptionBatch::time_series_includes) in the
    /// async API.
    pub fn time_series_includes(&self) -> &[Map<String, Value>] {
        self.inner.time_series_includes()
    }

    /// Same as [`database`](AsyncSubscriptionBatch::database) in the async API.
    pub fn database(&self) -> &str {
        self.inner.database()
    }

    /// Same as [`open_session`](AsyncSubscriptionBatch::open_session) in the async API: a
    /// blocking session that tracks the batch's documents.
    pub fn open_session(&self) -> Result<DocumentSession> {
        self.open_session_with(SessionOptions::new())
    }

    /// Same as [`open_session_with`](AsyncSubscriptionBatch::open_session_with) in the async
    /// API.
    pub fn open_session_with(&self, options: SessionOptions) -> Result<DocumentSession> {
        let session = self
            .runtime
            .entered(|| self.inner.open_session_with(options))?;
        Ok(DocumentSession::new(session, self.runtime.clone()))
    }
}
