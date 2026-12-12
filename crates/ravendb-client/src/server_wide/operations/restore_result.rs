//! Port of `Raven.Client/ServerWide/Operations/RestoreResult.cs` and `RestoreProgress.cs`.
//!
//! A restore started with [`RestoreBackupOperation`](super::RestoreBackupOperation) reports
//! them as [`OperationResult::Restore`] and [`OperationProgress::Restore`]. C#'s base classes
//! (`SmugglerResult`, `SmugglerProgress`) are the smuggler's result types, held with
//! `#[serde(flatten)]`.

use crate::documents::operations::{OperationProgress, OperationResult};
use crate::documents::smuggler::{Counts, FileCounts, SmugglerProgress, SmugglerResult};
use serde::Deserialize;

/// Port of `RestoreResult`: what a finished restore reports.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::OperationResult;
/// use ravendb_client::documents::operations::backups::RestoreBackupConfiguration;
/// use ravendb_client::server_wide::operations::RestoreBackupOperation;
///
/// let configuration = RestoreBackupConfiguration::new("Northwind-restored", "/backups/northwind");
/// let operation = store
///     .maintenance()
///     .server()
///     .start(RestoreBackupOperation::new(configuration))
///     .await?;
/// if let Some(OperationResult::Restore(result)) = operation.wait_for_completion().await? {
///     println!(
///         "restored {} documents into {:?}",
///         result.smuggler.documents.read_count, result.data_directory
///     );
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreResult {
    /// The properties of the base class, `SmugglerResult` (`Documents`, `Indexes`,
    /// `Messages`, `Elapsed`, …).
    #[serde(flatten)]
    pub smuggler: SmugglerResult,
    /// Port of `DataDirectory`: where the restored database's data lives on the server.
    #[serde(default)]
    pub data_directory: Option<String>,
    /// Port of `JournalStoragePath`.
    #[serde(default)]
    pub journal_storage_path: Option<String>,
    /// Port of `SnapshotRestore`: the restore of a snapshot (skipped for a logical backup).
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub snapshot_restore: Counts,
    /// Port of `Files`: which backup file is being restored, of how many.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub files: FileCounts,
}

impl RestoreResult {
    /// The .NET type the server tags the result with.
    pub const TYPE_NAME: &'static str = "Raven.Client.ServerWide.Operations.RestoreResult";

    /// Reads the result of a finished restore; `None` when `result` isn't a `RestoreResult`.
    /// The same as matching [`OperationResult::Restore`].
    pub fn from_operation_result(result: &OperationResult) -> Option<Self> {
        match result {
            OperationResult::Restore(result) => Some((**result).clone()),
            _ => None,
        }
    }
}

/// Port of `RestoreProgress`: how far a running restore got.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreProgress {
    /// The properties of the base class, `SmugglerProgress` (`Documents`, `Message`, …).
    #[serde(flatten)]
    pub smuggler: SmugglerProgress,
    /// Port of `SnapshotRestore`.
    #[serde(default)]
    pub snapshot_restore: Option<Counts>,
    /// Port of `Files`.
    #[serde(default)]
    pub files: Option<FileCounts>,
}

impl RestoreProgress {
    /// The .NET type the server tags the progress with.
    pub const TYPE_NAME: &'static str = "Raven.Client.ServerWide.Operations.RestoreProgress";

    /// Reads the progress of a running restore; `None` when `progress` isn't a
    /// `RestoreProgress`. The same as matching [`OperationProgress::Restore`].
    pub fn from_operation_progress(progress: &OperationProgress) -> Option<Self> {
        match progress {
            OperationProgress::Restore(progress) => Some((**progress).clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A restore's result shaped as a 6.2.24 server reports it, with most smuggler counts left
    /// out. The server fills `DataDirectory` when the restore configuration names one.
    const RESTORE_RESULT: &str = r#"{"$type":"Raven.Client.ServerWide.Operations.RestoreResult, Raven.Client","DataDirectory":"/var/lib/ravendb/data/Databases/db_restored","JournalStoragePath":null,"SnapshotRestore":{"StartTime":null,"Processed":false,"ReadCount":0,"Skipped":true,"ErroredCount":0,"SizeInBytes":0},"Files":{"CurrentFileName":"2026-12-11-23-59-39.ravendb-full-backup","CurrentFile":1,"FileCount":1},"DatabaseRecord":{"StartTime":"2026-12-11T23:59:41.0000000Z","Processed":true,"ReadCount":1,"Skipped":false,"ErroredCount":0,"SizeInBytes":0},"Documents":{"Processed":true,"ReadCount":2,"Skipped":false,"ErroredCount":0,"SizeInBytes":120,"LastEtag":2,"SkippedCount":0,"Attachments":{"Processed":true,"ReadCount":0}},"Messages":["[23:59:41 INFO] Restoring database","[23:59:41 INFO] Done"],"Elapsed":"00:00:01.5000000"}"#;

    #[test]
    fn reads_a_restore_result() {
        let result: OperationResult = serde_json::from_str(RESTORE_RESULT).unwrap();
        assert!(matches!(result, OperationResult::Restore(_)));
        let restore = RestoreResult::from_operation_result(&result).unwrap();
        assert_eq!(
            restore.data_directory.as_deref(),
            Some("/var/lib/ravendb/data/Databases/db_restored")
        );
        assert_eq!(restore.journal_storage_path, None);
        assert!(restore.snapshot_restore.skipped);
        assert_eq!(restore.files.file_count, 1);
        assert_eq!(restore.files.current_file, 1);
        assert_eq!(
            restore.files.current_file_name.as_deref(),
            Some("2026-12-11-23-59-39.ravendb-full-backup")
        );
        assert_eq!(restore.smuggler.documents.read_count, 2);
        assert_eq!(restore.smuggler.messages.len(), 2);
        assert_eq!(
            restore.smuggler.elapsed,
            std::time::Duration::from_millis(1500)
        );
        assert_eq!(result.as_smuggler(), Some(&restore.smuggler));
        assert!(result.message().is_none());
    }

    #[test]
    fn reads_a_restore_progress() {
        let json = r#"{"$type":"Raven.Client.ServerWide.Operations.RestoreProgress, Raven.Client","Message":"Restoring documents","SnapshotRestore":null,"Files":{"CurrentFileName":"a.ravendb-incremental-backup","CurrentFile":2,"FileCount":3},"Documents":{"ReadCount":10}}"#;
        let progress: OperationProgress = serde_json::from_str(json).unwrap();
        assert!(matches!(progress, OperationProgress::Restore(_)));
        let restore = RestoreProgress::from_operation_progress(&progress).unwrap();
        assert_eq!(
            restore.smuggler.message.as_deref(),
            Some("Restoring documents")
        );
        assert_eq!(restore.smuggler.documents.read_count, 10);
        assert_eq!(restore.snapshot_restore, None);
        let files = restore.files.unwrap();
        assert_eq!((files.current_file, files.file_count), (2, 3));
        // A progress of another type is not a restore's.
        let other: OperationProgress = serde_json::from_str(
            r#"{"$type":"Raven.Client.Documents.Operations.DeterminateProgress, Raven.Client","Processed":1,"Total":2}"#,
        )
        .unwrap();
        assert!(RestoreProgress::from_operation_progress(&other).is_none());
    }
}
