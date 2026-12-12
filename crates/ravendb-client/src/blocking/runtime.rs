//! The runtime behind the blocking facade (ADR-0013): one multi-thread Tokio runtime per
//! [`DocumentStore`](super::DocumentStore), shared by every object made from the store.
//!
//! A blocking call is [`tokio::runtime::Runtime::block_on`] on the caller's thread, so the
//! async API's futures, which borrow the session, run unchanged; the runtime's worker threads
//! keep driving I/O, timers and the background tasks (connections, the Changes API,
//! subscription workers, bulk inserts) between calls.

use crate::exceptions::{Error, Result};
use std::fmt;
use std::future::IntoFuture;
use std::sync::Arc;
use std::time::Duration;

/// The worker threads of each store's runtime. The caller's thread runs the request itself
/// (`block_on` polls it there); the workers run the background tasks.
const WORKER_THREADS: usize = 2;

/// How long dropping the last facade object waits for the runtime's tasks to stop.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// The panic message of a blocking call made from inside a Tokio runtime.
pub(crate) const IN_RUNTIME_MESSAGE: &str = "ravendb_client::blocking was called from inside a \
    Tokio runtime. The blocking API runs its own runtime and must not block a thread that \
    belongs to another one (an async function, a task, `spawn_blocking` or a `Handle::enter` \
    scope): in async code, use the async API (`ravendb_client::DocumentStore`) and `.await` \
    it, or call the blocking API from a thread outside the runtime.";

/// Panics with [`IN_RUNTIME_MESSAGE`] if the current thread has a Tokio runtime context.
///
/// Tokio's own check (in `block_on`) allows `spawn_blocking` threads; Tokio has no public
/// way to ask for it, so the facade refuses every thread with a runtime context (ADR-0013).
#[track_caller]
pub(crate) fn assert_outside_runtime() {
    if tokio::runtime::Handle::try_current().is_ok() {
        panic!("{IN_RUNTIME_MESSAGE}");
    }
}

/// Whether the current thread has a Tokio runtime context.
pub(crate) fn inside_runtime() -> bool {
    tokio::runtime::Handle::try_current().is_ok()
}

/// A store's runtime and its async store, shared (cheaply cloned) by every facade object made
/// from the store.
///
/// When the last clone is dropped, the store is closed (outside a runtime) and the runtime is
/// shut down.
#[derive(Clone)]
pub(crate) struct Runtime {
    shared: Arc<Shared>,
}

struct Shared {
    store: crate::DocumentStore,
    tokio: Option<tokio::runtime::Runtime>,
}

impl Runtime {
    /// Starts a runtime for `store`.
    pub(crate) fn new(store: crate::DocumentStore) -> Result<Self> {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("ravendb-blocking")
            .enable_all()
            .build()
            .map_err(|e| {
                Error::invalid_operation(format!(
                    "Could not start the runtime of the blocking API: {e}"
                ))
            })?;
        Ok(Self {
            shared: Arc::new(Shared {
                store,
                tokio: Some(tokio),
            }),
        })
    }

    /// The async store.
    pub(crate) fn store(&self) -> &crate::DocumentStore {
        &self.shared.store
    }

    fn tokio(&self) -> &tokio::runtime::Runtime {
        self.shared
            .tokio
            .as_ref()
            .expect("the runtime is only taken when it is dropped")
    }

    /// The runtime's handle.
    #[cfg(test)]
    pub(crate) fn handle(&self) -> &tokio::runtime::Handle {
        self.tokio().handle()
    }

    /// Runs `future` to completion on the caller's thread, with the runtime's context.
    ///
    /// Panics inside a Tokio runtime (see [`assert_outside_runtime`]).
    #[track_caller]
    pub(crate) fn block_on<F: IntoFuture>(&self, future: F) -> F::Output {
        assert_outside_runtime();
        self.tokio().block_on(future.into_future())
    }

    /// Enters the runtime's context, for synchronous calls of the async API that spawn
    /// tasks (`changes().for_document`, `SubscriptionWorker::run`, `bulk_insert`).
    pub(crate) fn enter(&self) -> tokio::runtime::EnterGuard<'_> {
        self.tokio().enter()
    }

    /// Runs `f` inside the runtime's context.
    pub(crate) fn entered<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.enter();
        f()
    }
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("store", &self.shared.store.identifier())
            .finish_non_exhaustive()
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let Some(tokio) = self.tokio.take() else {
            return;
        };
        if inside_runtime() {
            // Can't block here (dropped from async code, or from one of the runtime's own
            // tasks): the store's background work just stops.
            tokio.shutdown_background();
            return;
        }
        if !self.store.is_closed() {
            // Port of `Dispose` for the last handle: return the HiLo ranges, close the
            // Changes API and the subscription workers.
            tokio.block_on(self.store.close());
        }
        tokio.shutdown_timeout(SHUTDOWN_TIMEOUT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> Runtime {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store");
        Runtime::new(store).expect("runtime")
    }

    #[test]
    fn blocks_on_futures_from_a_plain_thread() {
        let runtime = runtime();
        assert_eq!(runtime.block_on(async { 42 }), 42);
        // Borrowed (non-'static) futures work: block_on polls them on this thread.
        let mut value = 1;
        runtime.block_on(async {
            value += 1;
        });
        assert_eq!(value, 2);
    }

    #[test]
    fn background_tasks_run_between_calls() {
        let runtime = runtime();
        let (sender, receiver) = std::sync::mpsc::channel();
        runtime.handle().spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = sender.send(7);
        });
        // Nothing blocks on the runtime here: its workers run the task.
        assert_eq!(receiver.recv_timeout(Duration::from_secs(10)), Ok(7));
    }

    #[test]
    fn works_from_threads_the_facade_starts() {
        let runtime = runtime();
        let other = runtime.clone();
        let value = std::thread::spawn(move || other.block_on(async { 5 }))
            .join()
            .expect("thread");
        assert_eq!(value, 5);
        assert_eq!(runtime.block_on(async { 6 }), 6);
    }

    #[tokio::test]
    #[should_panic(expected = "ravendb_client::blocking was called from inside a Tokio runtime")]
    async fn panics_inside_a_current_thread_runtime() {
        let runtime = runtime();
        runtime.block_on(async {});
    }

    #[tokio::test(flavor = "multi_thread")]
    #[should_panic(expected = "ravendb_client::blocking was called from inside a Tokio runtime")]
    async fn panics_inside_a_multi_thread_runtime() {
        let runtime = runtime();
        runtime.block_on(async {});
    }

    #[test]
    fn panics_inside_spawn_blocking_and_enter_scopes() {
        let outer = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .expect("runtime");
        let runtime = runtime();
        let inner = runtime.clone();
        let result = outer.block_on(async move {
            tokio::task::spawn_blocking(move || {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    inner.block_on(async {});
                }))
            })
            .await
            .expect("task")
        });
        let message = result.expect_err("panics");
        let message = message
            .downcast_ref::<String>()
            .map(String::as_str)
            .unwrap_or_default();
        assert!(message.starts_with("ravendb_client::blocking"), "{message}");

        let _entered = outer.enter();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            runtime.block_on(async {});
        }));
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn dropping_the_last_handle_inside_a_runtime_does_not_block_or_panic() {
        let runtime = std::thread::spawn(runtime).join().expect("thread");
        drop(runtime);
    }

    #[test]
    fn dropping_the_last_handle_closes_the_store() {
        let runtime = runtime();
        let store = runtime.store().clone();
        drop(runtime);
        assert!(store.is_closed());
    }
}
