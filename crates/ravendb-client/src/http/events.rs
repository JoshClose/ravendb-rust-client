//! The request executor's events (C#'s `OnBeforeRequest`, `OnSucceedRequest`,
//! `OnFailedRequest`, `OnTopologyUpdated` and `ClientConfigurationChanged`), with the event
//! arguments C# defines in `Raven.Client/Documents/Session/Events.cs`
//! (`BeforeRequestEventArgs`, `SucceedRequestEventArgs`, `FailedRequestEventArgs`,
//! `TopologyUpdatedEventArgs`).
//!
//! C# events become closures registered on the executor. Registering returns an
//! [`EventHandle`]; [`EventHandle::unregister`] is C#'s `-=`. Dropping the handle keeps the
//! closure registered, as a C# subscription stays until removed.

use crate::documents::operations::configuration::ClientConfiguration;
use crate::exceptions::Error;
use crate::http::{RavenRequest, RavenResponse, Topology};
use http::StatusCode;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, Weak};

/// A list of registered closures of type `F` (a `dyn Fn(…)` type), invoked in registration
/// order. Shared as an `Arc` so an [`EventHandle`] can remove its closure later.
pub(crate) struct Event<F: ?Sized> {
    next_id: AtomicU64,
    handlers: RwLock<Vec<(u64, Arc<F>)>>,
}

impl<F: ?Sized> Default for Event<F> {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            handlers: RwLock::new(Vec::new()),
        }
    }
}

impl<F: ?Sized> fmt::Debug for Event<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Event")
            .field("handlers", &self.read().len())
            .finish()
    }
}

impl<F: ?Sized + Send + Sync + 'static> Event<F> {
    /// Registers `handler` (C#'s `+=`).
    pub(crate) fn add(self: &Arc<Self>, handler: Arc<F>) -> EventHandle {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.handlers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((id, handler));
        let event: Weak<Self> = Arc::downgrade(self);
        EventHandle {
            unregister: Some(Box::new(move || {
                if let Some(event) = event.upgrade() {
                    event.remove(id);
                }
            })),
        }
    }

    fn remove(&self, id: u64) {
        self.handlers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|(handler_id, _)| *handler_id != id);
    }

    /// A snapshot of the handlers, so none is called while the list is locked.
    pub(crate) fn handlers(&self) -> Vec<Arc<F>> {
        let handlers = self.read();
        if handlers.is_empty() {
            return Vec::new();
        }
        handlers.iter().map(|(_, h)| h.clone()).collect()
    }

    /// Whether any handler is registered.
    pub(crate) fn is_empty(&self) -> bool {
        self.read().is_empty()
    }
}

impl<F: ?Sized> Event<F> {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<(u64, Arc<F>)>> {
        self.handlers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Returned when a closure is registered for an event; [`unregister`](Self::unregister)
/// removes it again (C#'s `-=`). Dropping the handle leaves the closure registered.
pub struct EventHandle {
    unregister: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl EventHandle {
    /// Removes the closure from the event.
    pub fn unregister(mut self) {
        if let Some(unregister) = self.unregister.take() {
            unregister();
        }
    }
}

impl fmt::Debug for EventHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EventHandle { .. }")
    }
}

/// Port of `BeforeRequestEventArgs`: a request is about to be sent. The handler may change the
/// request, as C# handlers may change the `HttpRequestMessage`.
#[derive(Debug)]
#[non_exhaustive]
pub struct BeforeRequestEventArgs<'a> {
    /// The executor's database (`None` for the cluster executor).
    pub database: Option<&'a str>,
    /// The command's URL (the HTTP cache key, without the `raft-request-id` and `nodeTag`
    /// parameters the executor adds).
    pub url: &'a str,
    /// The request about to be sent.
    pub request: &'a mut RavenRequest,
    /// Which attempt this is for the command, starting at 1.
    pub attempt_number: u32,
}

/// Port of `SucceedRequestEventArgs`: a request got a successful (or `304 Not Modified`)
/// response.
#[derive(Debug)]
#[non_exhaustive]
pub struct SucceedRequestEventArgs<'a> {
    /// The executor's database (`None` for the cluster executor).
    pub database: Option<&'a str>,
    /// The command's URL.
    pub url: &'a str,
    /// The response; its body is read by the command afterwards.
    pub response: &'a RavenResponse,
    /// Which attempt this was for the command, starting at 1.
    pub attempt_number: u32,
}

/// Port of `FailedRequestEventArgs`: a request to a node failed and the executor is failing
/// over to another node.
#[derive(Debug)]
#[non_exhaustive]
pub struct FailedRequestEventArgs<'a> {
    /// The executor's database (`None` for the cluster executor).
    pub database: Option<&'a str>,
    /// The command's URL on the node that failed.
    pub url: &'a str,
    /// Why the node failed: the transport error, or the error the server sent.
    pub error: &'a Error,
    /// The status of the response, when the node answered (for example 503).
    pub status: Option<StatusCode>,
}

/// Port of `TopologyUpdatedEventArgs`: the executor fetched a topology.
#[derive(Debug)]
#[non_exhaustive]
pub struct TopologyUpdatedEventArgs<'a> {
    /// The topology the server returned.
    pub topology: &'a Topology,
    /// Why it was fetched, such as `first-topology-update` or `refresh-topology-header`.
    pub reason: Option<&'a str>,
}

/// The arguments of C#'s `ClientConfigurationChanged` event: the server's client
/// configuration changed and the executor applied it.
#[derive(Debug)]
#[non_exhaustive]
pub struct ClientConfigurationChangedEventArgs<'a> {
    /// The etag (Raft index) of the configuration.
    pub raft_command_index: i64,
    /// The configuration, `None` when the server has none.
    pub configuration: Option<&'a ClientConfiguration>,
}

pub(crate) type BeforeRequestHandler = dyn Fn(&mut BeforeRequestEventArgs<'_>) + Send + Sync;
pub(crate) type SucceedRequestHandler = dyn Fn(&SucceedRequestEventArgs<'_>) + Send + Sync;
pub(crate) type FailedRequestHandler = dyn Fn(&FailedRequestEventArgs<'_>) + Send + Sync;
pub(crate) type TopologyUpdatedHandler = dyn Fn(&TopologyUpdatedEventArgs<'_>) + Send + Sync;
pub(crate) type ClientConfigurationChangedHandler =
    dyn Fn(&ClientConfigurationChangedEventArgs<'_>) + Send + Sync;

/// The events of one request executor.
#[derive(Debug, Default)]
pub(crate) struct ExecutorEvents {
    pub(crate) before_request: Arc<Event<BeforeRequestHandler>>,
    pub(crate) succeed_request: Arc<Event<SucceedRequestHandler>>,
    pub(crate) failed_request: Arc<Event<FailedRequestHandler>>,
    pub(crate) topology_updated: Arc<Event<TopologyUpdatedHandler>>,
    pub(crate) client_configuration_changed: Arc<Event<ClientConfigurationChangedHandler>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestHandler = dyn Fn(&u32) + Send + Sync;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn handlers_run_until_unregistered() {
        let event: Arc<Event<TestHandler>> = Arc::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let handle = event.add(Arc::new(move |n: &u32| {
            counter.fetch_add(*n as usize, Ordering::Relaxed);
        }));
        let _kept = event.add(Arc::new(|_: &u32| {}));
        for h in event.handlers() {
            h(&2);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        handle.unregister();
        assert_eq!(event.handlers().len(), 1);
        for h in event.handlers() {
            h(&2);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(!event.is_empty());
    }

    #[test]
    fn unregistering_after_the_event_is_gone_is_harmless() {
        let event: Arc<Event<TestHandler>> = Arc::default();
        let handle = event.add(Arc::new(|_: &u32| {}));
        drop(event);
        handle.unregister();
    }
}
