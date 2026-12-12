//! Port of `Raven.Client/Documents/Subscriptions/SubscriptionWorkerState.cs` and
//! `SubscriptionWorkerStatus.cs` (RavenDB 7.2): what a subscription worker is doing.

use crate::exceptions::Error;
use chrono::{DateTime, Utc};
use std::fmt;
use std::sync::Arc;

/// Port of `SubscriptionWorkerState`: the stage a subscription worker is in. Read it from
/// [`SubscriptionWorker::status`](super::SubscriptionWorker::status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SubscriptionWorkerState {
    /// The worker was created but not run.
    NotStarted,
    /// Connecting to the server: finding the node that serves the subscription and the TCP
    /// handshake. Also the state while reconnecting after a failure.
    Connecting,
    /// Connected and waiting for the server's next batch: healthy, with nothing to process.
    WaitingForDocuments,
    /// A batch was received and given to the batch processor. The worker stays here until
    /// the processor is done and the batch was acknowledged.
    Processing,
    /// The connection failed and the worker will reconnect;
    /// [`SubscriptionWorkerStatus::error`] is the failure.
    Retrying,
    /// The worker gave up on a failure it can't recover from by reconnecting, and the
    /// [`SubscriptionRun`](super::SubscriptionRun) completed with it. Terminal.
    Faulted,
    /// The worker was closed (or every handle to it dropped). Terminal.
    Stopped,
}

impl fmt::Display for SubscriptionWorkerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotStarted => "NotStarted",
            Self::Connecting => "Connecting",
            Self::WaitingForDocuments => "WaitingForDocuments",
            Self::Processing => "Processing",
            Self::Retrying => "Retrying",
            Self::Faulted => "Faulted",
            Self::Stopped => "Stopped",
        })
    }
}

/// Port of `SubscriptionWorkerStatus`: a snapshot of what a subscription worker was doing,
/// with the failure that led there, so that the state and the error agree.
///
/// ```
/// use ravendb_client::documents::subscriptions::SubscriptionWorkerState;
///
/// assert_eq!(SubscriptionWorkerState::WaitingForDocuments.to_string(), "WaitingForDocuments");
/// ```
#[derive(Debug, Clone)]
pub struct SubscriptionWorkerStatus {
    state: SubscriptionWorkerState,
    error: Option<Arc<Error>>,
    since_utc: DateTime<Utc>,
    failing_since_utc: Option<DateTime<Utc>>,
}

impl SubscriptionWorkerStatus {
    pub(crate) fn new(
        state: SubscriptionWorkerState,
        error: Option<Arc<Error>>,
        since_utc: DateTime<Utc>,
        failing_since_utc: Option<DateTime<Utc>>,
    ) -> Self {
        Self {
            state,
            error,
            since_utc,
            failing_since_utc,
        }
    }

    /// Port of `State`: the stage the worker was in.
    pub fn state(&self) -> SubscriptionWorkerState {
        self.state
    }

    /// Port of `Exception`: the failure that led to [`Retrying`] or [`Faulted`], `None` in
    /// the other states. A worker that keeps failing reports its latest failure.
    ///
    /// [`Error`] can't be cloned, so when the error also goes elsewhere (a
    /// [`Faulted`] worker's error is what its `SubscriptionRun` returns), this is a copy: the
    /// same variant and message, with any source error reduced to its text.
    ///
    /// [`Retrying`]: SubscriptionWorkerState::Retrying
    /// [`Faulted`]: SubscriptionWorkerState::Faulted
    pub fn error(&self) -> Option<&Arc<Error>> {
        self.error.as_ref()
    }

    /// Port of `SinceUtc`: when the worker entered this state. Reaching the same state again
    /// doesn't move it; a worker alternating between connecting and retrying moves it on
    /// each attempt (see [`failing_since_utc`](Self::failing_since_utc)).
    pub fn since_utc(&self) -> DateTime<Utc> {
        self.since_utc
    }

    /// Port of `FailingSinceUtc`: when the worker last lost the server, `None` while it's
    /// connected. It survives the reconnect cycle and clears once the worker is connected
    /// again.
    pub fn failing_since_utc(&self) -> Option<DateTime<Utc>> {
        self.failing_since_utc
    }

    /// Whether `self` and `other` are the same state, error and failing-since time (C#'s
    /// check before raising `OnStateChanged`).
    pub(crate) fn same_as(
        &self,
        state: SubscriptionWorkerState,
        error: Option<&Arc<Error>>,
        failing_since_utc: Option<DateTime<Utc>>,
    ) -> bool {
        let same_error = match (&self.error, error) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.state == state && same_error && self.failing_since_utc == failing_since_utc
    }
}

/// Port of `ToString`: `Retrying since 2026-12-11T10:00:00.0000000Z, failing since
/// 2026-12-11T09:59:58.0000000Z because of SubscriptionClosed: …` (the error's variant name
/// where C# writes its type's name).
impl fmt::Display for SubscriptionWorkerStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} since {}",
            self.state,
            crate::serde::format_date_time(&self.since_utc)
        )?;
        if let Some(failing_since) = &self.failing_since_utc {
            write!(
                f,
                ", failing since {}",
                crate::serde::format_date_time(failing_since)
            )?;
        }
        if let Some(error) = &self.error {
            write!(f, " because of {}: {error}", variant_name(error))?;
        }
        Ok(())
    }
}

/// The name of the error's variant, from its `Debug` text (`SubscriptionClosed { … }`).
fn variant_name(error: &Error) -> String {
    let debug = format!("{error:?}");
    debug
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn displays_like_csharp() {
        let since = Utc.with_ymd_and_hms(2026, 12, 11, 10, 0, 0).unwrap();
        let failing = Utc.with_ymd_and_hms(2026, 12, 11, 9, 59, 58).unwrap();
        let status = SubscriptionWorkerStatus::new(
            SubscriptionWorkerState::WaitingForDocuments,
            None,
            since,
            None,
        );
        assert_eq!(
            status.to_string(),
            "WaitingForDocuments since 2026-12-11T10:00:00.0000000Z"
        );
        let error = Arc::new(Error::SubscriptionClosed {
            message: "The subscription s query has been modified".to_owned(),
            can_reconnect: true,
            no_docs_left: false,
        });
        let status = SubscriptionWorkerStatus::new(
            SubscriptionWorkerState::Retrying,
            Some(Arc::clone(&error)),
            since,
            Some(failing),
        );
        assert_eq!(
            status.to_string(),
            "Retrying since 2026-12-11T10:00:00.0000000Z, failing since \
             2026-12-11T09:59:58.0000000Z because of SubscriptionClosed: The subscription s \
             query has been modified"
        );
        assert!(status.same_as(
            SubscriptionWorkerState::Retrying,
            Some(&error),
            Some(failing)
        ));
        assert!(!status.same_as(SubscriptionWorkerState::Retrying, None, Some(failing)));
        assert!(!status.same_as(
            SubscriptionWorkerState::Faulted,
            Some(&error),
            Some(failing)
        ));
    }
}
