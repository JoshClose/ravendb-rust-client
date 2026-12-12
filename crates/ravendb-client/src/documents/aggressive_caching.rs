//! Port of the aggressive-caching members of `Raven.Client/Documents/DocumentStore.cs` and
//! `DocumentStoreBase.cs`: `AggressivelyCacheFor`, `AggressivelyCache` and
//! `DisableAggressiveCaching` (ADR-0009).
//!
//! C# keeps the options in an `AsyncLocal` per request executor and returns an
//! `IDisposable` that restores the old value. Here the store returns an
//! [`AggressiveCacheScope`], used one of two ways:
//!
//! - [`run`](AggressiveCacheScope::run) runs a future with the options in a task-local scope:
//!   only requests made by that future are affected, as with C#'s `AsyncLocal`;
//! - awaiting it gives an [`AggressiveCachingGuard`] that sets the options for every request
//!   of the executor until it is dropped.

use crate::documents::DocumentStore;
use crate::exceptions::Result;
use crate::http::aggressive_cache::in_scope;
use crate::http::{AggressiveCacheMode, AggressiveCacheOptions, RequestExecutor};
use futures_util::future::BoxFuture;
use std::fmt;
use std::future::IntoFuture;
use std::sync::Arc;
use std::time::Duration;

/// Aggressive caching.
impl DocumentStore {
    /// Port of `AggressivelyCacheFor(cacheDuration)`: responses cached in the HTTP cache are
    /// used for up to `duration` without asking the server. The mode is the conventions'
    /// ([`AggressiveCacheMode::TrackChanges`] by default: changes reported by the Changes API
    /// invalidate cached responses).
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # use ravendb_client::Document;
    /// # use serde::{Deserialize, Serialize};
    /// # #[derive(Serialize, Deserialize, Document)]
    /// # struct User { #[serde(default)] id: Option<String>, name: String }
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// // Only the requests of this future are cached aggressively:
    /// let user = store
    ///     .aggressively_cache_for(Duration::from_secs(300))
    ///     .run(async {
    ///         let mut session = store.open_session()?;
    ///         session.load::<User>("users/1").await
    ///     })
    ///     .await?;
    ///
    /// // Every request of the store's executor, until the guard is dropped:
    /// let guard = store.aggressively_cache_for(Duration::from_secs(300)).await?;
    /// drop(guard);
    /// # Ok(()) }
    /// ```
    pub fn aggressively_cache_for(&self, duration: Duration) -> AggressiveCacheScope {
        let mode = self.conventions().aggressive_cache().mode;
        AggressiveCacheScope::new(
            self.clone(),
            Some(AggressiveCacheOptions::new(duration, mode)),
        )
    }

    /// Port of `AggressivelyCache()`: [`aggressively_cache_for`](Self::aggressively_cache_for)
    /// with the conventions' duration and mode (a day, tracking changes, by default).
    pub fn aggressively_cache(&self) -> AggressiveCacheScope {
        AggressiveCacheScope::new(self.clone(), Some(self.conventions().aggressive_cache()))
    }

    /// Port of `DisableAggressiveCaching`: turns aggressive caching off (inside an
    /// aggressively cached scope, for example for a request that must see fresh data).
    pub fn disable_aggressive_caching(&self) -> AggressiveCacheScope {
        AggressiveCacheScope::new(self.clone(), None)
    }
}

/// Aggressive-caching settings for one database, from
/// [`DocumentStore::aggressively_cache_for`], [`aggressively_cache`](DocumentStore::aggressively_cache)
/// or [`disable_aggressive_caching`](DocumentStore::disable_aggressive_caching).
///
/// [`run`](Self::run) applies them to one future (C#'s `AsyncLocal` scope); awaiting the
/// value applies them to the whole executor until the returned guard is dropped.
#[must_use = "aggressive caching applies only through run() or the guard from .await"]
pub struct AggressiveCacheScope {
    store: DocumentStore,
    database: Option<String>,
    options: Option<AggressiveCacheOptions>,
}

impl fmt::Debug for AggressiveCacheScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AggressiveCacheScope")
            .field("database", &self.database)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl AggressiveCacheScope {
    fn new(store: DocumentStore, options: Option<AggressiveCacheOptions>) -> Self {
        Self {
            store,
            database: None,
            options,
        }
    }

    /// Port of the `mode` parameter: whether changes invalidate cached responses. No effect
    /// on [`disable_aggressive_caching`](DocumentStore::disable_aggressive_caching).
    pub fn mode(mut self, mode: AggressiveCacheMode) -> Self {
        if let Some(options) = &mut self.options {
            options.mode = mode;
        }
        self
    }

    /// Port of the `database` parameter: the database whose requests are affected (the
    /// store's default otherwise).
    pub fn for_database(mut self, database: impl Into<String>) -> Self {
        self.database = Some(database.into());
        self
    }

    /// The options this scope applies (`None` turns aggressive caching off).
    pub fn options(&self) -> Option<AggressiveCacheOptions> {
        self.options
    }

    /// The executor, after `FinalizeAggressiveCacheAsync`'s work: in
    /// [`AggressiveCacheMode::TrackChanges`] mode the store listens to the database's changes
    /// first, so cached responses are invalidated when documents or indexes change.
    async fn prepare(&self) -> Result<Arc<RequestExecutor>> {
        let database = self
            .store
            .get_database(self.database.as_deref())?
            .to_owned();
        let executor = self.store.request_executor(Some(&database))?;
        if let Some(options) = self.options
            && options.mode != AggressiveCacheMode::DoNotTrackChanges
        {
            self.store
                .listen_to_changes_and_update_the_cache(&database)
                .await?;
        }
        Ok(executor)
    }

    /// Runs `future` with these settings: the requests it makes to the database's executor
    /// use them, others don't (C#'s `AsyncLocal` scope). Scopes nest; the innermost wins.
    ///
    /// The settings live in a tokio task-local: tasks the future spawns don't inherit them
    /// (C#'s `AsyncLocal` would flow into `Task.Run`).
    pub async fn run<F, T>(self, future: F) -> Result<T>
    where
        F: Future<Output = Result<T>>,
    {
        let executor = self.prepare().await?;
        in_scope(executor.scope_key(), self.options, future).await
    }
}

impl IntoFuture for AggressiveCacheScope {
    type Output = Result<AggressiveCachingGuard>;
    type IntoFuture = BoxFuture<'static, Self::Output>;

    /// Port of `AggressivelyCacheForAsync`: sets the options on the executor and returns a
    /// guard that restores the previous ones when dropped.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let executor = self.prepare().await?;
            let previous = executor.set_aggressive_caching(self.options);
            Ok(AggressiveCachingGuard { executor, previous })
        })
    }
}

/// Port of `ReleaseAggressiveCache`: aggressive caching set on a request executor, for every
/// request it sends, until this guard is dropped (which restores the previous setting).
///
/// A task-local [`AggressiveCacheScope::run`] scope overrides it inside its future.
#[must_use = "aggressive caching stops when the guard is dropped"]
pub struct AggressiveCachingGuard {
    executor: Arc<RequestExecutor>,
    previous: Option<AggressiveCacheOptions>,
}

impl fmt::Debug for AggressiveCachingGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AggressiveCachingGuard")
            .field("options", &self.executor.aggressive_caching())
            .field("previous", &self.previous)
            .finish()
    }
}

impl Drop for AggressiveCachingGuard {
    fn drop(&mut self) {
        self.executor.set_aggressive_caching(self.previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store")
    }

    #[tokio::test]
    async fn guards_set_and_restore_the_executor_options() {
        let store = store();
        let executor = store.request_executor(None).unwrap();
        assert_eq!(executor.aggressive_caching(), None);
        let guard = store
            .aggressively_cache_for(Duration::from_secs(5))
            .mode(AggressiveCacheMode::DoNotTrackChanges)
            .await
            .unwrap();
        let options = executor.aggressive_caching().expect("on");
        assert_eq!(options.duration, Duration::from_secs(5));
        {
            let _off = store.disable_aggressive_caching().await.unwrap();
            assert_eq!(executor.aggressive_caching(), None);
        }
        assert_eq!(executor.aggressive_caching(), Some(options));
        drop(guard);
        assert_eq!(executor.aggressive_caching(), None);
    }

    #[tokio::test]
    async fn scopes_apply_to_their_future_only() {
        let store = store();
        let executor = store.request_executor(None).unwrap();
        let seen = store
            .aggressively_cache_for(Duration::from_secs(7))
            .mode(AggressiveCacheMode::DoNotTrackChanges)
            .run(async {
                let inner = store
                    .disable_aggressive_caching()
                    .run(async { Ok(executor.aggressive_caching()) })
                    .await?;
                assert_eq!(inner, None);
                Ok(executor.aggressive_caching())
            })
            .await
            .unwrap();
        assert_eq!(seen.map(|o| o.duration), Some(Duration::from_secs(7)));
        assert_eq!(executor.aggressive_caching(), None);
        let other = store.request_executor(Some("other")).unwrap();
        let unaffected = store
            .aggressively_cache_for(Duration::from_secs(7))
            .mode(AggressiveCacheMode::DoNotTrackChanges)
            .run(async { Ok(other.aggressive_caching()) })
            .await
            .unwrap();
        assert_eq!(unaffected, None);
    }
}
