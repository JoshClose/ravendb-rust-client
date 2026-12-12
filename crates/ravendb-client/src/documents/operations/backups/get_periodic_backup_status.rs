//! Port of `Raven.Client/Documents/Operations/Backups/GetPeriodicBackupStatusOperation.cs`
//! (`GetPeriodicBackupStatusOperation`, `AbstractGetPeriodicBackupStatusOperationResult` and
//! `GetPeriodicBackupStatusOperationResult`).

use super::PeriodicBackupStatus;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::{Deserialize, Serialize};

/// Port of `GetPeriodicBackupStatusOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetPeriodicBackupStatusOperationResult {
    /// Port of the internal `IsSharded` (of `AbstractGetPeriodicBackupStatusOperationResult`).
    #[serde(default)]
    pub(crate) is_sharded: bool,
    /// Port of `Status`: `None` when the task hasn't run yet.
    #[serde(default)]
    pub status: Option<PeriodicBackupStatus>,
}

/// Reads the status of a periodic backup task (C#'s `GetPeriodicBackupStatusOperation`).
/// Fails for a sharded database: use
/// [`GetShardedPeriodicBackupStatusOperation`](super::sharding::GetShardedPeriodicBackupStatusOperation).
#[derive(Debug, Clone)]
pub struct GetPeriodicBackupStatusOperation {
    task_id: i64,
}

impl GetPeriodicBackupStatusOperation {
    /// Port of `GetPeriodicBackupStatusOperation(taskId)`.
    pub fn new(task_id: i64) -> Self {
        Self { task_id }
    }
}

impl MaintenanceOperation for GetPeriodicBackupStatusOperation {
    type Command = GetPeriodicBackupStatusCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetPeriodicBackupStatusCommand {
            task_id: self.task_id,
            result: None,
        })
    }
}

/// `GET /periodic-backup/status?name={database}&taskId=…` (C#'s private
/// `GetPeriodicBackupStatusOperation.GetPeriodicBackupStatusCommand`).
#[derive(Debug, Clone)]
pub struct GetPeriodicBackupStatusCommand {
    task_id: i64,
    result: Option<GetPeriodicBackupStatusOperationResult>,
}

/// The URL of both status commands (the database name is not escaped, as in C#).
pub(crate) fn status_url(node: &ServerNode, task_id: i64) -> String {
    format!(
        "{}/periodic-backup/status?name={}&taskId={}",
        node.url, node.database, task_id
    )
}

impl RavenCommand for GetPeriodicBackupStatusCommand {
    type Result = GetPeriodicBackupStatusOperationResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(status_url(node, self.task_id)))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let result: GetPeriodicBackupStatusOperationResult = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the periodic backup status", e))?;
        if result.is_sharded {
            return Err(Error::invalid_operation(
                "Database is sharded, can't use GetPeriodicBackupStatusOperation, use GetShardedPeriodicBackupStatusOperation instead",
            ));
        }
        self.result = Some(result);
        Ok(())
    }

    fn into_result(self) -> GetPeriodicBackupStatusOperationResult {
        take_result(self.result, "GetPeriodicBackupStatusCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::backups::sharding::GetShardedPeriodicBackupStatusOperation;

    fn command() -> GetPeriodicBackupStatusCommand {
        GetPeriodicBackupStatusOperation::new(4)
            .get_command(&DocumentConventions::default())
            .unwrap()
    }

    #[test]
    fn reads_the_status_of_a_regular_database() {
        // Captured from a 6.2.24 server before the first backup.
        let mut before = command();
        before
            .set_response(Some(br#"{"IsSharded":false,"Status":null}"#), false)
            .unwrap();
        assert_eq!(before.into_result().status, None);

        // And after it (shortened: the Glacier, Azure, Google Cloud and FTP uploads are as S3's).
        let json = br#"{"IsSharded":false,"Status":{"TaskId":4,"BackupType":"Backup","IsFull":true,"NodeTag":"A","DelayUntil":null,"OriginalBackupTime":null,"LastFullBackup":"2026-12-11T23:59:39.4805993Z","LastIncrementalBackup":null,"LastFullBackupInternal":"2026-12-11T23:59:39.4805993Z","LastIncrementalBackupInternal":null,"LocalBackup":{"LastFullBackup":"2026-12-11T23:59:39.4955345Z","LastIncrementalBackup":null,"FullBackupDurationInMs":177,"IncrementalBackupDurationInMs":null,"Exception":null,"BackupDirectory":"/tmp/backups/cap/2026-12-11-23-59-39.ravendb-cap-A-backup","FileName":null,"TempFolderUsed":false},"UploadToS3":{"LastFullBackup":null,"LastIncrementalBackup":null,"FullBackupDurationInMs":null,"IncrementalBackupDurationInMs":null,"Exception":null,"Skipped":true,"UploadProgress":{"$type":"Raven.Client.Documents.Operations.Backups.UploadProgress, Raven.Client","UploadType":"Regular","UploadState":"PendingUpload","UploadedInBytes":0,"TotalInBytes":0,"BytesPutsPerSec":0.0,"UploadTimeInMs":5}},"LastEtag":1,"LastRaftIndex":{"LastEtag":4,"LastFullBackupEtag":4},"FolderName":"2026-12-11-23-59-39.ravendb-cap-A-backup","DurationInMs":182,"LocalRetentionDurationInMs":0,"Version":1,"Error":null,"LastOperationId":1,"LastDatabaseChangeVector":"A:1-MH4B9nFdY0SXGizlNLZGTA","IsEncrypted":false}}"#;
        let mut after = command();
        after.set_response(Some(json), false).unwrap();
        let status = after.into_result().status.unwrap();
        assert_eq!(status.task_id, 4);
        assert!(status.is_full);
        let local = status.local_backup.as_ref().unwrap();
        assert_eq!(local.full_backup_duration_in_ms, Some(177));
        assert_eq!(
            local.backup_directory.as_deref(),
            Some("/tmp/backups/cap/2026-12-11-23-59-39.ravendb-cap-A-backup")
        );
        let s3 = status.upload_to_s3.as_ref().unwrap();
        assert!(s3.skipped);
        assert_eq!(s3.upload_progress.upload_time_in_ms, 5);
        assert_eq!(
            status
                .last_raft_index
                .as_ref()
                .unwrap()
                .last_full_backup_etag,
            Some(4)
        );
        assert_eq!(status.last_operation_id, Some(1));
        assert_eq!(
            status.end_time(),
            status
                .last_full_backup_internal
                .map(|t| t + chrono::TimeDelta::milliseconds(182))
        );
    }

    #[test]
    fn each_operation_refuses_the_other_kind_of_database() {
        let mut regular = command();
        let error = regular
            .set_response(
                Some(br#"{"IsSharded":true,"Statuses":{"0":null,"1":null}}"#),
                false,
            )
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Database is sharded"),
            "{error}"
        );

        let mut sharded = GetShardedPeriodicBackupStatusOperation::new(12)
            .get_command(&DocumentConventions::default())
            .unwrap();
        let error = sharded
            .clone()
            .set_response(Some(br#"{"IsSharded":false,"Status":null}"#), false)
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Database is not sharded"),
            "{error}"
        );

        // Captured from a 6.2.24 server: a shard's status is null until its first backup.
        sharded
            .set_response(
                Some(br#"{"IsSharded":true,"Statuses":{"0":{"TaskId":12,"IsFull":true,"NodeTag":"A"},"1":null}}"#),
                false,
            )
            .unwrap();
        let statuses = sharded.into_result().statuses.unwrap();
        assert_eq!(statuses[&0].as_ref().unwrap().task_id, 12);
        assert!(statuses[&1].is_none());
    }
}
