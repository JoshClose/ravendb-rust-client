//! Port of
//! `Raven.Client/Documents/Operations/Backups/Sharding/GetShardedPeriodicBackupStatusOperation.cs`
//! (`GetShardedPeriodicBackupStatusOperation` and its result).

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::backups::PeriodicBackupStatus;
use crate::documents::operations::backups::get_periodic_backup_status::status_url;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Port of `GetShardedPeriodicBackupStatusOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetShardedPeriodicBackupStatusOperationResult {
    /// Port of the internal `IsSharded`.
    #[serde(default)]
    pub(crate) is_sharded: bool,
    /// Port of `Statuses`: by shard number; a shard's status is `None` until its first
    /// backup.
    #[serde(default)]
    pub statuses: Option<BTreeMap<i32, Option<PeriodicBackupStatus>>>,
}

/// Reads the status of a periodic backup task of a sharded database, per shard (C#'s
/// `GetShardedPeriodicBackupStatusOperation`). Fails for a database that isn't sharded.
#[derive(Debug, Clone)]
pub struct GetShardedPeriodicBackupStatusOperation {
    task_id: i64,
}

impl GetShardedPeriodicBackupStatusOperation {
    /// Port of `GetShardedPeriodicBackupStatusOperation(taskId)`.
    pub fn new(task_id: i64) -> Self {
        Self { task_id }
    }
}

impl MaintenanceOperation for GetShardedPeriodicBackupStatusOperation {
    type Command = GetShardedPeriodicBackupStatusCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetShardedPeriodicBackupStatusCommand {
            task_id: self.task_id,
            result: None,
        })
    }
}

/// `GET /periodic-backup/status?name={database}&taskId=…` (C#'s private
/// `GetShardedPeriodicBackupStatusOperation.GetShardedPeriodicBackupStatusCommand`).
#[derive(Debug, Clone)]
pub struct GetShardedPeriodicBackupStatusCommand {
    task_id: i64,
    result: Option<GetShardedPeriodicBackupStatusOperationResult>,
}

impl RavenCommand for GetShardedPeriodicBackupStatusCommand {
    type Result = GetShardedPeriodicBackupStatusOperationResult;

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
        let result: GetShardedPeriodicBackupStatusOperationResult =
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the periodic backup statuses", e))?;
        if !result.is_sharded {
            return Err(Error::invalid_operation(
                "Database is not sharded, can't use GetShardedPeriodicBackupStatusOperation, use GetPeriodicBackupStatusOperation instead",
            ));
        }
        self.result = Some(result);
        Ok(())
    }

    fn into_result(self) -> GetShardedPeriodicBackupStatusOperationResult {
        take_result(self.result, "GetShardedPeriodicBackupStatusCommand")
    }
}
