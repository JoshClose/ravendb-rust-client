//! Port of `Raven.Client.Documents.Operations.OngoingTasks`: reading, enabling, disabling and
//! deleting the ongoing tasks of a database (replication, ETL, backups, subscriptions, pull
//! replication and queue sinks).

mod delete;
mod task_info;
mod toggle_state;

pub use delete::{DeleteOngoingTaskCommand, DeleteOngoingTaskOperation};
pub use task_info::{
    ModifyOngoingTaskResult, NextBackup, NodeId, OngoingTaskCommon, OngoingTaskConnectionStatus,
    OngoingTaskPullReplicationAsHub, OngoingTaskReplication, OngoingTaskState,
    OngoingTaskSubscription, OngoingTaskType, RunningBackup,
};
pub use toggle_state::{ToggleOngoingTaskStateOperation, ToggleTaskStateCommand};

#[cfg(test)]
mod fixture_tests;
