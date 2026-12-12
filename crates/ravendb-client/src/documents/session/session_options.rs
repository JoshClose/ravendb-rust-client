//! Port of `Raven.Client/Documents/Session/SessionOptions.cs` (`SessionOptions`,
//! `TransactionMode`, `ShardedBatchBehavior`, `OptimisticConcurrencyMode`).

use crate::documents::conventions::ChangeTracking;
use crate::http::RequestExecutor;
use std::fmt;
use std::sync::Arc;

/// Port of `SessionOptions`: how
/// [`DocumentStore::open_session_with`](crate::DocumentStore::open_session_with) opens a
/// session.
///
/// ```
/// use ravendb_client::documents::session::SessionOptions;
///
/// let options = SessionOptions::new().database("Northwind").no_tracking(true);
/// assert_eq!(options.database.as_deref(), Some("Northwind"));
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SessionOptions {
    /// Port of `Database`: the database of the session (the store's default when `None`).
    pub database: Option<String>,
    /// Port of `NoTracking`: loaded entities aren't tracked, every load goes to the server,
    /// and storing, deleting and `save_changes` fail.
    pub no_tracking: bool,
    /// Port of `OptimisticConcurrencyMode` (7.2): which documents `save_changes` checks for
    /// concurrent changes (the conventions'
    /// [`optimistic_concurrency_mode`](crate::DocumentConventions::optimistic_concurrency_mode)
    /// when `None`). A mode other than [`OptimisticConcurrencyMode::None`] can't be combined
    /// with [`no_tracking`](Self::no_tracking) or a cluster-wide
    /// [`transaction_mode`](Self::transaction_mode): opening the session fails with
    /// [`Error::InvalidOperation`](crate::Error::InvalidOperation), where C#'s setters throw.
    pub optimistic_concurrency_mode: Option<OptimisticConcurrencyMode>,
    /// Port of `NoCaching`: the session's requests skip the HTTP cache.
    pub no_caching: bool,
    /// Port of `RequestExecutor`: the executor to use instead of the store's for the
    /// database.
    pub request_executor: Option<Arc<RequestExecutor>>,
    /// Port of `TransactionMode`.
    pub transaction_mode: TransactionMode,
    /// Port of `DisableAtomicDocumentWritesInClusterWideTransaction` (the conventions'
    /// value when `None`).
    pub disable_atomic_document_writes_in_cluster_wide_transaction: Option<bool>,
    /// Port of `ShardedBatchBehavior`.
    pub sharded_batch_behavior: Option<ShardedBatchBehavior>,
    /// How the session finds changed entities (the conventions'
    /// [`change_tracking`](crate::DocumentConventions::change_tracking) when `None`). Not
    /// in C#.
    pub change_tracking: Option<ChangeTracking>,
}

impl SessionOptions {
    /// The defaults: the store's database, tracking and caching on, single-node
    /// transactions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`database`](Self::database).
    pub fn database(mut self, database: impl Into<String>) -> Self {
        self.database = Some(database.into());
        self
    }

    /// Sets [`no_tracking`](Self::no_tracking).
    pub fn no_tracking(mut self, no_tracking: bool) -> Self {
        self.no_tracking = no_tracking;
        self
    }

    /// Sets [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode).
    pub fn optimistic_concurrency_mode(mut self, mode: OptimisticConcurrencyMode) -> Self {
        self.optimistic_concurrency_mode = Some(mode);
        self
    }

    /// Port of the checks of C#'s `NoTracking`, `OptimisticConcurrencyMode` and
    /// `TransactionMode` setters, made when the session opens.
    pub(crate) fn validate(&self) -> crate::Result<()> {
        let Some(mode) = self
            .optimistic_concurrency_mode
            .filter(|mode| *mode != OptimisticConcurrencyMode::None)
        else {
            return Ok(());
        };
        if self.transaction_mode == TransactionMode::ClusterWide {
            return Err(crate::Error::invalid_operation(format!(
                "optimistic_concurrency_mode cannot be set to {mode} when transaction_mode is ClusterWide."
            )));
        }
        if self.no_tracking {
            return Err(crate::Error::invalid_operation(format!(
                "optimistic_concurrency_mode cannot be set to {mode} when no_tracking is true."
            )));
        }
        Ok(())
    }

    /// Sets [`no_caching`](Self::no_caching).
    pub fn no_caching(mut self, no_caching: bool) -> Self {
        self.no_caching = no_caching;
        self
    }

    /// Sets [`request_executor`](Self::request_executor).
    pub fn request_executor(mut self, executor: Arc<RequestExecutor>) -> Self {
        self.request_executor = Some(executor);
        self
    }

    /// Sets [`transaction_mode`](Self::transaction_mode).
    pub fn transaction_mode(mut self, mode: TransactionMode) -> Self {
        self.transaction_mode = mode;
        self
    }

    /// Sets [`disable_atomic_document_writes_in_cluster_wide_transaction`](Self::disable_atomic_document_writes_in_cluster_wide_transaction).
    pub fn disable_atomic_document_writes_in_cluster_wide_transaction(
        mut self,
        disable: bool,
    ) -> Self {
        self.disable_atomic_document_writes_in_cluster_wide_transaction = Some(disable);
        self
    }

    /// Sets [`sharded_batch_behavior`](Self::sharded_batch_behavior).
    pub fn sharded_batch_behavior(mut self, behavior: ShardedBatchBehavior) -> Self {
        self.sharded_batch_behavior = Some(behavior);
        self
    }

    /// Sets [`change_tracking`](Self::change_tracking).
    pub fn change_tracking(mut self, change_tracking: ChangeTracking) -> Self {
        self.change_tracking = Some(change_tracking);
        self
    }
}

/// Port of `TransactionMode`: how a batch is committed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TransactionMode {
    /// `SingleNode`: the batch is committed on one node and replicated afterwards (the
    /// default, favoring performance and availability).
    #[default]
    SingleNode,
    /// `ClusterWide`: the batch is committed through Raft, consistently across the cluster;
    /// a majority of the nodes must be available.
    ClusterWide,
}

impl fmt::Display for TransactionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TransactionMode::SingleNode => "SingleNode",
            TransactionMode::ClusterWide => "ClusterWide",
        })
    }
}

/// Port of `ShardedBatchBehavior`: the consistency of a batch on a sharded database.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShardedBatchBehavior {
    /// `Default`: leave it to the server.
    #[default]
    Default,
    /// `TransactionalSingleBucketOnly`: every command must target one bucket; the server
    /// rejects batches spanning several.
    TransactionalSingleBucketOnly,
    /// `NonTransactionalMultiBucket`: commands may span buckets, without ACID guarantees
    /// across them.
    NonTransactionalMultiBucket,
}

impl fmt::Display for ShardedBatchBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ShardedBatchBehavior::Default => "Default",
            ShardedBatchBehavior::TransactionalSingleBucketOnly => "TransactionalSingleBucketOnly",
            ShardedBatchBehavior::NonTransactionalMultiBucket => "NonTransactionalMultiBucket",
        })
    }
}

/// Port of `OptimisticConcurrencyMode`: which documents a session checks for concurrent
/// changes when it saves.
///
/// The default for every session comes from
/// [`DocumentConventions::optimistic_concurrency_mode`](crate::documents::conventions::DocumentConventions::optimistic_concurrency_mode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OptimisticConcurrencyMode {
    /// `None`: no checks; puts and deletes are sent without a change vector.
    #[default]
    None,
    /// `Writes`: puts and deletes carry the change vector the session read, so the server
    /// rejects the save if another session changed the document since. Documents the session
    /// only read are not checked. Not available with no tracking or cluster-wide
    /// transactions.
    Writes,
    /// `WritesAndReads`: the session sends the change vectors of every document it tracks,
    /// changed or not, and the server rejects the save if any of them changed since the
    /// session read it. Not available with no tracking, cluster-wide transactions or sharded
    /// databases.
    WritesAndReads,
}

impl fmt::Display for OptimisticConcurrencyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OptimisticConcurrencyMode::None => "None",
            OptimisticConcurrencyMode::Writes => "Writes",
            OptimisticConcurrencyMode::WritesAndReads => "WritesAndReads",
        })
    }
}

/// Port of `ForceRevisionStrategy` (`Documents/Session/IRevisionsSessionOperations.cs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ForceRevisionStrategy {
    /// `None`: don't force a revision.
    #[default]
    None,
    /// `Before`: create a revision of the stored document before applying the change (for a
    /// new document the revision is taken after).
    Before,
}

impl fmt::Display for ForceRevisionStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ForceRevisionStrategy::None => "None",
            ForceRevisionStrategy::Before => "Before",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_the_csharp_names() {
        assert_eq!(TransactionMode::ClusterWide.to_string(), "ClusterWide");
        assert_eq!(
            ShardedBatchBehavior::NonTransactionalMultiBucket.to_string(),
            "NonTransactionalMultiBucket"
        );
        assert_eq!(ForceRevisionStrategy::Before.to_string(), "Before");
        assert_eq!(
            OptimisticConcurrencyMode::default(),
            OptimisticConcurrencyMode::None
        );
        assert_eq!(
            OptimisticConcurrencyMode::WritesAndReads.to_string(),
            "WritesAndReads"
        );
        assert_eq!(OptimisticConcurrencyMode::Writes.to_string(), "Writes");
    }

    // C# 7.2's SessionOptions setters (and the Node.js OptimisticConcurrencyModeTest cases
    // "optimisticConcurrencyMode_*_withClusterWide/withNoTracking"), checked when the
    // session opens.
    #[test]
    fn a_concurrency_mode_excludes_cluster_wide_transactions_and_no_tracking() {
        for mode in [
            OptimisticConcurrencyMode::Writes,
            OptimisticConcurrencyMode::WritesAndReads,
        ] {
            let error = SessionOptions::new()
                .transaction_mode(TransactionMode::ClusterWide)
                .optimistic_concurrency_mode(mode)
                .validate()
                .unwrap_err();
            assert!(matches!(error, crate::Error::InvalidOperation { .. }));
            assert_eq!(
                error.to_string(),
                format!(
                    "optimistic_concurrency_mode cannot be set to {mode} when transaction_mode is ClusterWide."
                )
            );
            let error = SessionOptions::new()
                .optimistic_concurrency_mode(mode)
                .no_tracking(true)
                .validate()
                .unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "optimistic_concurrency_mode cannot be set to {mode} when no_tracking is true."
                )
            );
            assert!(
                SessionOptions::new()
                    .optimistic_concurrency_mode(mode)
                    .transaction_mode(TransactionMode::SingleNode)
                    .validate()
                    .is_ok()
            );
        }
        let none =
            SessionOptions::new().optimistic_concurrency_mode(OptimisticConcurrencyMode::None);
        assert!(
            none.clone()
                .transaction_mode(TransactionMode::ClusterWide)
                .validate()
                .is_ok()
        );
        assert!(none.no_tracking(true).validate().is_ok());
    }
}
