//! Port of `Raven.Client.Documents.Replication`: replication destinations
//! ([`ReplicationNode`]) and the replication performance statistics the server reports.
//!
//! Only what the replication operations need is ported here (Phase 7):
//! `ReplicationNode.cs`, `ReplicationPerformance.cs`, `IncomingReplicationPerformanceStats.cs`,
//! `OutgoingReplicationPerformanceStats.cs`, `ReplicationPerformanceOperation.cs` and
//! `ReplicationError.cs`.

mod performance;
mod replication_node;

pub use performance::{
    IncomingNetworkStats, IncomingReplicationPerformanceStats, IncomingStats, OutgoingNetworkStats,
    OutgoingReplicationPerformanceStats, OutgoingStats, OutgoingStorageStats, ReplicationError,
    ReplicationPerformance, ReplicationPerformanceOperation,
};
pub use replication_node::{ReplicationNode, ReplicationType};
pub(crate) use replication_node::{ReplicationTypeTag, tag, url_serde, url_trimmed};
