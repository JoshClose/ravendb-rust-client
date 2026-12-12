//! Port of `ChangesObservable.cs`, `IChangesObservable.cs` and the `DatabaseChange` base class
//! (`DatabaseChange.cs`): the changes of one subscription, as a [`Stream`].

use super::change_notification::{
    AggressiveCacheChange, CounterChange, DocumentChange, IndexChange, TimeSeriesChange,
};
use super::connection_state::{SubscribeStatus, disposed};
use super::database_changes::Inner;
use super::replicate;
use crate::documents::operations::OperationStatusChange;
use crate::exceptions::Result;
use futures_util::Stream;
use std::fmt;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::sync::{mpsc, watch};

/// A notification as the connection dispatches it to every connection state (C#'s typed
/// `Send` overloads of `DatabaseConnectionState`).
#[derive(Debug, Clone)]
pub enum Notification {
    Document(DocumentChange),
    Index(IndexChange),
    Counter(CounterChange),
    TimeSeries(TimeSeriesChange),
    Operation(OperationStatusChange),
    AggressiveCache,
}

pub mod sealed {
    /// Picks a subscription's change type out of a notification.
    pub trait Sealed: Sized {
        fn from_notification(notification: &super::Notification) -> Option<&Self>;
    }
}

/// Port of the `DatabaseChange` base class: the changes a [`ChangesSubscription`] delivers.
///
/// Implemented by [`DocumentChange`], [`IndexChange`], [`CounterChange`],
/// [`TimeSeriesChange`] and [`OperationStatusChange`]; it can't be implemented outside this
/// crate.
pub trait DatabaseChange: sealed::Sealed + Clone + Send + 'static {}

macro_rules! database_change {
    ($($type:ty => $variant:ident),* $(,)?) => {
        $(
            impl sealed::Sealed for $type {
                fn from_notification(notification: &Notification) -> Option<&Self> {
                    match notification {
                        Notification::$variant(change) => Some(change),
                        _ => None,
                    }
                }
            }
            impl DatabaseChange for $type {}
        )*
    };
}

database_change! {
    DocumentChange => Document,
    IndexChange => Index,
    CounterChange => Counter,
    TimeSeriesChange => TimeSeries,
    OperationStatusChange => Operation,
}

impl sealed::Sealed for AggressiveCacheChange {
    fn from_notification(notification: &Notification) -> Option<&Self> {
        static CHANGE: AggressiveCacheChange = AggressiveCacheChange;
        matches!(notification, Notification::AggressiveCache).then_some(&CHANGE)
    }
}
impl DatabaseChange for AggressiveCacheChange {}

/// Unsubscribes when dropped (C#'s `DisposeInternal`): the last subscription of a key sends
/// the `unwatch-…` command.
pub(super) struct Registration {
    pub(super) changes: Arc<Inner>,
    pub(super) key: String,
    pub(super) state_id: u64,
    pub(super) subscriber_id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.changes
            .unsubscribe(&self.key, self.state_id, self.subscriber_id);
    }
}

/// The changes of one subscription (C#'s `IChangesObservable<T>` with one subscribed
/// observer), as a [`Stream`] of `Result<T>`.
///
/// Created by the `for_*` methods of [`DatabaseChanges`](super::DatabaseChanges); the server
/// is asked to send the changes when the first subscription for them is created. Dropping the
/// subscription unsubscribes; when no subscription for the same changes is left, the server
/// is asked to stop sending them.
///
/// The stream:
///
/// - yields `Ok(change)` for each matching change, in the order the server sent them;
/// - yields `Err(error)` when the connection reports an error (C#'s `OnError`): an error
///   notification from the server, or a failure the connection can't recover from. It keeps
///   going after an error, since the connection reconnects by itself;
/// - ends when the changes are closed (with [`DatabaseChanges::close`](super::DatabaseChanges::close)
///   or when the store closes), or after an error the connection can't recover from (the
///   database was deleted, for example).
///
/// Changes are buffered without limit until they are read, so read the stream (or drop it)
/// promptly.
pub struct ChangesSubscription<T> {
    receiver: mpsc::UnboundedReceiver<Result<T>>,
    status: watch::Receiver<SubscribeStatus>,
    _registration: Registration,
    _change: PhantomData<fn() -> T>,
}

impl<T: DatabaseChange> ChangesSubscription<T> {
    pub(super) fn new(
        receiver: mpsc::UnboundedReceiver<Result<T>>,
        status: watch::Receiver<SubscribeStatus>,
        registration: Registration,
    ) -> Self {
        Self {
            receiver,
            status,
            _registration: registration,
            _change: PhantomData,
        }
    }

    /// Port of `EnsureSubscribedNow`: waits until the server confirmed the subscription
    /// (connecting first if needed).
    ///
    /// Fails if the subscribe command failed or wasn't confirmed within 15 seconds
    /// ([`Error::Timeout`](crate::Error::Timeout)), if the connection reported an error, or
    /// if the changes were closed ([`Error::InvalidOperation`](crate::Error::InvalidOperation),
    /// "Cannot access a disposed object.").
    pub async fn ensure_subscribed_now(&self) -> Result<()> {
        let mut status = self.status.clone();
        let outcome = match status
            .wait_for(|status| !matches!(status, SubscribeStatus::Pending))
            .await
        {
            Ok(status) => status.clone(),
            Err(_) => SubscribeStatus::Failed(Arc::new(disposed())),
        };
        match outcome {
            SubscribeStatus::Subscribed => Ok(()),
            SubscribeStatus::Failed(error) => Err(replicate(&error)),
            SubscribeStatus::Pending => Err(disposed()),
        }
    }
}

impl<T: DatabaseChange> Stream for ChangesSubscription<T> {
    type Item = Result<T>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut().receiver.poll_recv(cx)
    }
}

impl<T> fmt::Debug for ChangesSubscription<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangesSubscription")
            .field("key", &self._registration.key)
            .field("change", &std::any::type_name::<T>())
            .finish_non_exhaustive()
    }
}
