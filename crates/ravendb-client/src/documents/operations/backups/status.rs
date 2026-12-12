//! Port of `Raven.Client/Documents/Operations/Backups/BackupStatus.cs`: the state of each
//! destination of a backup, as the server reports it in
//! [`PeriodicBackupStatus`](super::PeriodicBackupStatus) and [`BackupResult`](super::BackupResult).
//!
//! C#'s abstract `BackupStatus` and `CloudUploadStatus` become fields repeated in
//! [`LocalBackup`] and [`CloudUploadStatus`]; C#'s five empty subclasses of
//! `CloudUploadStatus` (`UploadToS3`, …) are aliases of it. Not ported: `UpdateStats` and the
//! `UploadProgress` mutators, which only the server calls.

use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `UploadState`.
    pub enum UploadState {
        /// `PendingUpload`.
        PendingUpload,
        /// `Uploading`.
        Uploading,
        /// `PendingResponse`.
        PendingResponse,
        /// `Done`.
        Done,
        /// `Aborted`.
        Aborted,
    }
}

server_enum! {
    /// Port of `UploadType`.
    pub enum UploadType {
        /// `Regular`: one request.
        Regular,
        /// `Chunked`: a multipart upload.
        Chunked,
    }
}

/// Port of `LocalBackup`: the backup file on the server's disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LocalBackup {
    /// Port of `LastFullBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_full_backup: Option<DateTime<Utc>>,
    /// Port of `LastIncrementalBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_incremental_backup: Option<DateTime<Utc>>,
    /// Port of `FullBackupDurationInMs`.
    #[serde(default)]
    pub full_backup_duration_in_ms: Option<i64>,
    /// Port of `IncrementalBackupDurationInMs`.
    #[serde(default)]
    pub incremental_backup_duration_in_ms: Option<i64>,
    /// Port of `Exception`: why the last backup failed.
    #[serde(default)]
    pub exception: Option<String>,
    /// Port of `BackupDirectory`.
    #[serde(default)]
    pub backup_directory: Option<String>,
    /// Port of `FileName`.
    #[serde(default)]
    pub file_name: Option<String>,
    /// Port of `TempFolderUsed`: the backup went to the temporary folder (no local
    /// destination), to be uploaded and deleted.
    #[serde(default)]
    pub temp_folder_used: bool,
}

/// Port of `CloudUploadStatus`: the upload of a backup to a remote destination.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CloudUploadStatus {
    /// Port of `LastFullBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_full_backup: Option<DateTime<Utc>>,
    /// Port of `LastIncrementalBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_incremental_backup: Option<DateTime<Utc>>,
    /// Port of `FullBackupDurationInMs`.
    #[serde(default)]
    pub full_backup_duration_in_ms: Option<i64>,
    /// Port of `IncrementalBackupDurationInMs`.
    #[serde(default)]
    pub incremental_backup_duration_in_ms: Option<i64>,
    /// Port of `Exception`: why the last upload failed.
    #[serde(default)]
    pub exception: Option<String>,
    /// Port of `Skipped`: the destination isn't configured.
    #[serde(default)]
    pub skipped: bool,
    /// Port of `UploadProgress`.
    #[serde(default)]
    pub upload_progress: UploadProgress,
}

/// Port of `UploadToS3`.
pub type UploadToS3 = CloudUploadStatus;
/// Port of `UploadToGlacier`.
pub type UploadToGlacier = CloudUploadStatus;
/// Port of `UploadToAzure`.
pub type UploadToAzure = CloudUploadStatus;
/// Port of `UploadToGoogleCloud`.
pub type UploadToGoogleCloud = CloudUploadStatus;
/// Port of `UploadToFtp`.
pub type UploadToFtp = CloudUploadStatus;

/// Port of `UploadProgress`: how far an upload got.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct UploadProgress {
    /// Port of `UploadType`.
    #[serde(default)]
    pub upload_type: UploadType,
    /// Port of `UploadState`.
    #[serde(default)]
    pub upload_state: UploadState,
    /// Port of `UploadedInBytes`.
    #[serde(default)]
    pub uploaded_in_bytes: i64,
    /// Port of `TotalInBytes`.
    #[serde(default)]
    pub total_in_bytes: i64,
    /// Port of `BytesPutsPerSec`.
    #[serde(default)]
    pub bytes_puts_per_sec: f64,
    /// Port of `UploadTimeInMs`.
    #[serde(default)]
    pub upload_time_in_ms: i64,
}

/// Port of `LastRaftIndex`: the Raft index of the last cluster-wide changes a backup
/// included.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LastRaftIndex {
    /// Port of `LastEtag`.
    #[serde(default)]
    pub last_etag: Option<i64>,
    /// Port of `LastFullBackupEtag`.
    #[serde(default)]
    pub last_full_backup_etag: Option<i64>,
}
