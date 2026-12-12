//! Port of the enums in `Raven.Client/Documents/Session/SessionOptions.cs` that raw commands
//! and the conventions use (`TransactionMode`, `ShardedBatchBehavior`,
//! `OptimisticConcurrencyMode`). `SessionOptions` itself arrives with the session (Phase 2).

use std::fmt;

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
}
