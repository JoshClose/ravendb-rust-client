//! Port of `Raven.Client.ServerWide.Operations.OngoingTasks`: tasks defined once for every
//! database of the server (server-wide external replications, and the server-wide backups of
//! `Raven.Client.ServerWide.Operations.Configuration`).
//!
//! [`OngoingTaskType`] is C#'s `Raven.Client.Documents.Operations.OngoingTasks.OngoingTaskType`,
//! defined with the ongoing-task operations
//! ([`documents::operations::ongoing_tasks`](crate::documents::operations::ongoing_tasks)) and
//! re-exported here.

mod external_replication;
mod tasks;

pub use crate::documents::operations::ongoing_tasks::OngoingTaskType;
pub use external_replication::{
    GetServerWideExternalReplicationCommand, GetServerWideExternalReplicationOperation,
    GetServerWideExternalReplicationsCommand, GetServerWideExternalReplicationsOperation,
    PutServerWideExternalReplicationCommand, PutServerWideExternalReplicationOperation,
    ServerWideExternalReplication,
};
pub use tasks::{
    DeleteServerWideTaskCommand, DeleteServerWideTaskOperation, ServerWideTask,
    ServerWideTaskResponse, ToggleServerWideTaskStateCommand, ToggleServerWideTaskStateOperation,
};
pub(crate) use tasks::{parse_single_task, parse_tasks, tasks_url};

/// Port of `ServerWideExternalReplicationResponse`.
pub type ServerWideExternalReplicationResponse = ServerWideTaskResponse;
