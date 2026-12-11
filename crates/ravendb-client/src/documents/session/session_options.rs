//! Port of the enums in `Raven.Client/Documents/Session/SessionOptions.cs` that raw commands
//! use (`TransactionMode`, `ShardedBatchBehavior`). `SessionOptions` itself arrives with the
//! session (Phase 2).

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
