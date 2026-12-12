//! The blocking [`AggressiveCacheScope`].

use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::AggressiveCacheScope as AsyncAggressiveCacheScope;
use crate::documents::AggressiveCachingGuard;
use crate::exceptions::Result;
use crate::http::{AggressiveCacheMode, AggressiveCacheOptions};

/// The blocking form of [`crate::documents::AggressiveCacheScope`]: from
/// [`DocumentStore::aggressively_cache_for`](super::DocumentStore::aggressively_cache_for).
/// Finish it with [`wait`](Self::wait) for a guard that keeps the setting on the request
/// executor until it is dropped.
///
/// The async API's task-local form (`run(future)`) has no blocking twin: its scope only
/// covers one future.
#[derive(Debug)]
#[must_use = "aggressive caching is set only when the scope is waited for"]
pub struct AggressiveCacheScope<'a> {
    inner: AsyncAggressiveCacheScope,
    runtime: &'a Runtime,
}

impl<'a> AggressiveCacheScope<'a> {
    pub(crate) fn new(inner: AsyncAggressiveCacheScope, runtime: &'a Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncAggressiveCacheScope {
        fn mode(mode: AggressiveCacheMode);
        fn for_database(database: impl Into<String>);
    });

    /// Same as [`options`](AsyncAggressiveCacheScope::options) in the async API.
    pub fn options(&self) -> Option<AggressiveCacheOptions> {
        self.inner.options()
    }

    /// Sets the options on the database's request executor (listening to the Changes API
    /// first in [`AggressiveCacheMode::TrackChanges`] mode) and returns the guard that
    /// restores the previous ones when dropped. Awaiting the async scope does the same.
    pub fn wait(self) -> Result<AggressiveCachingGuard> {
        self.runtime.block_on(self.inner)
    }
}
