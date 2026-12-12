//! Port of `Raven.Client.Documents.Operations.Replication`: external replication, and hub/sink
//! pull replication with its access definitions.
//!
//! | C# | Rust |
//! |---|---|
//! | `ExternalReplication`, `ExternalReplicationBase`, `IExternalReplication` | [`ExternalReplication`] (and the [`ReplicationNode`](crate::documents::replication::ReplicationNode) trait) |
//! | `InternalReplication` | [`InternalReplication`] |
//! | `PullReplicationAsSink` | [`PullReplicationAsSink`] |
//! | `PullReplicationDefinition`, `PreventDeletionsMode` | [`PullReplicationDefinition`], [`PreventDeletionsMode`] |
//! | `PullReplicationMode` | [`PullReplicationMode`] |
//! | `PullReplicationDefinitionAndCurrentConnections` | [`PullReplicationDefinitionAndCurrentConnections`] |
//! | `ReplicationHubAccess`, `DetailedReplicationHubAccess`, `ReplicationHubAccessResult` | [`ReplicationHubAccess`], [`DetailedReplicationHubAccess`], [`ReplicationHubAccessResult`] |
//! | `PullReplicationPathFilterUtils` | applied by the operations that send paths |
//!
//! Not ported: the internal `PullReplicationAsHub` (the server builds it when a sink
//! connects; clients read hub connections as
//! [`OngoingTaskPullReplicationAsHub`](crate::documents::operations::ongoing_tasks::OngoingTaskPullReplicationAsHub)),
//! and the server-side helpers of these classes (`GetTaskKey`, `IsEqualTo`, `Validate`,
//! `ToAuditJson`).

mod definition;
mod external_replication;
mod flags;
mod get_hub_access;
mod get_performance_statistics;
mod hub_access;
mod internal_replication;
mod path_filter;
mod pull_replication_as_sink;
mod put_pull_replication_as_hub;
mod register_hub_access;
mod unregister_hub_access;
mod update_external_replication;
mod update_pull_replication_as_sink;

pub use definition::{PullReplicationDefinition, PullReplicationDefinitionAndCurrentConnections};
pub use external_replication::ExternalReplication;
pub use flags::{PreventDeletionsMode, PullReplicationMode};
pub use get_hub_access::{GetReplicationHubAccessCommand, GetReplicationHubAccessOperation};
pub use get_performance_statistics::{
    GetReplicationPerformanceStatisticsCommand, GetReplicationPerformanceStatisticsOperation,
};
pub use hub_access::{
    DetailedReplicationHubAccess, ReplicationHubAccess, ReplicationHubAccessResult,
};
pub use internal_replication::InternalReplication;
pub use pull_replication_as_sink::PullReplicationAsSink;
pub use put_pull_replication_as_hub::{
    PutPullReplicationAsHubOperation, UpdatePullReplicationDefinitionCommand,
};
pub use register_hub_access::{
    RegisterReplicationHubAccessCommand, RegisterReplicationHubAccessOperation,
};
pub use unregister_hub_access::{
    UnregisterReplicationHubAccessCommand, UnregisterReplicationHubAccessOperation,
};
pub use update_external_replication::{
    UpdateExternalReplicationCommand, UpdateExternalReplicationOperation,
};
pub use update_pull_replication_as_sink::{
    UpdatePullEdgeReplicationCommand, UpdatePullReplicationAsSinkOperation,
};

#[cfg(test)]
mod fixture_tests;
