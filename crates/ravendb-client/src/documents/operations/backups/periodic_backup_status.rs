//! Port of `Raven.Client/Documents/Operations/Backups/PeriodicBackupStatus.cs`
//! (`PeriodicBackupStatus` and `Error`).
//!
//! Not ported: `UpdateJson`, `Prefix` and the storage-key helpers, which the server uses.

use super::{
    BackupType, LastRaftIndex, LocalBackup, UploadToAzure, UploadToFtp, UploadToGlacier,
    UploadToGoogleCloud, UploadToS3,
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

/// Port of `PeriodicBackupStatus`: the last run of a periodic backup task (or of a one-time
/// backup), as [`GetPeriodicBackupStatusOperation`](super::GetPeriodicBackupStatusOperation)
/// reads it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PeriodicBackupStatus {
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `BackupType`.
    #[serde(default)]
    pub backup_type: BackupType,
    /// Port of `IsFull`: whether the last backup was a full one.
    #[serde(default)]
    pub is_full: bool,
    /// Port of `NodeTag`: the node that ran it.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `DelayUntil`: the backup was delayed until then.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub delay_until: Option<DateTime<Utc>>,
    /// Port of `OriginalBackupTime`: when the delayed backup was due.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub original_backup_time: Option<DateTime<Utc>>,
    /// Port of `LastFullBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_full_backup: Option<DateTime<Utc>>,
    /// Port of `LastIncrementalBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_incremental_backup: Option<DateTime<Utc>>,
    /// Port of `LastFullBackupInternal`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_full_backup_internal: Option<DateTime<Utc>>,
    /// Port of `LastIncrementalBackupInternal`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_incremental_backup_internal: Option<DateTime<Utc>>,
    /// Port of `LocalBackup`.
    #[serde(default)]
    pub local_backup: Option<LocalBackup>,
    /// Port of `UploadToS3`.
    #[serde(default, rename = "UploadToS3")]
    pub upload_to_s3: Option<UploadToS3>,
    /// Port of `UploadToGlacier`.
    #[serde(default)]
    pub upload_to_glacier: Option<UploadToGlacier>,
    /// Port of `UploadToAzure`.
    #[serde(default)]
    pub upload_to_azure: Option<UploadToAzure>,
    /// Port of `UploadToGoogleCloud`.
    #[serde(default)]
    pub upload_to_google_cloud: Option<UploadToGoogleCloud>,
    /// Port of `UploadToFtp`.
    #[serde(default)]
    pub upload_to_ftp: Option<UploadToFtp>,
    /// Port of `LastEtag`: the last document etag the backup included.
    #[serde(default)]
    pub last_etag: Option<i64>,
    /// Port of `LastRaftIndex`.
    #[serde(default)]
    pub last_raft_index: Option<LastRaftIndex>,
    /// Port of `FolderName`: the backup's folder under the destination.
    #[serde(default)]
    pub folder_name: Option<String>,
    /// Port of `DurationInMs`.
    #[serde(default)]
    pub duration_in_ms: Option<i64>,
    /// Port of `LocalRetentionDurationInMs`.
    #[serde(default)]
    pub local_retention_duration_in_ms: Option<i64>,
    /// Port of `Version`.
    #[serde(default)]
    pub version: i64,
    /// Port of `Error`: why the last backup failed.
    #[serde(default)]
    pub error: Option<BackupStatusError>,
    /// Port of `LastOperationId`: the operation of the last backup.
    #[serde(default)]
    pub last_operation_id: Option<i64>,
    /// Port of `LastDatabaseChangeVector`.
    #[serde(default)]
    pub last_database_change_vector: Option<String>,
    /// Port of `IsEncrypted`.
    #[serde(default)]
    pub is_encrypted: bool,
}

impl PeriodicBackupStatus {
    /// Port of `EndTime`: when the last backup finished.
    pub fn end_time(&self) -> Option<DateTime<Utc>> {
        let start = if self.is_full {
            self.last_full_backup_internal
        } else {
            self.last_incremental_backup_internal
        };
        start.map(|start| start + TimeDelta::milliseconds(self.duration_in_ms.unwrap_or(0)))
    }
}

/// Port of `Raven.Client.Documents.Operations.Backups.Error` (renamed so it doesn't read as
/// the crate's [`Error`](crate::Error)): why a backup failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupStatusError {
    /// Port of `Exception`: the server's exception text.
    #[serde(default)]
    pub exception: Option<String>,
    /// Port of `At`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub at: Option<DateTime<Utc>>,
}
