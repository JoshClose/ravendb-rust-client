//! Port of `Raven.Client/Documents/Identity/AsyncHiLoIdGenerator.cs`.

use super::{StoreRef, lock};
use crate::DocumentStore;
use crate::documents::commands::next_hilo::LastRangeAt;
use crate::documents::commands::{HiLoReturnCommand, NextHiLoCommand};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use std::fmt;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// Generates HiLo ids for one tag (an id prefix such as `users`) of one database (C#'s
/// `AsyncHiLoIdGenerator`): `users/1-A`, `users/2-A`, …
///
/// It reserves a range of numbers from the server and hands them out locally; only when the
/// range is used up does it ask for the next one. Concurrent callers share that request.
/// Clones share the range.
///
/// Usually the store's [`MultiDatabaseHiLoIdGenerator`](super::MultiDatabaseHiLoIdGenerator)
/// creates these as needed.
#[derive(Clone)]
pub struct HiLoIdGenerator {
    inner: Arc<Inner>,
}

struct Inner {
    store: StoreRef,
    tag: String,
    database: Option<String>,
    identity_parts_separator: char,
    state: Mutex<State>,
}

struct State {
    prefix: String,
    last_batch_size: i64,
    last_range_at: LastRangeAt,
    range: Arc<RangeValue>,
    next_range: RangeFetch,
}

/// Port of `RangeValue`: `current` is the last number handed out.
struct RangeValue {
    max: i64,
    current: AtomicI64,
    server_tag: Option<String>,
}

impl RangeValue {
    fn new(min: i64, max: i64, server_tag: Option<String>) -> Self {
        Self {
            max,
            current: AtomicI64::new(min - 1),
            server_tag,
        }
    }
}

/// The request for the next range, shared by every caller waiting for it (C#'s
/// `Lazy<Task> _nextRangeTask`). Only its creator reports its error.
type RangeFetch = Shared<BoxFuture<'static, std::result::Result<(), FetchFailure>>>;

#[derive(Clone)]
struct FetchFailure(Arc<Mutex<Option<Error>>>);

impl FetchFailure {
    fn new(error: Error) -> Self {
        Self(Arc::new(Mutex::new(Some(error))))
    }

    fn take(&self) -> Error {
        lock(&self.0)
            .take()
            .unwrap_or_else(|| Error::invalid_operation("Could not get the next HiLo range"))
    }
}

/// A number from a HiLo range and the tag of the node that reserved it (C#'s `NextId`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NextId {
    /// The number.
    pub id: i64,
    /// The tag of the node that reserved the range.
    pub server_tag: Option<String>,
}

impl HiLoIdGenerator {
    /// Port of `AsyncHiLoIdGenerator(tag, store, dbName, identityPartsSeparator)`: a
    /// generator for `tag` in `database` (the store's database when `None`).
    pub fn new(
        tag: impl Into<String>,
        store: &DocumentStore,
        database: Option<&str>,
        identity_parts_separator: char,
    ) -> Self {
        Self::with_store(
            tag.into(),
            StoreRef::Strong(store.clone()),
            database.map(str::to_owned),
            identity_parts_separator,
        )
    }

    pub(super) fn with_store(
        tag: String,
        store: StoreRef,
        database: Option<String>,
        identity_parts_separator: char,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                tag,
                database,
                identity_parts_separator,
                state: Mutex::new(State {
                    prefix: String::new(),
                    last_batch_size: 0,
                    // C# starts from DateTime.MinValue.
                    last_range_at: LastRangeAt::min_value(),
                    range: Arc::new(RangeValue::new(1, 0, None)),
                    next_range: async { Ok(()) }.boxed().shared(),
                }),
            }),
        }
    }

    /// The tag ids are generated for.
    pub fn tag(&self) -> &str {
        &self.inner.tag
    }

    /// Port of `GenerateDocumentIdAsync`: the next id, `{prefix}{number}-{server tag}`
    /// (`users/1-A`). (C# takes the entity, which it doesn't use.)
    pub async fn generate_document_id(&self) -> Result<String> {
        let next = self.next_id().await?;
        // Port of GetDocumentIdFromId.
        let prefix = lock(&self.inner.state).prefix.clone();
        Ok(format!(
            "{prefix}{}-{}",
            next.id,
            next.server_tag.as_deref().unwrap_or_default()
        ))
    }

    /// Port of `GetNextIdAsync`: the next number, reserving a new range when the current one
    /// is used up.
    pub async fn next_id(&self) -> Result<NextId> {
        loop {
            let (current, range) = {
                let state = lock(&self.inner.state);
                (state.next_range.clone(), state.range.clone())
            };

            // The local range is not exhausted yet.
            let id = range.current.fetch_add(1, Ordering::SeqCst) + 1;
            if id <= range.max {
                return Ok(NextId {
                    id,
                    server_tag: range.server_tag.clone(),
                });
            }

            // Wait for the request already under way; a failed one gets replaced below.
            let finished = current.clone().await.is_ok();
            if finished && !Arc::ptr_eq(&range, &lock(&self.inner.state).range) {
                continue;
            }

            // The local range is exhausted: get a new one, unless another caller got there
            // first (C#'s Interlocked.CompareExchange on the task).
            let next = Inner::fetch_next_range(Arc::downgrade(&self.inner))
                .boxed()
                .shared();
            let other = {
                let mut state = lock(&self.inner.state);
                if state.next_range.ptr_eq(&current) {
                    state.next_range = next.clone();
                    None
                } else {
                    Some(state.next_range.clone())
                }
            };
            match other {
                None => {
                    if let Err(failure) = next.await {
                        return Err(failure.take());
                    }
                }
                // Wait for the other caller's request; if it fails, try again.
                Some(other) => {
                    let _ = other.await;
                }
            }
        }
    }

    /// Port of `ReturnUnusedRangeAsync`: tells the server which numbers of the current range
    /// were not used, so they can be reserved again.
    pub async fn return_unused_range(&self) -> Result<()> {
        let (last, end) = {
            let state = lock(&self.inner.state);
            (state.range.current.load(Ordering::SeqCst), state.range.max)
        };
        let mut command = HiLoReturnCommand::new(self.inner.tag.clone(), last, end)?;
        let store = self.inner.store.get()?;
        let executor = store.request_executor(self.inner.database.as_deref())?;
        executor.execute(&mut command, None).await?;
        Ok(())
    }
}

impl Inner {
    /// Port of `GetNextRangeAsync`. Holds the generator weakly so a request nobody waits for
    /// doesn't keep it alive.
    async fn fetch_next_range(inner: Weak<Inner>) -> std::result::Result<(), FetchFailure> {
        let Some(inner) = inner.upgrade() else {
            return Ok(());
        };
        inner.next_range().await.map_err(FetchFailure::new)
    }

    async fn next_range(&self) -> Result<()> {
        let mut command = {
            let state = lock(&self.state);
            NextHiLoCommand::with_last_range_at(
                self.tag.clone(),
                state.last_batch_size,
                state.last_range_at.clone(),
                self.identity_parts_separator,
                state.range.max,
            )
        };
        let store = self.store.get()?;
        let executor = store.request_executor(self.database.as_deref())?;
        executor.execute(&mut command, None).await?;
        let result = command.into_result();

        let mut state = lock(&self.state);
        state.prefix = result.prefix.unwrap_or_default();
        state.last_range_at = LastRangeAt::Utc(result.last_range_at);
        state.last_batch_size = result.last_size;
        state.range = Arc::new(RangeValue::new(result.low, result.high, result.server_tag));
        Ok(())
    }
}

impl fmt::Debug for HiLoIdGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HiLoIdGenerator")
            .field("tag", &self.inner.tag)
            .field("database", &self.inner.database)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn futures_are_send() {
        fn assert_send<T: Send>(_: T) {}
        let store = DocumentStore::builder()
            .urls(["http://localhost:1"])
            .database("db")
            .initialize()
            .unwrap();
        let generator = HiLoIdGenerator::new("users", &store, None, '/');
        assert_send(generator.next_id());
        assert_send(generator.generate_document_id());
        assert_send(generator.return_unused_range());
        assert_eq!(generator.tag(), "users");
    }
}
