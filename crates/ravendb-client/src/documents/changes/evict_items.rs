//! Port of `Raven.Client/Documents/Changes/EvictItemsFromCacheBasedOnChanges.cs` (with the
//! `AggressiveCacheDatabaseChanges` it owns): invalidates aggressively cached responses when
//! the server reports a change.
//!
//! The store creates one per database through
//! [`DocumentStore::listen_to_changes_and_update_the_cache`](crate::DocumentStore), the hook
//! C#'s `AggressivelyCacheFor` calls in `TrackChanges` mode. Every relevant change, and every
//! connection error (which may have hidden changes), bumps the request executor's cache
//! generation, so cached responses are revalidated with the server.
//!
//! Unlike C#, the generation is also bumped once the subscriptions are confirmed: responses
//! cached before the store listened may predate changes it never heard of, so they are
//! revalidated once instead of being served until they expire.

use super::change_notification::AggressiveCacheChange;
use super::database_changes::DatabaseChanges;
use super::{ChangesSubscription, DatabaseChange, replicate};
use crate::exceptions::{Error, Result};
use crate::http::RequestExecutor;
use futures_util::StreamExt as _;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// The connection's progress: `None` until the subscriptions are confirmed.
type Connected = Option<std::result::Result<(), Arc<Error>>>;

/// Port of `EvictItemsFromCacheBasedOnChanges`.
pub(crate) struct EvictItemsFromCacheBasedOnChanges {
    changes: DatabaseChanges,
    connected: watch::Receiver<Connected>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl EvictItemsFromCacheBasedOnChanges {
    /// Port of the constructor: connects and subscribes in the background (C#'s
    /// `_taskConnected`). Must be called inside a tokio runtime.
    pub(crate) fn new(request_executor: Arc<RequestExecutor>, changes: DatabaseChanges) -> Self {
        let (report, connected) = watch::channel(None);
        let task = tokio::spawn(run(request_executor, changes.clone(), report));
        Self {
            changes,
            connected,
            task: Mutex::new(Some(task)),
        }
    }

    /// Port of `EnsureConnectedAsync`: waits until the changes connected and the
    /// subscriptions are confirmed.
    pub(crate) async fn ensure_connected(&self) -> Result<()> {
        let mut connected = self.connected.clone();
        let outcome = connected.wait_for(Option::is_some).await.map(|v| v.clone());
        match outcome {
            Ok(Some(Ok(()))) => Ok(()),
            Ok(Some(Err(error))) => Err(replicate(&error)),
            _ => Err(Error::invalid_operation(
                "The aggressive cache's Changes API connection closed.",
            )),
        }
    }

    /// Port of `Dispose`: unsubscribes and closes the changes.
    pub(crate) async fn close(&self) {
        let task = self
            .task
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(task) = task {
            task.abort();
        }
        self.changes.close().await;
    }
}

impl std::fmt::Debug for EvictItemsFromCacheBasedOnChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvictItemsFromCacheBasedOnChanges")
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// `EnsureConnectedInternalAsync` followed by the observers' `OnNext` and `OnError`.
async fn run(
    executor: Arc<RequestExecutor>,
    changes: DatabaseChanges,
    report: watch::Sender<Connected>,
) {
    let subscribed = subscribe(&changes).await;
    let (documents, indexes, aggressive) = match subscribed {
        Ok(subscriptions) => {
            // Not in C#: what was cached before now may be stale (see the module docs).
            executor.cache().increment_generation();
            report.send_replace(Some(Ok(())));
            subscriptions
        }
        Err(error) => {
            report.send_replace(Some(Err(Arc::new(error))));
            return;
        }
    };
    let bump = || executor.cache().increment_generation();
    let documents = invalidate(documents, |change| {
        AggressiveCacheChange::should_update_for_document(change)
    });
    let indexes = invalidate(indexes, |change| {
        AggressiveCacheChange::should_update_for_index(change)
    });
    let aggressive = invalidate(aggressive, |_| true);
    futures_util::stream::select_all([documents, indexes, aggressive])
        .for_each(|invalidate| {
            if invalidate {
                bump();
            }
            std::future::ready(())
        })
        .await;
}

type Subscriptions = (
    Option<ChangesSubscription<super::DocumentChange>>,
    Option<ChangesSubscription<super::IndexChange>>,
    Option<ChangesSubscription<AggressiveCacheChange>>,
);

async fn subscribe(changes: &DatabaseChanges) -> Result<Subscriptions> {
    changes.ensure_connected_now().await?;
    let features = changes.supported_features().await?;
    if features.aggressive_caching_change {
        let aggressive = changes.for_aggressive_caching()?;
        aggressive.ensure_subscribed_now().await?;
        Ok((None, None, Some(aggressive)))
    } else {
        let documents = changes.for_all_documents()?;
        let indexes = changes.for_all_indexes()?;
        documents.ensure_subscribed_now().await?;
        indexes.ensure_subscribed_now().await?;
        Ok((Some(documents), Some(indexes), None))
    }
}

/// A stream of "invalidate the cache?" answers: `should(change)` for changes, `true` for
/// errors (C#'s `OnError`: any error means the connection dropped).
fn invalidate<T: DatabaseChange>(
    subscription: Option<ChangesSubscription<T>>,
    should: impl Fn(&T) -> bool + Send + 'static,
) -> futures_util::stream::BoxStream<'static, bool> {
    match subscription {
        Some(subscription) => subscription
            .map(move |change| change.as_ref().map_or(true, &should))
            .boxed(),
        None => futures_util::stream::empty().boxed(),
    }
}
