//! Port of `AbstractDatabaseConnectionState.cs`, `DatabaseConnectionState.cs` and
//! `IChangesConnectionState.cs`: what the Changes API keeps per subscribed key (a document,
//! a collection, all indexes, …).
//!
//! C# keeps one state object per key with typed events and a reference count; the observables
//! register handlers on it. Here the states live in the changes' shared map (under its mutex),
//! each with its subscribers (one per [`ChangesSubscription`](super::ChangesSubscription)),
//! and the status of the latest `watch-…` command in a `watch` channel, which is what
//! `EnsureSubscribedNow` waits on.

use super::observable::Notification;
use crate::exceptions::Error;
use std::sync::Arc;
use tokio::sync::watch;

/// The commands that subscribe a key and unsubscribe it, with their parameters.
#[derive(Debug, Clone)]
pub(super) struct WatchCommand {
    pub(super) watch: &'static str,
    pub(super) unwatch: &'static str,
    /// `Param`.
    pub(super) value: Option<String>,
    /// `Params`, for commands with two arguments.
    pub(super) values: Option<Vec<String>>,
}

impl WatchCommand {
    pub(super) fn new(watch: &'static str, unwatch: &'static str, value: Option<String>) -> Self {
        Self {
            watch,
            unwatch,
            value,
            values: None,
        }
    }

    pub(super) fn with_values(
        watch: &'static str,
        unwatch: &'static str,
        values: Vec<String>,
    ) -> Self {
        Self {
            watch,
            unwatch,
            value: None,
            values: Some(values),
        }
    }
}

/// The outcome of the latest `watch-…` command (C#'s `_connected` task, or `_firstSet` before
/// the first one).
#[derive(Debug, Clone)]
pub(super) enum SubscribeStatus {
    /// No command yet, or the latest one awaits its confirmation.
    Pending,
    /// The server confirmed the latest command.
    Subscribed,
    /// The latest command failed, the connection reported an error, or the state was
    /// disposed.
    Failed(Arc<Error>),
}

type OnChange = Box<dyn Fn(&Notification) + Send>;
type OnError = Box<dyn Fn(&Arc<Error>) + Send>;

/// One subscription's handlers (C#'s `RegisterEvents(onChangeNotification, onError)`).
pub(super) struct Subscriber {
    pub(super) id: u64,
    pub(super) on_change: OnChange,
    pub(super) on_error: OnError,
}

/// Port of `DatabaseConnectionState`.
pub(super) struct ConnectionState {
    /// Tells this state from a later one for the same key.
    pub(super) id: u64,
    pub(super) command: WatchCommand,
    /// C#'s `_value`: the number of subscriptions.
    ref_count: usize,
    subscribers: Vec<Subscriber>,
    status: watch::Sender<SubscribeStatus>,
    /// Which `watch-…` attempt `status` waits for.
    generation: u64,
    /// Port of `LastException`.
    last_error: Option<Arc<Error>>,
}

impl ConnectionState {
    pub(super) fn new(id: u64, command: WatchCommand) -> Self {
        Self {
            id,
            command,
            ref_count: 0,
            subscribers: Vec::new(),
            status: watch::Sender::new(SubscribeStatus::Pending),
            generation: 0,
            last_error: None,
        }
    }

    /// A receiver of the subscription status, for `ensure_subscribed_now`.
    pub(super) fn status(&self) -> watch::Receiver<SubscribeStatus> {
        self.status.subscribe()
    }

    /// Port of `Inc` plus `RegisterEvents`.
    pub(super) fn add_subscriber(&mut self, subscriber: Subscriber) {
        self.ref_count += 1;
        self.subscribers.push(subscriber);
    }

    /// Port of `Dec` plus `UnregisterEvents`: the number of subscriptions left, or `None` if
    /// `id` wasn't subscribed.
    pub(super) fn remove_subscriber(&mut self, id: u64) -> Option<usize> {
        let index = self.subscribers.iter().position(|s| s.id == id)?;
        self.subscribers.remove(index);
        self.ref_count = self.ref_count.saturating_sub(1);
        Some(self.ref_count)
    }

    /// The start of C#'s `Set(connection)`: a new `watch-…` command is on its way. Returns the
    /// attempt's generation for [`end_attempt`](Self::end_attempt).
    pub(super) fn begin_attempt(&mut self) -> u64 {
        self.generation += 1;
        self.status.send_replace(SubscribeStatus::Pending);
        self.generation
    }

    /// The end of C#'s `Set(connection)`: the command of `generation` was confirmed or failed.
    /// Ignored if a later attempt (or an error) replaced it.
    pub(super) fn end_attempt(&mut self, generation: u64, result: Result<(), Arc<Error>>) {
        if generation != self.generation {
            return;
        }
        self.status.send_replace(match result {
            Ok(()) => SubscribeStatus::Subscribed,
            Err(error) => SubscribeStatus::Failed(error),
        });
    }

    /// C#'s `Set(Task.FromException(e))`.
    pub(super) fn fail(&mut self, error: Arc<Error>) {
        self.generation += 1;
        self.status.send_replace(SubscribeStatus::Failed(error));
    }

    /// Port of `Error`: fails the status and tells every subscription.
    pub(super) fn error(&mut self, error: &Arc<Error>) {
        self.fail(error.clone());
        self.last_error = Some(error.clone());
        for subscriber in &self.subscribers {
            (subscriber.on_error)(error);
        }
    }

    /// Port of `Send`: hands a notification to every subscription, which filters it.
    pub(super) fn send(&self, notification: &Notification) {
        for subscriber in &self.subscribers {
            (subscriber.on_change)(notification);
        }
    }

    /// Port of `LastException`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn last_error(&self) -> Option<&Arc<Error>> {
        self.last_error.as_ref()
    }

    /// Port of `Dispose`: fails the status with C#'s `ObjectDisposedException` (unless it
    /// already failed) and drops the subscriptions' senders, which ends their streams.
    pub(super) fn dispose(&mut self) {
        if !matches!(*self.status.borrow(), SubscribeStatus::Failed(_)) {
            self.fail(Arc::new(disposed()));
        }
        self.subscribers.clear();
        self.ref_count = 0;
    }
}

/// C#'s `ObjectDisposedException(nameof(DatabaseConnectionState))`.
pub(super) fn disposed() -> Error {
    Error::InvalidOperation {
        message: "Cannot access a disposed object.\nObject name: 'DatabaseConnectionState'."
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn state() -> ConnectionState {
        ConnectionState::new(
            1,
            WatchCommand::new("watch-doc", "unwatch-doc", Some("a".into())),
        )
    }

    fn current(state: &ConnectionState) -> SubscribeStatus {
        state.status().borrow().clone()
    }

    #[test]
    fn reference_counts_follow_subscribers() {
        let mut state = state();
        for id in [1, 2] {
            state.add_subscriber(Subscriber {
                id,
                on_change: Box::new(|_| {}),
                on_error: Box::new(|_| {}),
            });
        }
        assert_eq!(state.remove_subscriber(3), None);
        assert_eq!(state.remove_subscriber(1), Some(1));
        assert_eq!(state.remove_subscriber(1), None);
        assert_eq!(state.remove_subscriber(2), Some(0));
    }

    #[test]
    fn only_the_latest_attempt_sets_the_status() {
        let mut state = state();
        assert!(matches!(current(&state), SubscribeStatus::Pending));
        let first = state.begin_attempt();
        let second = state.begin_attempt();
        state.end_attempt(first, Ok(()));
        assert!(matches!(current(&state), SubscribeStatus::Pending));
        state.end_attempt(second, Ok(()));
        assert!(matches!(current(&state), SubscribeStatus::Subscribed));
        // A failed first subscription is reported to whoever waits (Node's
        // ChangesConnectionStateTest "still rejects ensureSubscribedNow when the first
        // subscription fails").
        let third = state.begin_attempt();
        state.end_attempt(
            third,
            Err(Arc::new(Error::InvalidOperation {
                message: "closed before confirm".into(),
            })),
        );
        assert!(
            matches!(current(&state), SubscribeStatus::Failed(e) if e.to_string() == "closed before confirm")
        );
    }

    #[test]
    fn errors_reach_subscribers_and_dispose_keeps_the_first_failure() {
        let mut state = state();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        state.add_subscriber(Subscriber {
            id: 1,
            on_change: Box::new(|_| {}),
            on_error: Box::new(move |e| log.lock().unwrap().push(e.to_string())),
        });
        let error = Arc::new(Error::Timeout {
            message: "boom".into(),
        });
        state.error(&error);
        assert_eq!(*seen.lock().unwrap(), ["boom"]);
        assert!(state.last_error().is_some());
        state.dispose();
        assert!(matches!(current(&state), SubscribeStatus::Failed(e) if e.to_string() == "boom"));

        let mut fresh = self::state();
        fresh.dispose();
        assert!(
            matches!(current(&fresh), SubscribeStatus::Failed(e) if e.to_string().contains("disposed"))
        );
    }
}
