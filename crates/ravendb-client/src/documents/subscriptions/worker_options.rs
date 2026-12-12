//! Port of `SubscriptionWorkerOptions` from
//! `Raven.Client/Documents/Subscriptions/SubscriptionWorkerOptions.cs`.

use super::SubscriptionOpeningStrategy;
use crate::exceptions::{Error, Result};
use serde::Serialize;
use std::time::Duration;

/// Port of `SubscriptionWorkerOptions`: how a [`SubscriptionWorker`](super::SubscriptionWorker)
/// connects to its subscription and processes batches.
///
/// The worker sends these to the server when it connects, as C# does.
///
/// ```
/// use ravendb_client::documents::subscriptions::{
///     SubscriptionOpeningStrategy, SubscriptionWorkerOptions,
/// };
/// use std::time::Duration;
///
/// let options = SubscriptionWorkerOptions::new("orders")
///     .strategy(SubscriptionOpeningStrategy::WaitForFree)
///     .max_docs_per_batch(100)
///     .time_to_wait_before_connection_retry(Duration::from_secs(1));
/// assert_eq!(options.subscription_name(), "orders");
/// ```
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SubscriptionWorkerOptions {
    subscription_name: String,
    /// Port of `TimeToWaitBeforeConnectionRetry`: how long to wait before reconnecting
    /// after a failure (default 5 seconds).
    #[serde(with = "crate::serde::time_span")]
    pub time_to_wait_before_connection_retry: Duration,
    #[serde(with = "crate::serde::time_span")]
    connection_stream_timeout: Duration,
    /// Port of `IgnoreSubscriberErrors`: acknowledge a batch and go on when the batch
    /// processor fails, instead of stopping the worker with
    /// [`Error::SubscriberError`].
    pub ignore_subscriber_errors: bool,
    /// Port of `Strategy` (default [`SubscriptionOpeningStrategy::OpenIfFree`]).
    pub strategy: SubscriptionOpeningStrategy,
    /// Port of `MaxDocsPerBatch` (default 4096).
    pub max_docs_per_batch: i32,
    /// Port of `MaxErroneousPeriod`: how long the worker keeps reconnecting after errors
    /// before it gives up with [`Error::SubscriptionInvalidState`] (default 5 minutes).
    #[serde(with = "crate::serde::time_span")]
    pub max_erroneous_period: Duration,
    /// Port of `CloseWhenNoDocsLeft`: stop the worker with
    /// [`Error::SubscriptionClosed`] once the subscription has no documents left to send.
    pub close_when_no_docs_left: bool,
    /// Port of `SendBufferSizeInBytes`: the socket's send buffer (default 32 KiB).
    pub send_buffer_size_in_bytes: i32,
    /// Port of `ReceiveBufferSizeInBytes`: the socket's receive buffer (default 32 KiB).
    pub receive_buffer_size_in_bytes: i32,
    worker_id: String,
}

/// Port of `SubscriptionWorkerOptions.DefaultSendBufferSizeInBytes`.
const DEFAULT_SEND_BUFFER_SIZE_IN_BYTES: i32 = 32 * 1024;
/// Port of `SubscriptionWorkerOptions.DefaultReceiveBufferSizeInBytes`.
const DEFAULT_RECEIVE_BUFFER_SIZE_IN_BYTES: i32 = 32 * 1024;

impl SubscriptionWorkerOptions {
    /// Port of `SubscriptionWorkerOptions(subscriptionName)`: the defaults for the
    /// subscription `subscription_name`, with a new worker id. The name is checked when the
    /// worker is created.
    pub fn new(subscription_name: impl Into<String>) -> Self {
        Self {
            subscription_name: subscription_name.into(),
            time_to_wait_before_connection_retry: Duration::from_secs(5),
            connection_stream_timeout: Duration::from_secs(30),
            ignore_subscriber_errors: false,
            strategy: SubscriptionOpeningStrategy::OpenIfFree,
            max_docs_per_batch: 4096,
            max_erroneous_period: Duration::from_secs(5 * 60),
            close_when_no_docs_left: false,
            send_buffer_size_in_bytes: DEFAULT_SEND_BUFFER_SIZE_IN_BYTES,
            receive_buffer_size_in_bytes: DEFAULT_RECEIVE_BUFFER_SIZE_IN_BYTES,
            worker_id: uuid::Uuid::new_v4().to_string(),
        }
    }

    /// Port of `SubscriptionName`.
    pub fn subscription_name(&self) -> &str {
        &self.subscription_name
    }

    /// Port of `WorkerId`: identifies this worker to the server, for
    /// [`drop_subscription_worker`](super::DocumentSubscriptions::drop_subscription_worker).
    pub fn worker_id(&self) -> &str {
        &self.worker_id
    }

    /// Port of `ConnectionStreamTimeout`: how long a read or write on the connection may
    /// take (default 30 seconds).
    pub fn connection_stream_timeout(&self) -> Duration {
        self.connection_stream_timeout
    }

    /// Sets [`time_to_wait_before_connection_retry`](Self::time_to_wait_before_connection_retry).
    #[must_use]
    pub fn time_to_wait_before_connection_retry(mut self, value: Duration) -> Self {
        self.time_to_wait_before_connection_retry = value;
        self
    }

    /// Sets the [`connection_stream_timeout`](Self::connection_stream_timeout). Fails like C#
    /// for less than 15 seconds.
    pub fn with_connection_stream_timeout(mut self, value: Duration) -> Result<Self> {
        if value < Duration::from_secs(15) {
            return Err(Error::invalid_argument(
                "Value can't be smaller than 15 seconds. (Parameter 'ConnectionStreamTimeout')",
            ));
        }
        self.connection_stream_timeout = value;
        Ok(self)
    }

    /// Sets [`ignore_subscriber_errors`](Self::ignore_subscriber_errors).
    #[must_use]
    pub fn ignore_subscriber_errors(mut self, value: bool) -> Self {
        self.ignore_subscriber_errors = value;
        self
    }

    /// Sets [`strategy`](Self::strategy).
    #[must_use]
    pub fn strategy(mut self, value: SubscriptionOpeningStrategy) -> Self {
        self.strategy = value;
        self
    }

    /// Sets [`max_docs_per_batch`](Self::max_docs_per_batch).
    #[must_use]
    pub fn max_docs_per_batch(mut self, value: i32) -> Self {
        self.max_docs_per_batch = value;
        self
    }

    /// Sets [`max_erroneous_period`](Self::max_erroneous_period).
    #[must_use]
    pub fn max_erroneous_period(mut self, value: Duration) -> Self {
        self.max_erroneous_period = value;
        self
    }

    /// Sets [`close_when_no_docs_left`](Self::close_when_no_docs_left).
    #[must_use]
    pub fn close_when_no_docs_left(mut self, value: bool) -> Self {
        self.close_when_no_docs_left = value;
        self
    }

    /// Sets [`send_buffer_size_in_bytes`](Self::send_buffer_size_in_bytes).
    #[must_use]
    pub fn send_buffer_size_in_bytes(mut self, value: i32) -> Self {
        self.send_buffer_size_in_bytes = value;
        self
    }

    /// Sets [`receive_buffer_size_in_bytes`](Self::receive_buffer_size_in_bytes).
    #[must_use]
    pub fn receive_buffer_size_in_bytes(mut self, value: i32) -> Self {
        self.receive_buffer_size_in_bytes = value;
        self
    }

    /// The checks of C#'s constructor.
    pub(crate) fn validate(&self) -> Result<()> {
        if self.subscription_name.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or empty. (Parameter 'subscriptionName')",
            ));
        }
        Ok(())
    }
}

impl From<&str> for SubscriptionWorkerOptions {
    /// The defaults for a subscription (C#'s `GetSubscriptionWorker(string subscriptionName)`).
    fn from(subscription_name: &str) -> Self {
        Self::new(subscription_name)
    }
}

impl From<String> for SubscriptionWorkerOptions {
    fn from(subscription_name: String) -> Self {
        Self::new(subscription_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_json_match_csharp() {
        let options = SubscriptionWorkerOptions::new("s");
        let json = serde_json::to_string(&options).unwrap();
        let worker_id = options.worker_id();
        assert_eq!(worker_id.len(), 36);
        assert_eq!(
            json,
            format!(
                r#"{{"SubscriptionName":"s","TimeToWaitBeforeConnectionRetry":"00:00:05","ConnectionStreamTimeout":"00:00:30","IgnoreSubscriberErrors":false,"Strategy":"OpenIfFree","MaxDocsPerBatch":4096,"MaxErroneousPeriod":"00:05:00","CloseWhenNoDocsLeft":false,"SendBufferSizeInBytes":32768,"ReceiveBufferSizeInBytes":32768,"WorkerId":"{worker_id}"}}"#
            )
        );
        assert_ne!(SubscriptionWorkerOptions::new("s").worker_id(), worker_id);
    }

    #[test]
    fn checks_like_csharp() {
        assert!(SubscriptionWorkerOptions::new("").validate().is_err());
        assert!(
            SubscriptionWorkerOptions::new("s")
                .with_connection_stream_timeout(Duration::from_secs(14))
                .is_err()
        );
        let options = SubscriptionWorkerOptions::from("s")
            .with_connection_stream_timeout(Duration::from_secs(15))
            .unwrap();
        assert_eq!(options.connection_stream_timeout(), Duration::from_secs(15));
    }
}
