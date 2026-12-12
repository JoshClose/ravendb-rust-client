//! Counters in the blocking session: [`SessionDocumentCounters`].

use super::DocumentSession;
use crate::blocking::runtime::Runtime;
use crate::documents::session::{Doc, SessionDocumentCounters as AsyncSessionDocumentCounters};
use crate::exceptions::Result;
use std::collections::HashMap;
use std::fmt;

/// The blocking form of [`crate::documents::session::SessionDocumentCounters`]: the counters
/// of one document, from [`DocumentSession::counters_for`]. Increments and deletes are sent
/// with `save_changes`; reads run right away (or come from the session's cache).
///
/// ```no_run
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// session.counters_for("users/1").increment("likes", 1)?;
/// session.save_changes()?;
///
/// let likes = session.counters_for("users/1").get("likes")?;
/// # Ok(()) }
/// ```
pub struct SessionDocumentCounters<'s> {
    inner: AsyncSessionDocumentCounters<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for SessionDocumentCounters<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl SessionDocumentCounters<'_> {
    /// Same as [`document_id`](AsyncSessionDocumentCounters::document_id) in the async API.
    pub fn document_id(&self) -> Option<&str> {
        self.inner.document_id()
    }

    /// Same as [`increment`](AsyncSessionDocumentCounters::increment) in the async API.
    pub fn increment(&mut self, counter: &str, delta: i64) -> Result<()> {
        self.inner.increment(counter, delta)
    }

    /// Same as [`delete`](AsyncSessionDocumentCounters::delete) in the async API.
    pub fn delete(&mut self, counter: &str) -> Result<()> {
        self.inner.delete(counter)
    }

    /// Same as [`get`](AsyncSessionDocumentCounters::get) in the async API.
    pub fn get(&mut self, counter: &str) -> Result<Option<i64>> {
        self.runtime.block_on(self.inner.get(counter))
    }

    /// Same as [`get_many`](AsyncSessionDocumentCounters::get_many) in the async API.
    pub fn get_many<I, S>(&mut self, counters: I) -> Result<HashMap<String, Option<i64>>>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.runtime.block_on(self.inner.get_many(counters))
    }

    /// Same as [`get_all`](AsyncSessionDocumentCounters::get_all) in the async API.
    pub fn get_all(&mut self) -> Result<HashMap<String, Option<i64>>> {
        self.runtime.block_on(self.inner.get_all())
    }
}

/// Counters.
impl DocumentSession {
    /// Same as [`counters_for`](crate::DocumentSession::counters_for) in the async API.
    pub fn counters_for(&mut self, document_id: impl Into<String>) -> SessionDocumentCounters<'_> {
        let (inner, runtime) = self.advanced.parts();
        SessionDocumentCounters {
            inner: inner.counters_for(document_id),
            runtime,
        }
    }

    /// Same as [`counters_for_entity`](crate::DocumentSession::counters_for_entity) in the
    /// async API.
    pub fn counters_for_entity<T>(&mut self, doc: &Doc<T>) -> SessionDocumentCounters<'_> {
        let (inner, runtime) = self.advanced.parts();
        SessionDocumentCounters {
            inner: inner.counters_for_entity(doc),
            runtime,
        }
    }
}
