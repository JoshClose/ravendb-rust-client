//! Port of `Raven.Client/Documents/Commands/Batches/BatchOptions.cs` (`BatchOptions`,
//! `IndexBatchOptions`, `ReplicationBatchOptions`, `ShardedBatchOptions`).

use crate::documents::session::ShardedBatchBehavior;
use crate::serde::format_time_span;
use crate::util::escape_data_string;
use std::time::Duration;

/// Port of `BatchOptions`: what the server does after a batch before it replies.
///
/// ```
/// use ravendb_client::documents::commands::batches::{BatchOptions, ReplicationBatchOptions};
/// use std::time::Duration;
///
/// let options = BatchOptions::new()
///     .with_replication(ReplicationBatchOptions::new(Duration::from_secs(30)).majority(true));
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct BatchOptions {
    /// Port of `RequestTimeout`: the HTTP timeout of the batch request.
    pub request_timeout: Option<Duration>,
    /// Port of `ReplicationOptions`: wait for replication to other nodes.
    pub replication_options: Option<ReplicationBatchOptions>,
    /// Port of `IndexOptions`: wait for indexes to catch up.
    pub index_options: Option<IndexBatchOptions>,
    /// Port of `ShardedOptions`: the batch behavior on a sharded database.
    pub sharded_options: Option<ShardedBatchOptions>,
}

impl BatchOptions {
    /// No options: the server replies as soon as the batch is committed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`request_timeout`](Self::request_timeout).
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }

    /// Sets [`replication_options`](Self::replication_options).
    pub fn with_replication(mut self, options: ReplicationBatchOptions) -> Self {
        self.replication_options = Some(options);
        self
    }

    /// Sets [`index_options`](Self::index_options).
    pub fn with_indexes(mut self, options: IndexBatchOptions) -> Self {
        self.index_options = Some(options);
        self
    }

    /// Sets [`sharded_options`](Self::sharded_options).
    pub fn with_sharding(mut self, options: ShardedBatchOptions) -> Self {
        self.sharded_options = Some(options);
        self
    }
}

/// Port of `IndexBatchOptions`: wait until the indexes have processed the batch.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct IndexBatchOptions {
    /// Port of `WaitForIndexes` (informational: the options' presence is what makes the
    /// server wait, as in C#).
    pub wait_for_indexes: bool,
    /// Port of `WaitForIndexesTimeout`.
    pub wait_for_indexes_timeout: Duration,
    /// Port of `ThrowOnTimeoutInWaitForIndexes`.
    pub throw_on_timeout_in_wait_for_indexes: bool,
    /// Port of `WaitForSpecificIndexes`: only these indexes (all affected ones if `None`).
    pub wait_for_specific_indexes: Option<Vec<String>>,
}

impl IndexBatchOptions {
    /// Waits up to `timeout` for the indexes, without failing on timeout.
    pub fn new(timeout: Duration) -> Self {
        Self {
            wait_for_indexes: true,
            wait_for_indexes_timeout: timeout,
            ..Self::default()
        }
    }

    /// Sets [`throw_on_timeout_in_wait_for_indexes`](Self::throw_on_timeout_in_wait_for_indexes).
    pub fn throw_on_timeout(mut self, throw: bool) -> Self {
        self.throw_on_timeout_in_wait_for_indexes = throw;
        self
    }

    /// Sets [`wait_for_specific_indexes`](Self::wait_for_specific_indexes).
    pub fn indexes<I, S>(mut self, indexes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.wait_for_specific_indexes = Some(indexes.into_iter().map(Into::into).collect());
        self
    }
}

/// Port of `ReplicationBatchOptions`: wait until the batch has replicated to other nodes.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ReplicationBatchOptions {
    /// Port of `WaitForReplicas` (informational: the options' presence is what makes the
    /// server wait, as in C#).
    pub wait_for_replicas: bool,
    /// Port of `NumberOfReplicasToWaitFor`.
    pub number_of_replicas_to_wait_for: i32,
    /// Port of `WaitForReplicasTimeout`.
    pub wait_for_replicas_timeout: Duration,
    /// Port of `Majority`: wait for a majority of the database's nodes instead.
    pub majority: bool,
    /// Port of `ThrowOnTimeoutInWaitForReplicas`.
    pub throw_on_timeout_in_wait_for_replicas: bool,
}

impl ReplicationBatchOptions {
    /// Waits up to `timeout` for one replica, failing on timeout (the session's defaults).
    pub fn new(timeout: Duration) -> Self {
        Self {
            wait_for_replicas: true,
            number_of_replicas_to_wait_for: 1,
            wait_for_replicas_timeout: timeout,
            majority: false,
            throw_on_timeout_in_wait_for_replicas: true,
        }
    }

    /// Sets [`number_of_replicas_to_wait_for`](Self::number_of_replicas_to_wait_for).
    pub fn replicas(mut self, replicas: i32) -> Self {
        self.number_of_replicas_to_wait_for = replicas;
        self
    }

    /// Sets [`majority`](Self::majority).
    pub fn majority(mut self, majority: bool) -> Self {
        self.majority = majority;
        self
    }

    /// Sets [`throw_on_timeout_in_wait_for_replicas`](Self::throw_on_timeout_in_wait_for_replicas).
    pub fn throw_on_timeout(mut self, throw: bool) -> Self {
        self.throw_on_timeout_in_wait_for_replicas = throw;
        self
    }
}

/// Port of `ShardedBatchOptions`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ShardedBatchOptions {
    /// Port of `BatchBehavior`.
    pub batch_behavior: ShardedBatchBehavior,
}

impl ShardedBatchOptions {
    /// Options with the given behavior.
    pub fn new(batch_behavior: ShardedBatchBehavior) -> Self {
        Self { batch_behavior }
    }
}

/// C# formats a `bool` as `True`/`False`.
fn dotnet_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// Port of `SingleNodeBatchCommand.AppendOptions(sb, indexOptions, replicationOptions,
/// shardedOptions)`.
pub(crate) fn append_options(
    url: &mut String,
    index_options: Option<&IndexBatchOptions>,
    replication_options: Option<&ReplicationBatchOptions>,
    sharded_options: Option<&ShardedBatchOptions>,
) {
    if let Some(replication) = replication_options {
        url.push_str("&waitForReplicasTimeout=");
        url.push_str(&format_time_span(&replication.wait_for_replicas_timeout));
        url.push_str("&throwOnTimeoutInWaitForReplicas=");
        url.push_str(dotnet_bool(
            replication.throw_on_timeout_in_wait_for_replicas,
        ));
        url.push_str("&numberOfReplicasToWaitFor=");
        if replication.majority {
            url.push_str("majority");
        } else {
            url.push_str(&replication.number_of_replicas_to_wait_for.to_string());
        }
    }
    if let Some(index) = index_options {
        url.push_str("&waitForIndexesTimeout=");
        url.push_str(&format_time_span(&index.wait_for_indexes_timeout));
        url.push_str("&waitForIndexThrow=");
        url.push_str(dotnet_bool(index.throw_on_timeout_in_wait_for_indexes));
        for specific in index.wait_for_specific_indexes.iter().flatten() {
            url.push_str("&waitForSpecificIndex=");
            url.push_str(&escape_data_string(specific));
        }
    }
    if let Some(sharded) = sharded_options
        && sharded.batch_behavior != ShardedBatchBehavior::Default
    {
        url.push_str("&shardedBatchBehavior=");
        url.push_str(&sharded.batch_behavior.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(options: &BatchOptions) -> String {
        let mut url = String::new();
        append_options(
            &mut url,
            options.index_options.as_ref(),
            options.replication_options.as_ref(),
            options.sharded_options.as_ref(),
        );
        url
    }

    #[test]
    fn appends_options_like_csharp() {
        let options = BatchOptions::new()
            .with_request_timeout(Duration::from_secs(30))
            .with_replication(
                ReplicationBatchOptions::new(Duration::from_secs(30))
                    .replicas(2)
                    .throw_on_timeout(true),
            )
            .with_indexes(
                IndexBatchOptions::new(Duration::from_secs(15))
                    .indexes(["Users/ByName", "Orders Totals"]),
            )
            .with_sharding(ShardedBatchOptions::new(
                ShardedBatchBehavior::NonTransactionalMultiBucket,
            ));
        assert_eq!(
            url(&options),
            "&waitForReplicasTimeout=00:00:30&throwOnTimeoutInWaitForReplicas=True&numberOfReplicasToWaitFor=2&waitForIndexesTimeout=00:00:15&waitForIndexThrow=False&waitForSpecificIndex=Users%2FByName&waitForSpecificIndex=Orders%20Totals&shardedBatchBehavior=NonTransactionalMultiBucket"
        );
        let options = BatchOptions::new().with_replication(
            ReplicationBatchOptions::new(Duration::from_millis(60_500))
                .majority(true)
                .throw_on_timeout(false),
        );
        assert_eq!(
            url(&options),
            "&waitForReplicasTimeout=00:01:00.5000000&throwOnTimeoutInWaitForReplicas=False&numberOfReplicasToWaitFor=majority"
        );
        let options = BatchOptions::new()
            .with_indexes(
                IndexBatchOptions::new(Duration::from_secs(93_600)).throw_on_timeout(true),
            )
            .with_sharding(ShardedBatchOptions::new(ShardedBatchBehavior::Default));
        assert_eq!(
            url(&options),
            "&waitForIndexesTimeout=1.02:00:00&waitForIndexThrow=True"
        );
    }
}
