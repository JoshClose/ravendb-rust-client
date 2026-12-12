//! Port of `Raven.Client/Documents/Session/Operations/Lazy`: operations the session defers
//! until [`execute_all_pending_lazy_operations`](crate::documents::session::EagerSessionOperations::execute_all_pending_lazy_operations)
//! sends them together in one multi-get request.
//!
//! # The hook for other lazy operations
//!
//! A lazy operation implements [`LazyOperation`] (C#'s `ILazyOperation`): it builds its
//! [`GetRequest`] from the session's state and applies its [`GetResponse`] to the session. C#
//! reads each operation's untyped `Result` (and `QueryResult`, for lazy counts) after the
//! multi-get; here an operation writes its typed result into the [`LazySlot`] the matching
//! [`Lazy`](crate::documents::session::Lazy) reads, so no `object` cast or `QueryResult`
//! accessor is needed. Register one with
//! [`AdvancedSessionOperations::add_lazy_operation`]. Lazy queries plug in the same way:
//! `LazyQueryOperation` sets the query results, the facet or suggestion results, or (for lazy
//! counts) the total.

mod lazy_conditional_load_operation;
mod lazy_load_operation;
mod lazy_query_operation;
mod lazy_starts_with_operation;

pub(crate) use lazy_conditional_load_operation::LazyConditionalLoadOperation;
pub(crate) use lazy_load_operation::LazyLoadOperation;
pub(crate) use lazy_query_operation::LazyQueryOperation;
pub(crate) use lazy_starts_with_operation::LazyStartsWithOperation;

use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::Lazy;
use crate::exceptions::{Error, Result};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// Port of `ILazyOperation`.
pub(crate) trait LazyOperation: Send + Sync {
    /// Port of `CreateRequest`: the request to send, or `None` when the session can answer
    /// without the server (the operation then sets its result itself, and is dropped from the
    /// multi-get, as C# removes it from `PendingLazyOperations`).
    fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>>;

    /// Port of `HandleResponse`: applies the response to the session and sets the result.
    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()>;

    /// Port of `RequiresRetry`: the multi-get must be sent again (after 100 ms).
    fn requires_retry(&self) -> bool {
        false
    }
}

/// The result of a lazy operation, shared by the operation (which sets it) and the
/// [`Lazy`] (which takes it).
pub(crate) struct LazySlot<T> {
    state: Mutex<SlotState<T>>,
}

struct SlotState<T> {
    value: Option<Result<T>>,
    on_eval: Option<OnEval<T>>,
}

/// C#'s `onEval` callback.
pub(crate) type OnEval<T> = Box<dyn FnOnce(&T) + Send>;

/// The result of a lazy load of several ids: each id with its entity.
pub(crate) type DocMap<T> =
    std::collections::HashMap<String, Option<crate::documents::session::Doc<T>>>;

impl<T> LazySlot<T> {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SlotState {
                value: None,
                on_eval: None,
            }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SlotState<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the result (the operation's `Result = …`).
    pub(crate) fn set(&self, value: T) {
        self.lock().value = Some(Ok(value));
    }

    /// Sets the result or the failure a later `value()` reports (C# throws from the
    /// `Lazy`'s factory, as lazy counts do on overflow).
    pub(crate) fn set_result(&self, value: Result<T>) {
        self.lock().value = Some(value);
    }

    /// Whether a result (or a failure) is set.
    pub(crate) fn is_set(&self) -> bool {
        self.lock().value.is_some()
    }

    /// Takes the result, if set.
    pub(crate) fn take(&self) -> Option<Result<T>> {
        self.lock().value.take()
    }

    /// Registers the callback C# passes as `onEval`.
    pub(crate) fn set_on_eval(&self, on_eval: OnEval<T>) {
        self.lock().on_eval = Some(on_eval);
    }
}

/// What the session needs from a slot without knowing its type.
pub(crate) trait PendingSlot: Send + Sync {
    /// The multi-get failed: a later `value()` reports it.
    fn fail(&self, error: &Error);
    /// Port of `OnEvaluateLazy`: runs the `onEval` callback with the result.
    fn evaluate(&self);
}

impl<T: Send> PendingSlot for LazySlot<T> {
    fn fail(&self, error: &Error) {
        let mut state = self.lock();
        if state.value.is_none() {
            state.value = Some(Err(Error::invalid_operation(format!(
                "Could not perform add lazy operation: {error}"
            ))));
        }
    }

    fn evaluate(&self) {
        let (value, on_eval) = {
            let mut state = self.lock();
            let Some(on_eval) = state.on_eval.take() else {
                return;
            };
            (state.value.take(), on_eval)
        };
        // The callback runs without the lock held.
        if let Some(Ok(value)) = &value {
            on_eval(value);
        }
        let mut state = self.lock();
        if state.value.is_none() {
            state.value = value;
        }
    }
}

/// A lazy operation waiting for the next multi-get, with the slot its result goes to.
pub(crate) struct PendingLazyOperation {
    pub(crate) operation: Box<dyn LazyOperation>,
    pub(crate) slot: Arc<dyn PendingSlot>,
}

impl fmt::Debug for PendingLazyOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingLazyOperation")
            .finish_non_exhaustive()
    }
}

pub(crate) const NOT_EXECUTED: &str = "The lazy operation was not executed: it belongs to another session, or the session was cleared before it ran.";

impl AdvancedSessionOperations {
    /// Port of `AddLazyOperation<T>`: queues `operation` for the next multi-get and returns
    /// the [`Lazy`] that reads its result from `slot`.
    pub(crate) fn add_lazy_operation<T: Send + 'static>(
        &mut self,
        operation: Box<dyn LazyOperation>,
        slot: Arc<LazySlot<T>>,
    ) -> Lazy<T> {
        let pending: Arc<dyn PendingSlot> = slot.clone();
        self.pending_lazy_operations.push(PendingLazyOperation {
            operation,
            slot: pending,
        });
        Lazy::pending(slot, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn slots_hold_results_and_run_callbacks_once() {
        let slot = LazySlot::<i32>::new();
        assert!(!slot.is_set());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        slot.set_on_eval(Box::new(move |value| {
            assert_eq!(*value, 7);
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        slot.set(7);
        slot.evaluate();
        slot.evaluate();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        slot.fail(&Error::invalid_operation("ignored once a value is set"));
        assert_eq!(slot.take().unwrap().unwrap(), 7);
        assert!(slot.take().is_none());

        let failed = LazySlot::<i32>::new();
        failed.fail(&Error::invalid_operation("boom"));
        let error = failed.take().unwrap().unwrap_err();
        assert!(error.to_string().contains("boom"), "{error}");
    }
}
