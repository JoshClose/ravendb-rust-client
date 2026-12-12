//! The blocking Changes API: [`DatabaseChanges`], [`SingleNodeDatabaseChanges`] and
//! [`ChangesSubscription`].
//!
//! A subscription can be read two ways:
//!
//! - as an [`Iterator`] on the calling thread: `next()` blocks until a change arrives, and
//!   [`next_timeout`](ChangesSubscription::next_timeout) and
//!   [`try_next`](ChangesSubscription::try_next) bound the wait;
//! - with a callback on a thread of its own:
//!   [`subscribe`](ChangesSubscription::subscribe) returns a [`ChangesObserver`] that stops
//!   the thread when it is dropped.
//!
//! The change types ([`DocumentChange`], [`IndexChange`], …) are the async API's, from
//! [`crate::documents::changes`].

use crate::blocking::runtime::Runtime;
use crate::documents::EventRegistration;
use crate::documents::changes::{
    ChangesSubscription as AsyncChangesSubscription, CounterChange, DatabaseChange,
    DatabaseChanges as AsyncDatabaseChanges, DocumentChange, IndexChange, OperationStatusChange,
    SingleNodeDatabaseChanges as AsyncSingleNodeDatabaseChanges, TimeSeriesChange,
};
use crate::exceptions::{Error, Result};
use futures_util::{FutureExt, StreamExt};
use std::any::Any;
use std::fmt;
use std::ops::Deref;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::oneshot;

/// The blocking form of [`crate::documents::changes::DatabaseChanges`]: the Changes API of
/// one database, from [`DocumentStore::changes`](crate::blocking::DocumentStore::changes).
/// Clones are cheap and share the connection.
///
/// ```no_run
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let changes = store.changes(None)?;
/// let mut users = changes.for_documents_in_collection("Users")?;
/// users.ensure_subscribed_now()?;
/// for change in users.take(10) {
///     let change = change?;
///     println!("{} {:?}", change.change_type, change.id);
/// }
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct DatabaseChanges {
    inner: AsyncDatabaseChanges,
    runtime: Runtime,
}

impl fmt::Debug for DatabaseChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

/// Forwards `for_*` methods, wrapping the subscriptions they return.
macro_rules! forward_subscriptions {
    ($( fn $name:ident $(<$generic:ident: ?Sized + Any>)? ($($arg:ident: $ty:ty),*) -> $change:ty; )*) => {
        $(
            #[doc = concat!(
                "Same as [`", stringify!($name), "`](AsyncDatabaseChanges::",
                stringify!($name), ") in the async API."
            )]
            pub fn $name $(<$generic: ?Sized + Any>)? (&self, $($arg: $ty),*)
                -> Result<ChangesSubscription<$change>>
            {
                let subscription = self
                    .runtime
                    .entered(|| self.inner.$name $(::<$generic>)? ($($arg),*))?;
                Ok(ChangesSubscription::new(subscription, self.runtime.clone()))
            }
        )*
    };
}

impl DatabaseChanges {
    pub(crate) fn new(inner: AsyncDatabaseChanges, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async form of these changes.
    pub fn as_async(&self) -> &AsyncDatabaseChanges {
        &self.inner
    }

    /// Same as [`database`](AsyncDatabaseChanges::database) in the async API.
    pub fn database(&self) -> &str {
        self.inner.database()
    }

    /// Same as [`is_connected`](AsyncDatabaseChanges::is_connected) in the async API.
    pub fn is_connected(&self) -> bool {
        self.inner.is_connected()
    }

    /// Same as [`ensure_connected_now`](AsyncDatabaseChanges::ensure_connected_now) in the
    /// async API: opens the connection if needed and waits until it is up.
    pub fn ensure_connected_now(&self) -> Result<()> {
        self.runtime.block_on(self.inner.ensure_connected_now())
    }

    /// Same as
    /// [`on_connection_status_changed`](AsyncDatabaseChanges::on_connection_status_changed) in
    /// the async API. The handler runs inside the store's runtime: it must not call the
    /// blocking API.
    pub fn on_connection_status_changed(
        &self,
        handler: impl Fn(bool) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.on_connection_status_changed(handler)
    }

    /// Same as [`on_error`](AsyncDatabaseChanges::on_error) in the async API. The handler runs
    /// inside the store's runtime: it must not call the blocking API.
    pub fn on_error(&self, handler: impl Fn(&Error) + Send + Sync + 'static) -> EventRegistration {
        self.inner.on_error(handler)
    }

    forward_subscriptions! {
        fn for_document(id: &str) -> DocumentChange;
        fn for_all_documents() -> DocumentChange;
        fn for_documents_starting_with(prefix: &str) -> DocumentChange;
        fn for_documents_in_collection(name: &str) -> DocumentChange;
        fn for_documents_in_collection_of<T: ?Sized + Any>() -> DocumentChange;
        fn for_index(name: &str) -> IndexChange;
        fn for_all_indexes() -> IndexChange;
        fn for_all_counters() -> CounterChange;
        fn for_counter(name: &str) -> CounterChange;
        fn for_counter_of_document(document_id: &str, name: &str) -> CounterChange;
        fn for_counters_of_document(document_id: &str) -> CounterChange;
        fn for_all_time_series() -> TimeSeriesChange;
        fn for_time_series(name: &str) -> TimeSeriesChange;
        fn for_time_series_of_document(document_id: &str, name: &str) -> TimeSeriesChange;
        fn for_all_time_series_of_document(document_id: &str) -> TimeSeriesChange;
    }

    /// Same as [`close`](AsyncDatabaseChanges::close) in the async API: closes the connection;
    /// the subscriptions end.
    pub fn close(&self) {
        self.runtime.block_on(self.inner.close());
    }

    /// Same as [`is_closed`](AsyncDatabaseChanges::is_closed) in the async API.
    pub fn is_closed(&self) -> bool {
        self.inner.is_closed()
    }
}

/// The blocking form of [`crate::documents::changes::SingleNodeDatabaseChanges`]: the
/// changes of one node, from
/// [`DocumentStore::changes_for_node`](crate::blocking::DocumentStore::changes_for_node),
/// with the status changes of the operations running there. It derefs to
/// [`DatabaseChanges`] for everything else.
#[derive(Clone)]
pub struct SingleNodeDatabaseChanges {
    inner: AsyncSingleNodeDatabaseChanges,
    changes: DatabaseChanges,
}

impl fmt::Debug for SingleNodeDatabaseChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl SingleNodeDatabaseChanges {
    pub(crate) fn new(inner: AsyncSingleNodeDatabaseChanges, runtime: Runtime) -> Self {
        let changes = DatabaseChanges::new(inner.as_database_changes().clone(), runtime);
        Self { inner, changes }
    }

    /// The async form of these changes.
    pub fn as_async(&self) -> &AsyncSingleNodeDatabaseChanges {
        &self.inner
    }

    /// Same as [`node_tag`](AsyncSingleNodeDatabaseChanges::node_tag) in the async API.
    pub fn node_tag(&self) -> &str {
        self.inner.node_tag()
    }

    /// The node's [`DatabaseChanges`] (also reachable through `Deref`).
    pub fn as_database_changes(&self) -> &DatabaseChanges {
        &self.changes
    }

    /// Same as [`for_operation_id`](AsyncSingleNodeDatabaseChanges::for_operation_id) in the
    /// async API.
    pub fn for_operation_id(
        &self,
        operation_id: i64,
    ) -> Result<ChangesSubscription<OperationStatusChange>> {
        let runtime = &self.changes.runtime;
        let subscription = runtime.entered(|| self.inner.for_operation_id(operation_id))?;
        Ok(ChangesSubscription::new(subscription, runtime.clone()))
    }

    /// Same as [`for_all_operations`](AsyncSingleNodeDatabaseChanges::for_all_operations) in
    /// the async API.
    pub fn for_all_operations(&self) -> Result<ChangesSubscription<OperationStatusChange>> {
        let runtime = &self.changes.runtime;
        let subscription = runtime.entered(|| self.inner.for_all_operations())?;
        Ok(ChangesSubscription::new(subscription, runtime.clone()))
    }
}

impl Deref for SingleNodeDatabaseChanges {
    type Target = DatabaseChanges;

    fn deref(&self) -> &DatabaseChanges {
        &self.changes
    }
}

/// The blocking form of [`crate::documents::changes::ChangesSubscription`]: the changes of
/// one subscription, as an [`Iterator`] of `Result<T>`.
///
/// `next()` blocks until the next change arrives. Like the async stream, the iterator yields
/// `Err` items for errors the connection reports and keeps going (the connection reconnects
/// by itself), and ends when the changes are closed. Dropping the subscription unsubscribes.
/// Changes are buffered until they are read.
///
/// [`subscribe`](Self::subscribe) hands the changes to a callback on a thread of its own
/// instead.
pub struct ChangesSubscription<T> {
    inner: AsyncChangesSubscription<T>,
    runtime: Runtime,
}

impl<T> fmt::Debug for ChangesSubscription<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: DatabaseChange> ChangesSubscription<T> {
    fn new(inner: AsyncChangesSubscription<T>, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async form of this subscription, a [`Stream`](futures_util::Stream).
    pub fn into_async(self) -> AsyncChangesSubscription<T> {
        self.inner
    }

    /// Same as [`ensure_subscribed_now`](AsyncChangesSubscription::ensure_subscribed_now) in
    /// the async API: waits until the server confirmed the subscription, so changes made
    /// after it returns are reported.
    pub fn ensure_subscribed_now(&self) -> Result<()> {
        self.runtime.block_on(self.inner.ensure_subscribed_now())
    }

    /// The next change, waiting at most `timeout` for it.
    ///
    /// # Errors
    ///
    /// [`RecvTimeoutError::Timeout`] if no change arrived in time,
    /// [`RecvTimeoutError::Disconnected`] if the subscription ended (where `next()` returns
    /// `None`).
    pub fn next_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::result::Result<Result<T>, RecvTimeoutError> {
        let next = self.inner.next();
        // The timer is created inside the runtime's context.
        let next = self
            .runtime
            .block_on(async move { tokio::time::timeout(timeout, next).await });
        match next {
            Ok(Some(item)) => Ok(item),
            Ok(None) => Err(RecvTimeoutError::Disconnected),
            Err(_) => Err(RecvTimeoutError::Timeout),
        }
    }

    /// The next change if one has arrived, without waiting.
    ///
    /// # Errors
    ///
    /// [`TryRecvError::Empty`] if no change is waiting, [`TryRecvError::Disconnected`] if the
    /// subscription ended.
    pub fn try_next(&mut self) -> std::result::Result<Result<T>, TryRecvError> {
        match self.inner.next().now_or_never() {
            Some(Some(item)) => Ok(item),
            Some(None) => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    /// Hands every change (and every error) to `observer` on a thread of its own, until the
    /// subscription ends or the returned [`ChangesObserver`] is dropped or closed. This is the
    /// C# `Subscribe(observer)` shape.
    ///
    /// The callback runs outside the store's runtime, so it may call the blocking API.
    ///
    /// ```no_run
    /// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
    /// let changes = store.changes(None)?;
    /// let users = changes.for_documents_in_collection("Users")?;
    /// users.ensure_subscribed_now()?;
    /// let observer = users.subscribe(|change| match change {
    ///     Ok(change) => println!("{} {:?}", change.change_type, change.id),
    ///     Err(error) => eprintln!("{error}"),
    /// });
    /// // ... later: stop it.
    /// observer.close();
    /// # Ok(()) }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics if the thread can't be started.
    pub fn subscribe<F>(self, mut observer: F) -> ChangesObserver
    where
        F: FnMut(Result<T>) + Send + 'static,
    {
        let (stop, mut stopped) = oneshot::channel::<()>();
        let Self {
            inner: mut subscription,
            runtime,
        } = self;
        let thread = thread::Builder::new()
            .name("ravendb-changes".to_owned())
            .spawn(move || {
                loop {
                    // The callback runs outside `block_on`, with no runtime context, so it can
                    // use the blocking API.
                    let next = runtime.block_on(async {
                        tokio::select! {
                            _ = &mut stopped => None,
                            next = subscription.next() => next,
                        }
                    });
                    match next {
                        Some(item) => observer(item),
                        None => break,
                    }
                }
                // Unsubscribe before the runtime handle goes.
                drop(subscription);
                drop(runtime);
            })
            .expect("could not start the Changes API observer thread");
        ChangesObserver {
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl<T: DatabaseChange> Iterator for ChangesSubscription<T> {
    type Item = Result<T>;

    /// The next change, blocking until it arrives; `None` when the subscription ended.
    fn next(&mut self) -> Option<Result<T>> {
        self.runtime.block_on(self.inner.next())
    }
}

/// A callback reading a [`ChangesSubscription`] on a thread of its own, from
/// [`ChangesSubscription::subscribe`]. Dropping it (or calling [`close`](Self::close)) stops
/// the thread and unsubscribes.
#[must_use = "dropping the observer stops it"]
pub struct ChangesObserver {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for ChangesObserver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangesObserver")
            .field("finished", &self.is_finished())
            .finish()
    }
}

impl ChangesObserver {
    /// Whether the thread has stopped: the subscription ended, or the callback panicked.
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Stops the thread and waits until the callback returned, if it is running. Called from
    /// the callback itself, it stops the thread after the callback returns.
    pub fn close(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            // A callback that drops its own observer can't wait for itself.
            if thread.thread().id() != thread::current().id() {
                // A panic in the callback was already reported by the panic hook.
                let _ = thread.join();
            }
        }
    }
}

impl Drop for ChangesObserver {
    fn drop(&mut self) {
        self.stop();
    }
}
