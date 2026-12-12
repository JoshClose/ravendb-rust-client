//! Port of `Raven.Client/Documents/Operations/Backups/BackupResult.cs` (`BackupResult`,
//! `ShardedBackupResult`, `ShardNodeBackupResult`) and `BackupProgress.cs` (`BackupProgress`,
//! `ShardedBackupProgress`).
//!
//! The operation handle reports these as
//! [`OperationResult::Other`] and [`OperationProgress::Other`] (JSON with a `$type`); the
//! `from_operation_result` / `from_operation_progress` functions read them. C#'s base classes
//! (`SmugglerResult`, `SmugglerProgress`) belong to `Documents.Smuggler`, which is ported with
//! the smuggler: until then their properties (`Documents`, `Indexes`, `Messages`, `Elapsed`,
//! …) are kept as JSON in the `smuggler` field. Not ported: `CombineWith`, `Fill` and the
//! merge members, which the server uses to build sharded results.

use super::{
    LocalBackup, UploadToAzure, UploadToFtp, UploadToGlacier, UploadToGoogleCloud, UploadToS3,
};
use crate::documents::operations::{OperationProgress, OperationResult};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The .NET type name of a result or progress, without the assembly.
fn dotnet_type(value: &Value) -> Option<&str> {
    let full = value.get("$type")?.as_str()?;
    Some(full.split(',').next().unwrap_or(full).trim())
}

fn read_typed<T: DeserializeOwned>(value: &Value, type_name: &str) -> Option<T> {
    if dotnet_type(value) != Some(type_name) {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
}

/// Port of `BackupResult`: what a finished backup operation reports.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupResult {
    /// Port of `SnapshotBackup` (a `Counts` of `Documents.Smuggler`, kept as JSON until the
    /// smuggler is ported).
    #[serde(default)]
    pub snapshot_backup: Option<Value>,
    /// Port of `S3Backup`.
    #[serde(default, rename = "S3Backup")]
    pub s3_backup: UploadToS3,
    /// Port of `AzureBackup`.
    #[serde(default)]
    pub azure_backup: UploadToAzure,
    /// Port of `GoogleCloudBackup`.
    #[serde(default)]
    pub google_cloud_backup: UploadToGoogleCloud,
    /// Port of `GlacierBackup`.
    #[serde(default)]
    pub glacier_backup: UploadToGlacier,
    /// Port of `FtpBackup`.
    #[serde(default)]
    pub ftp_backup: UploadToFtp,
    /// Port of `LocalBackup`.
    #[serde(default)]
    pub local_backup: LocalBackup,
    /// The properties of the base class, `SmugglerResult` (`Documents`, `Indexes`,
    /// `Messages`, `Elapsed`, …), as the server sent them.
    #[serde(flatten)]
    pub smuggler: Map<String, Value>,
}

impl BackupResult {
    /// The .NET type the server tags the result with.
    pub const TYPE_NAME: &'static str = "Raven.Client.Documents.Operations.Backups.BackupResult";

    /// Reads the result of a finished backup operation; `None` when `result` isn't a
    /// `BackupResult`.
    pub fn from_operation_result(result: &OperationResult) -> Option<Self> {
        match result {
            OperationResult::Other(value) => read_typed(value, Self::TYPE_NAME),
            _ => None,
        }
    }

    /// Port of `SmugglerResult.Messages`: the log of the backup.
    pub fn messages(&self) -> Vec<&str> {
        self.smuggler
            .get("Messages")
            .and_then(Value::as_array)
            .map(|messages| messages.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

/// Port of `ShardedBackupResult`: the results of a backup of a sharded database, one per
/// shard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardedBackupResult {
    /// Port of `Results`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<ShardNodeBackupResult>,
}

impl ShardedBackupResult {
    /// The .NET type the server tags the result with.
    pub const TYPE_NAME: &'static str =
        "Raven.Client.Documents.Operations.Backups.ShardedBackupResult";

    /// Reads the result of a finished backup of a sharded database; `None` when `result`
    /// isn't a `ShardedBackupResult`.
    pub fn from_operation_result(result: &OperationResult) -> Option<Self> {
        match result {
            OperationResult::Other(value) => read_typed(value, Self::TYPE_NAME),
            _ => None,
        }
    }
}

/// Port of `ShardNodeBackupResult`: the backup result of one shard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardNodeBackupResult {
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `Result`.
    #[serde(default)]
    pub result: Option<BackupResult>,
}

/// Port of `BackupProgress`: how far a running backup operation got.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupProgress {
    /// Port of `SnapshotBackup` (a `Counts`, kept as JSON until the smuggler is ported).
    #[serde(default)]
    pub snapshot_backup: Option<Value>,
    /// Port of `S3Backup`.
    #[serde(default, rename = "S3Backup")]
    pub s3_backup: Option<UploadToS3>,
    /// Port of `AzureBackup`.
    #[serde(default)]
    pub azure_backup: Option<UploadToAzure>,
    /// Port of `GoogleCloudBackup`.
    #[serde(default)]
    pub google_cloud_backup: Option<UploadToGoogleCloud>,
    /// Port of `GlacierBackup`.
    #[serde(default)]
    pub glacier_backup: Option<UploadToGlacier>,
    /// Port of `FtpBackup`.
    #[serde(default)]
    pub ftp_backup: Option<UploadToFtp>,
    /// The properties of the base class, `SmugglerProgress`, as the server sent them.
    #[serde(flatten)]
    pub smuggler: Map<String, Value>,
}

impl BackupProgress {
    /// The .NET type the server tags the progress with.
    pub const TYPE_NAME: &'static str = "Raven.Client.Documents.Operations.Backups.BackupProgress";

    /// Reads the progress of a running backup operation; `None` when `progress` isn't a
    /// `BackupProgress`.
    pub fn from_operation_progress(progress: &OperationProgress) -> Option<Self> {
        match progress {
            OperationProgress::Other(value) => read_typed(value, Self::TYPE_NAME),
            _ => None,
        }
    }
}

/// Port of `ShardedBackupProgress`: the progress of one shard's backup.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardedBackupProgress {
    /// The properties of `BackupProgress`.
    #[serde(flatten)]
    pub progress: BackupProgress,
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
}

impl ShardedBackupProgress {
    /// The .NET type the server tags the progress with.
    pub const TYPE_NAME: &'static str =
        "Raven.Client.Documents.Operations.Backups.ShardedBackupProgress";

    /// Reads the progress of one shard's backup; `None` when `progress` isn't a
    /// `ShardedBackupProgress`.
    pub fn from_operation_progress(progress: &OperationProgress) -> Option<Self> {
        match progress {
            OperationProgress::Other(value) => read_typed(value, Self::TYPE_NAME),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-time backup's result, captured from a 6.2.24 server (shortened: most smuggler
    /// counts and the S3/Azure/Glacier/FTP uploads, which are as Google Cloud's, are left out).
    const BACKUP_RESULT: &str = r#"{"$type":"Raven.Client.Documents.Operations.Backups.BackupResult, Raven.Client","DatabaseRecord":{"StartTime":"2026-12-11T23:59:39.5132011Z","Processed":true,"ReadCount":1,"Skipped":false,"ErroredCount":0,"SizeInBytes":0},"Documents":{"StartTime":"2026-12-11T23:59:39.5285970Z","Processed":true,"ReadCount":1,"Skipped":false,"ErroredCount":0,"SizeInBytes":61,"LastEtag":1,"Attachments":{"StartTime":null,"Processed":true,"ReadCount":0,"Skipped":false,"ErroredCount":0,"SizeInBytes":0},"SkippedCount":0},"Messages":["[23:59:39 INFO] Started task: 'myBackup'","[23:59:39 INFO] Started a full backup"],"Elapsed":"00:00:00.2382558","SnapshotBackup":{"StartTime":null,"Processed":false,"ReadCount":0,"Skipped":true,"ErroredCount":0,"SizeInBytes":0},"GoogleCloudBackup":{"LastFullBackup":null,"LastIncrementalBackup":null,"FullBackupDurationInMs":null,"IncrementalBackupDurationInMs":null,"Exception":null,"Skipped":true,"UploadProgress":{"$type":"Raven.Client.Documents.Operations.Backups.UploadProgress, Raven.Client","UploadType":"Regular","UploadState":"PendingUpload","UploadedInBytes":0,"TotalInBytes":0,"BytesPutsPerSec":0.0,"UploadTimeInMs":10228}},"LocalBackup":{"LastFullBackup":null,"LastIncrementalBackup":null,"FullBackupDurationInMs":null,"IncrementalBackupDurationInMs":null,"Exception":null,"BackupDirectory":"2026-12-11-23-59-39.ravendb-cap-A-backup","FileName":"2026-12-11-23-59-39.ravendb-full-backup","TempFolderUsed":false}}"#;

    #[test]
    fn reads_a_backup_result() {
        let result: OperationResult = serde_json::from_str(BACKUP_RESULT).unwrap();
        let backup = BackupResult::from_operation_result(&result).unwrap();
        assert_eq!(
            backup.local_backup.backup_directory.as_deref(),
            Some("2026-12-11-23-59-39.ravendb-cap-A-backup")
        );
        assert_eq!(
            backup.local_backup.file_name.as_deref(),
            Some("2026-12-11-23-59-39.ravendb-full-backup")
        );
        assert!(backup.google_cloud_backup.skipped);
        assert_eq!(
            backup.google_cloud_backup.upload_progress.upload_time_in_ms,
            10228
        );
        assert_eq!(backup.messages().len(), 2);
        assert_eq!(backup.smuggler["Documents"]["ReadCount"], 1);
        assert!(!backup.smuggler.contains_key("LocalBackup"));
        assert!(backup.snapshot_backup.is_some());
        assert!(ShardedBackupResult::from_operation_result(&result).is_none());
    }

    #[test]
    fn reads_a_sharded_backup_result() {
        // Shape captured from a 6.2.24 server (each shard's result shortened).
        let json = r#"{"$type":"Raven.Client.Documents.Operations.Backups.ShardedBackupResult, Raven.Client","Results":[{"$type":"Raven.Client.Documents.Operations.Backups.ShardNodeBackupResult, Raven.Client","ShardNumber":0,"NodeTag":"A","Result":{"$type":"Raven.Client.Documents.Operations.Backups.BackupResult, Raven.Client","LocalBackup":{"BackupDirectory":"2026-12-12-00-00-17.ravendb-caps$0-A-backup","FileName":"2026-12-12-00-00-17.ravendb-full-backup","TempFolderUsed":false}}}]}"#;
        let result: OperationResult = serde_json::from_str(json).unwrap();
        assert!(BackupResult::from_operation_result(&result).is_none());
        let sharded = ShardedBackupResult::from_operation_result(&result).unwrap();
        assert_eq!(sharded.results.len(), 1);
        assert_eq!(sharded.results[0].node_tag.as_deref(), Some("A"));
        assert_eq!(
            sharded.results[0]
                .result
                .as_ref()
                .unwrap()
                .local_backup
                .backup_directory
                .as_deref(),
            Some("2026-12-12-00-00-17.ravendb-caps$0-A-backup")
        );
    }

    #[test]
    fn reads_a_backup_progress() {
        let json = r#"{"$type":"Raven.Client.Documents.Operations.Backups.BackupProgress, Raven.Client","SnapshotBackup":null,"S3Backup":{"Skipped":false,"UploadProgress":{"UploadType":"Chunked","UploadState":"Uploading","UploadedInBytes":10,"TotalInBytes":20,"BytesPutsPerSec":5.5,"UploadTimeInMs":2}},"Documents":{"ReadCount":3}}"#;
        let progress: OperationProgress = serde_json::from_str(json).unwrap();
        let backup = BackupProgress::from_operation_progress(&progress).unwrap();
        let s3 = backup.s3_backup.unwrap();
        assert_eq!(
            s3.upload_progress.upload_state,
            crate::documents::operations::backups::UploadState::Uploading
        );
        assert_eq!(s3.upload_progress.bytes_puts_per_sec, 5.5);
        assert_eq!(backup.smuggler["Documents"]["ReadCount"], 3);
        assert!(ShardedBackupProgress::from_operation_progress(&progress).is_none());
    }
}
