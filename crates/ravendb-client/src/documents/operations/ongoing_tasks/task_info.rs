//! Port of `Raven.Client/Documents/Operations/OngoingTasks/GetTaskInfoResult.cs`: the
//! information the server reports about an ongoing task, by task type.
//!
//! C#'s abstract `OngoingTask` and its subclasses become the [`OngoingTask`] enum, with one
//! struct per task type; the properties every task has are in [`OngoingTaskCommon`], which
//! each struct flattens and dereferences to. C#'s `ToJson` methods (used by the server) are
//! the `Serialize` impls; their property order is kept.

use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Deref;
use std::time::Duration;

server_enum! {
    /// Port of `OngoingTaskType`.
    pub enum OngoingTaskType {
        /// `Replication`: external replication.
        Replication,
        /// `RavenEtl`.
        RavenEtl,
        /// `SqlEtl`.
        SqlEtl,
        /// `OlapEtl`.
        OlapEtl,
        /// `ElasticSearchEtl`.
        ElasticSearchEtl,
        /// `QueueEtl`.
        QueueEtl,
        /// `Backup`: a periodic backup.
        Backup,
        /// `Subscription`: a data subscription.
        Subscription,
        /// `PullReplicationAsHub`.
        PullReplicationAsHub,
        /// `PullReplicationAsSink`.
        PullReplicationAsSink,
        /// `QueueSink`.
        QueueSink,
    }
}

server_enum! {
    /// Port of `OngoingTaskState`.
    pub enum OngoingTaskState {
        /// `None`.
        None,
        /// `Enabled`.
        Enabled,
        /// `Disabled`.
        Disabled,
        /// `PartiallyEnabled`: some of the task's scripts are disabled.
        PartiallyEnabled,
    }
}

server_enum! {
    /// Port of `OngoingTaskConnectionStatus`.
    pub enum OngoingTaskConnectionStatus {
        /// `None`.
        None,
        /// `Active`.
        Active,
        /// `NotActive`.
        NotActive,
        /// `Reconnect`.
        Reconnect,
        /// `NotOnThisNode`: another node runs the task.
        NotOnThisNode,
    }
}

/// Port of `Raven.Client.ServerWide.Operations.NodeId` (in `DatabasesInfo.cs`): a node of the
/// cluster, as the server reports the node responsible for a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NodeId {
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `NodeUrl`.
    #[serde(default)]
    pub node_url: Option<String>,
    /// Port of `ResponsibleNode`.
    #[serde(default)]
    pub responsible_node: Option<String>,
}

/// The properties of C#'s abstract `OngoingTask`, which every task type has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskCommon {
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `TaskType`.
    #[serde(default)]
    pub task_type: OngoingTaskType,
    /// Port of `ResponsibleNode`: the node running the task.
    #[serde(default)]
    pub responsible_node: Option<NodeId>,
    /// Port of `TaskState`.
    #[serde(default)]
    pub task_state: OngoingTaskState,
    /// Port of `TaskConnectionStatus`.
    #[serde(default)]
    pub task_connection_status: OngoingTaskConnectionStatus,
    /// Port of `TaskName`.
    #[serde(default)]
    pub task_name: Option<String>,
    /// Port of `MentorNode`: the node the task prefers.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`: whether the task stays on its mentor node.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `Error`.
    #[serde(default)]
    pub error: Option<String>,
}

/// Implements `Deref<Target = OngoingTaskCommon>` for task structs that flatten `common`.
macro_rules! deref_common {
    ($($name:ident),+) => {
        $(impl Deref for $name {
            type Target = OngoingTaskCommon;

            fn deref(&self) -> &OngoingTaskCommon {
                &self.common
            }
        })+
    };
}

/// Port of `OngoingTaskSubscription`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskSubscription {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `Query`: the subscription's RQL.
    #[serde(default)]
    pub query: Option<String>,
    /// Port of `SubscriptionName`.
    #[serde(default)]
    pub subscription_name: Option<String>,
    /// Port of `SubscriptionId`.
    #[serde(default)]
    pub subscription_id: i64,
    /// Port of `ArchivedDataProcessingBehavior` (`ExcludeArchived`, `IncludeArchived`,
    /// `ArchivedOnly`; the enum is ported with `Documents.DataArchival`).
    #[serde(default)]
    pub archived_data_processing_behavior: Option<String>,
    /// Port of `ChangeVectorForNextBatchStartingPoint`.
    #[serde(default)]
    pub change_vector_for_next_batch_starting_point: Option<String>,
    /// Port of `ChangeVectorForNextBatchStartingPointPerShard`.
    #[serde(default)]
    pub change_vector_for_next_batch_starting_point_per_shard: Option<HashMap<String, String>>,
    /// Port of `LastBatchAckTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_batch_ack_time: Option<DateTime<Utc>>,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `LastClientConnectionTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_client_connection_time: Option<DateTime<Utc>>,
}

/// Port of `OngoingTaskReplication`: an external replication task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskReplication {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `FromToString`.
    #[serde(default)]
    pub from_to_string: Option<String>,
    /// Port of `DestinationUrl`.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `TopologyDiscoveryUrls`.
    #[serde(default)]
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `DelayReplicationFor`.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `LastAcceptedChangeVectorFromDestination`.
    #[serde(default)]
    pub last_accepted_change_vector_from_destination: Option<String>,
    /// Port of `SourceDatabaseChangeVector`.
    #[serde(default)]
    pub source_database_change_vector: Option<String>,
    /// Port of `LastSentEtag`.
    #[serde(default)]
    pub last_sent_etag: i64,
    /// Port of `LastDatabaseEtag`.
    #[serde(default)]
    pub last_database_etag: i64,
}

/// Port of `OngoingTaskPullReplicationAsHub`: a sink connected to a hub defined on this
/// database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskPullReplicationAsHub {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `FromToString`.
    #[serde(default)]
    pub from_to_string: Option<String>,
    /// Port of `DestinationUrl`.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `DelayReplicationFor`.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `HandlerId`.
    #[serde(default)]
    pub handler_id: Option<String>,
    /// Port of `LastAcceptedChangeVectorFromDestination`.
    #[serde(default)]
    pub last_accepted_change_vector_from_destination: Option<String>,
    /// Port of `SourceDatabaseChangeVector`.
    #[serde(default)]
    pub source_database_change_vector: Option<String>,
    /// Port of `LastSentEtag`.
    #[serde(default)]
    pub last_sent_etag: i64,
    /// Port of `LastDatabaseEtag`.
    #[serde(default)]
    pub last_database_etag: i64,
}

deref_common!(
    OngoingTaskSubscription,
    OngoingTaskReplication,
    OngoingTaskPullReplicationAsHub
);

/// Port of `ModifyOngoingTaskResult`: what the server returns when a task is added, changed,
/// toggled or deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ModifyOngoingTaskResult {
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Port of `ResponsibleNode`: the node that runs the task.
    #[serde(default)]
    pub responsible_node: Option<String>,
}

/// Port of `RunningBackup`: a backup that is running now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RunningBackup {
    /// Port of `StartTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub start_time: Option<DateTime<Utc>>,
    /// Port of `IsFull`.
    #[serde(default)]
    pub is_full: bool,
    /// Port of `RunningBackupTaskId`.
    #[serde(default)]
    pub running_backup_task_id: i64,
}

/// Port of `NextBackup`: when a periodic backup runs next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NextBackup {
    /// Port of `TimeSpan`: the time left until the backup. A `TimeDelta` because the server
    /// can report an overdue backup with a negative value.
    #[serde(default, with = "signed_time_span")]
    pub time_span: chrono::TimeDelta,
    /// Port of `DateTime`: when the backup runs.
    #[serde(with = "crate::serde::date_time")]
    pub date_time: DateTime<Utc>,
    /// Port of `IsFull`.
    #[serde(default)]
    pub is_full: bool,
    /// Port of `OriginalBackupTime`: the time the backup was due before it was delayed.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub original_backup_time: Option<DateTime<Utc>>,
}

/// A .NET `TimeSpan` that may be negative, as a `chrono::TimeDelta` (`-` followed by the
/// constant format).
pub(crate) mod signed_time_span {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub(crate) fn serialize<S: Serializer>(
        value: &chrono::TimeDelta,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let magnitude = value.abs().to_std().unwrap_or(Duration::ZERO);
        let text = crate::serde::format_time_span(&magnitude);
        if *value < chrono::TimeDelta::zero() {
            serializer.serialize_str(&format!("-{text}"))
        } else {
            serializer.serialize_str(&text)
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::TimeDelta, D::Error> {
        let text = String::deserialize(deserializer)?;
        let trimmed = text.trim();
        let (negative, magnitude) = match trimmed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, trimmed),
        };
        let duration =
            crate::serde::parse_time_span(magnitude).map_err(serde::de::Error::custom)?;
        let delta = chrono::TimeDelta::from_std(duration).map_err(serde::de::Error::custom)?;
        Ok(if negative { -delta } else { delta })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_replication_task() {
        let json = r#"{"TaskId":7,"TaskType":"Replication","ResponsibleNode":{"NodeTag":"A","NodeUrl":"http://127.0.0.1:8080","ResponsibleNode":null},"TaskState":"Enabled","TaskConnectionStatus":"Active","TaskName":"to-b","MentorNode":null,"PinToMentorNode":false,"Error":null,"FromToString":"x","DestinationUrl":"http://b:8080","TopologyDiscoveryUrls":["http://b:8080"],"DestinationDatabase":"b","ConnectionStringName":"cs","DelayReplicationFor":"00:05:00","LastAcceptedChangeVectorFromDestination":null,"SourceDatabaseChangeVector":"A:1-x","LastSentEtag":3,"LastDatabaseEtag":4,"Later":true}"#;
        let task: OngoingTaskReplication = serde_json::from_str(json).unwrap();
        assert_eq!(task.task_id, 7);
        assert_eq!(task.task_type, OngoingTaskType::Replication);
        assert_eq!(task.task_state, OngoingTaskState::Enabled);
        assert_eq!(
            task.task_connection_status,
            OngoingTaskConnectionStatus::Active
        );
        assert_eq!(
            task.responsible_node.as_ref().unwrap().node_tag.as_deref(),
            Some("A")
        );
        assert_eq!(task.delay_replication_for, Duration::from_secs(300));
        assert_eq!(task.last_database_etag, 4);
        // Serialization keeps C#'s ToJson order and writes nulls.
        let written = serde_json::to_string(&task).unwrap();
        assert!(
            written.starts_with(
                r#"{"TaskId":7,"TaskType":"Replication","ResponsibleNode":{"NodeTag":"A""#
            ),
            "{written}"
        );
        assert!(
            written.ends_with(r#""LastSentEtag":3,"LastDatabaseEtag":4}"#),
            "{written}"
        );
    }

    #[test]
    fn next_backup_time_spans_can_be_negative() {
        let json = r#"{"TimeSpan":"-00:00:01.5000000","DateTime":"2026-12-11T10:15:30.0000000Z","IsFull":true,"OriginalBackupTime":null}"#;
        let next: NextBackup = serde_json::from_str(json).unwrap();
        assert_eq!(next.time_span, -chrono::TimeDelta::milliseconds(1500));
        assert!(next.is_full);
        assert_eq!(serde_json::to_string(&next).unwrap(), json);
        let next: NextBackup = serde_json::from_str(
            r#"{"TimeSpan":"1.02:03:04","DateTime":"2026-12-11T10:15:30Z","IsFull":false}"#,
        )
        .unwrap();
        assert_eq!(
            next.time_span,
            chrono::TimeDelta::seconds(86_400 + 2 * 3600 + 3 * 60 + 4)
        );
    }

    #[test]
    fn reads_a_modify_result() {
        let result: ModifyOngoingTaskResult =
            serde_json::from_str(r#"{"TaskId":5,"RaftCommandIndex":12,"ResponsibleNode":"A"}"#)
                .unwrap();
        assert_eq!(result.task_id, 5);
        assert_eq!(result.raft_command_index, 12);
        assert_eq!(result.responsible_node.as_deref(), Some("A"));
    }
}
