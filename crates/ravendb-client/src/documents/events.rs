//! Store events as closures (porting guide: C#'s `event EventHandler<T>` members become
//! closures registered on the store; registration returns a handle that unregisters).

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

type Handler<A> = Arc<dyn Fn(&A) + Send + Sync>;
type Handlers<A> = Mutex<Vec<(u64, Handler<A>)>>;

/// The handlers registered for one event.
pub(crate) struct Event<A: ?Sized> {
    handlers: Arc<Handlers<A>>,
    next_id: AtomicU64,
}

impl<A: ?Sized + 'static> Event<A> {
    pub(crate) fn new() -> Self {
        Self {
            handlers: Arc::new(Mutex::new(Vec::new())),
            next_id: AtomicU64::new(0),
        }
    }

    /// Adds a handler (C#'s `+=`).
    pub(crate) fn add(&self, handler: impl Fn(&A) + Send + Sync + 'static) -> EventRegistration {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        lock(&self.handlers).push((id, Arc::new(handler)));
        let handlers: Weak<Handlers<A>> = Arc::downgrade(&self.handlers);
        EventRegistration {
            unregister: Some(Box::new(move || {
                if let Some(handlers) = handlers.upgrade() {
                    lock(&handlers).retain(|(other, _)| *other != id);
                }
            })),
        }
    }

    /// Calls every handler in registration order. Handlers run outside the lock, so they may
    /// register or unregister handlers.
    pub(crate) fn invoke(&self, args: &A) {
        let handlers: Vec<Handler<A>> = lock(&self.handlers)
            .iter()
            .map(|(_, handler)| handler.clone())
            .collect();
        for handler in handlers {
            handler(args);
        }
    }
}

impl<A: ?Sized> fmt::Debug for Event<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.handlers.lock().map(|h| h.len()).unwrap_or_default();
        f.debug_struct("Event").field("handlers", &count).finish()
    }
}

/// A registered event handler. Dropping it keeps the handler registered, like a C# event
/// subscription; call [`unregister`](Self::unregister) to remove it (C#'s `-=`).
#[must_use = "dropping the registration keeps the handler; keep it to unregister later"]
pub struct EventRegistration {
    unregister: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl EventRegistration {
    /// A registration that runs `unregister` when [`unregister`](Self::unregister) is called.
    pub(crate) fn new(unregister: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            unregister: Some(Box::new(unregister)),
        }
    }

    /// Removes the handler.
    pub fn unregister(mut self) {
        if let Some(unregister) = self.unregister.take() {
            unregister();
        }
    }
}

impl fmt::Debug for EventRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventRegistration").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn handlers_run_until_unregistered() {
        let event: Event<str> = Event::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let registration = event.add(move |text: &str| {
            assert_eq!(text, "x");
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let _kept = event.add(|_| {});
        event.invoke("x");
        event.invoke("x");
        registration.unregister();
        event.invoke("x");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(format!("{event:?}").contains("handlers: 1"));
    }
}
