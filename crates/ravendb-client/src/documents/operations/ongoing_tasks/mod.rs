//! Port of `Raven.Client.Documents.Operations.OngoingTasks`: reading, enabling, disabling and
//! deleting the ongoing tasks of a database (replication, ETL, backups, subscriptions, pull
//! replication and queue sinks).
//!
//! | C# | Rust |
//! |---|---|
//! | `GetOngoingTaskInfoOperation` | [`GetOngoingTaskInfoOperation`] |
//! | `GetPullReplicationTasksInfoOperation` | [`GetPullReplicationTasksInfoOperation`] |
//! | `ToggleOngoingTaskStateOperation` | [`ToggleOngoingTaskStateOperation`] |
//! | `DeleteOngoingTaskOperation` | [`DeleteOngoingTaskOperation`] |
//! | `OngoingTask` and its subclasses | [`OngoingTask`] and one struct per task type |

mod delete;
mod get_info;
mod get_pull_replication_hub_tasks_info;
mod task_info;
mod toggle_state;

pub use delete::{DeleteOngoingTaskCommand, DeleteOngoingTaskOperation};
pub use get_info::{GetOngoingTaskInfoCommand, GetOngoingTaskInfoOperation};
pub use get_pull_replication_hub_tasks_info::{
    GetPullReplicationTasksInfoCommand, GetPullReplicationTasksInfoOperation,
};
pub use task_info::{
    ModifyOngoingTaskResult, NextBackup, OngoingTask, OngoingTaskBackup,
    OngoingTaskCdcSink, OngoingTaskCommon, OngoingTaskConnectionStatus,
    OngoingTaskElasticSearchEtl, OngoingTaskEmbeddingsGeneration, OngoingTaskGenAi,
    OngoingTaskOlapEtl, OngoingTaskPullReplicationAsHub, OngoingTaskPullReplicationAsSink,
    OngoingTaskQueueEtl, OngoingTaskQueueSink, OngoingTaskRavenEtl, OngoingTaskReplication,
    OngoingTaskSnowflakeEtl, OngoingTaskSqlEtl, OngoingTaskState, OngoingTaskSubscription,
    OngoingTaskType, RunningBackup,
};
pub use toggle_state::{ToggleOngoingTaskStateOperation, ToggleTaskStateCommand};

/// The node responsible for a task ([`OngoingTaskCommon::responsible_node`]): C#'s
/// `Raven.Client.ServerWide.Operations.NodeId`, re-exported from
/// [`server_wide::operations`](crate::server_wide::operations).
pub use crate::server_wide::operations::NodeId;

#[cfg(test)]
mod fixture_tests;
