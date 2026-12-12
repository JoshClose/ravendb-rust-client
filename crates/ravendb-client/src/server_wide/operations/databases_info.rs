//! Port of `Raven.Client/ServerWide/Operations/DatabasesInfo.cs`: what the server reports
//! about its databases (`DatabasesInfo`, `DatabaseInfo`, `DatabaseState`, `BackupInfo`,
//! `MountPointUsage`, `DiskSpaceResult`, `IoStatsResult`, `NodesTopology`,
//! `DatabaseGroupNodeStatus`, `NodeId`).
//!
//! Read-only DTOs (the client has no operation returning them; the Studio endpoints do),
//! except [`NodeId`], which the ongoing-task information also uses (and writes, as C#'s
//! `ToJson` does).

use crate::documents::indexes::IndexRunningStatus;
use crate::documents::operations::backups::BackupTaskType;
use crate::documents::operations::configuration::StudioEnvironment;
use crate::server_wide::{DatabaseLockMode, DatabasePromotionStatus, DeletionInProgressStatus};
use crate::util::Size;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

/// Port of `DatabasesInfo`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabasesInfo {
    /// Port of `Databases`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub databases: Vec<DatabaseInfo>,
}

/// Port of `BackupInfo`: the backups of a database.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupInfo {
    /// Port of `LastBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_backup: Option<DateTime<Utc>>,
    /// Port of `IntervalUntilNextBackupInSec`.
    #[serde(default)]
    pub interval_until_next_backup_in_sec: f64,
    /// Port of `BackupTaskType`.
    #[serde(default)]
    pub backup_task_type: BackupTaskType,
    /// Port of `Destinations`.
    #[serde(default)]
    pub destinations: Option<Vec<String>>,
}

/// Port of `DatabaseState` and its subclass `DatabaseInfo`: the state of a database on a
/// node.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseInfo {
    /// Port of `DatabaseState.Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `DatabaseState.TotalSize`.
    #[serde(default)]
    pub total_size: Option<Size>,
    /// Port of `DatabaseState.TempBuffersSize`.
    #[serde(default)]
    pub temp_buffers_size: Option<Size>,
    /// Port of `DatabaseState.UpTime`.
    #[serde(default, with = "crate::serde::time_span::option")]
    pub up_time: Option<Duration>,
    /// Port of `DatabaseState.BackupInfo`.
    #[serde(default)]
    pub backup_info: Option<BackupInfo>,
    /// Port of `DatabaseState.DocumentsCount`.
    #[serde(default)]
    pub documents_count: Option<i64>,
    /// Port of `DatabaseState.Alerts`.
    #[serde(default)]
    pub alerts: Option<i64>,
    /// Port of `DatabaseState.PerformanceHints`.
    #[serde(default)]
    pub performance_hints: Option<i64>,
    /// Port of `DatabaseState.LoadError`.
    #[serde(default)]
    pub load_error: Option<String>,
    /// Port of `DatabaseState.IndexingErrors`.
    #[serde(default)]
    pub indexing_errors: Option<i64>,
    /// Port of `DatabaseState.IndexingStatus` (optional since RavenDB 7.2).
    #[serde(default)]
    pub indexing_status: Option<IndexRunningStatus>,
    /// Port of `DatabaseState.TasksErrors` (RavenDB 7.2): the number of ongoing tasks in
    /// error.
    #[serde(default)]
    pub tasks_errors: Option<i64>,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `LockMode`.
    #[serde(default)]
    pub lock_mode: DatabaseLockMode,
    /// Port of `IsAdmin`.
    #[serde(default)]
    pub is_admin: bool,
    /// Port of `IsEncrypted`.
    #[serde(default)]
    pub is_encrypted: bool,
    /// Port of `RejectClients`.
    #[serde(default)]
    pub reject_clients: bool,
    /// Port of `HasRevisionsConfiguration`.
    #[serde(default)]
    pub has_revisions_configuration: bool,
    /// Port of `HasExpirationConfiguration`.
    #[serde(default)]
    pub has_expiration_configuration: bool,
    /// Port of `HasRefreshConfiguration`.
    #[serde(default)]
    pub has_refresh_configuration: bool,
    /// Port of `HasDataArchivalConfiguration`.
    #[serde(default)]
    pub has_data_archival_configuration: bool,
    /// Port of `IndexesCount`.
    #[serde(default)]
    pub indexes_count: Option<i32>,
    /// Port of `NodesTopology`.
    #[serde(default)]
    pub nodes_topology: Option<NodesTopology>,
    /// Port of `ReplicationFactor`.
    #[serde(default)]
    pub replication_factor: i32,
    /// Port of `DynamicNodesDistribution`.
    #[serde(default)]
    pub dynamic_nodes_distribution: bool,
    /// Port of `DeletionInProgress`: by node tag.
    #[serde(default)]
    pub deletion_in_progress: Option<HashMap<String, DeletionInProgressStatus>>,
    /// Port of `Environment`.
    #[serde(default)]
    pub environment: StudioEnvironment,
}

/// Port of `MountPointUsage`: a disk used by the server.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct MountPointUsage {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Type`.
    #[serde(default)]
    pub r#type: Option<String>,
    /// Port of `DiskSpaceResult`.
    #[serde(default)]
    pub disk_space_result: Option<DiskSpaceResult>,
    /// Port of `IoStatsResult`.
    #[serde(default)]
    pub io_stats_result: Option<IoStatsResult>,
    /// Port of `UsedSpace`.
    #[serde(default)]
    pub used_space: i64,
    /// Port of `UsedSpaceByTempBuffers`.
    #[serde(default)]
    pub used_space_by_temp_buffers: i64,
}

/// Port of `DiskSpaceResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DiskSpaceResult {
    /// Port of `DriveName`.
    #[serde(default)]
    pub drive_name: Option<String>,
    /// Port of `VolumeLabel`.
    #[serde(default)]
    pub volume_label: Option<String>,
    /// Port of `TotalFreeSpaceInBytes`.
    #[serde(default)]
    pub total_free_space_in_bytes: i64,
    /// Port of `TotalSizeInBytes`.
    #[serde(default)]
    pub total_size_in_bytes: i64,
}

/// Port of `IoStatsResult`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IoStatsResult {
    /// Port of `IoReadOperations`.
    #[serde(default)]
    pub io_read_operations: f64,
    /// Port of `IoWriteOperations`.
    #[serde(default)]
    pub io_write_operations: f64,
    /// Port of `ReadThroughputInKb`.
    #[serde(default)]
    pub read_throughput_in_kb: i64,
    /// Port of `WriteThroughputInKb`.
    #[serde(default)]
    pub write_throughput_in_kb: i64,
    /// Port of `QueueLength`.
    #[serde(default)]
    pub queue_length: Option<i64>,
}

/// Port of `NodesTopology`: the nodes of a database group, with their URLs and status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NodesTopology {
    /// Port of `Members`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub members: Vec<NodeId>,
    /// Port of `Promotables`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub promotables: Vec<NodeId>,
    /// Port of `Rehabs`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub rehabs: Vec<NodeId>,
    /// Port of `Status`: by node tag.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub status: HashMap<String, DatabaseGroupNodeStatus>,
    /// Port of `PriorityOrder`.
    #[serde(default)]
    pub priority_order: Option<Vec<String>>,
    /// Port of `DynamicNodesDistribution`.
    #[serde(default)]
    pub dynamic_nodes_distribution: bool,
}

/// Port of `DatabaseGroupNodeStatus`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseGroupNodeStatus {
    /// Port of `LastStatus`.
    #[serde(default)]
    pub last_status: DatabasePromotionStatus,
    /// Port of `LastError`.
    #[serde(default)]
    pub last_error: Option<String>,
}

/// Port of `NodeId`: a node of the cluster, as the server reports the members of a database
/// group or the node responsible for an ongoing task.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_studio_databases_response() {
        let info: DatabasesInfo = serde_json::from_str(
            r#"{"Databases":[{"Name":"db","TotalSize":{"HumaneSize":"1 MBytes","SizeInBytes":1048576},"TempBuffersSize":null,"UpTime":"1.02:03:04","BackupInfo":{"LastBackup":"2024-01-02T03:04:05.0000000Z","IntervalUntilNextBackupInSec":1.5,"BackupTaskType":"Periodic","Destinations":["Local"]},"Alerts":1,"PerformanceHints":0,"IndexingErrors":0,"DocumentsCount":5,"IndexingStatus":"Running","TasksErrors":2,"Disabled":false,"LockMode":"Unlock","IsAdmin":true,"IsEncrypted":false,"RejectClients":false,"HasRevisionsConfiguration":false,"HasExpirationConfiguration":false,"HasRefreshConfiguration":false,"HasDataArchivalConfiguration":false,"IndexesCount":2,"NodesTopology":{"Members":[{"NodeTag":"A","NodeUrl":"http://a","ResponsibleNode":null}],"Promotables":[],"Rehabs":[],"Status":{"A":{"LastStatus":"Ok","LastError":null}},"PriorityOrder":[],"DynamicNodesDistribution":false},"ReplicationFactor":1,"DynamicNodesDistribution":false,"DeletionInProgress":{},"Environment":"None"}]}"#,
        )
        .unwrap();
        let db = &info.databases[0];
        assert_eq!(db.total_size.unwrap().size_in_bytes, 1_048_576);
        assert_eq!(db.up_time, Some(Duration::from_secs(93_784)));
        assert_eq!(
            db.backup_info
                .as_ref()
                .unwrap()
                .interval_until_next_backup_in_sec,
            1.5
        );
        assert_eq!(
            db.backup_info.as_ref().unwrap().backup_task_type,
            BackupTaskType::Periodic
        );
        assert_eq!(db.indexing_status, Some(IndexRunningStatus::Running));
        assert_eq!(db.tasks_errors, Some(2));
        let topology = db.nodes_topology.as_ref().unwrap();
        assert_eq!(topology.members[0].node_tag.as_deref(), Some("A"));
        assert_eq!(
            topology.status["A"].last_status,
            DatabasePromotionStatus::Ok
        );
    }

    #[test]
    fn reads_mount_points() {
        let usage: MountPointUsage = serde_json::from_str(
            r#"{"Name":"/","Type":"ext4","UsedSpace":10,"UsedSpaceByTempBuffers":1,"DiskSpaceResult":{"DriveName":"/","VolumeLabel":"","TotalFreeSpaceInBytes":5,"TotalSizeInBytes":20},"IoStatsResult":{"IoReadOperations":1.5,"IoWriteOperations":2,"ReadThroughputInKb":3,"WriteThroughputInKb":4,"QueueLength":null}}"#,
        )
        .unwrap();
        assert_eq!(usage.disk_space_result.unwrap().total_size_in_bytes, 20);
        assert_eq!(usage.io_stats_result.unwrap().write_throughput_in_kb, 4);
    }
}
