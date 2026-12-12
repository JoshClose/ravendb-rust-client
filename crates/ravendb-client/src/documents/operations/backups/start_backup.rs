//! Port of `Raven.Client/Documents/Operations/Backups/StartBackupOperation.cs`
//! (`StartBackupOperation` and `StartBackupOperationResult`).

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{MaintenanceOperation, OperationIdResult};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::{Deserialize, Serialize};

/// Port of `StartBackupOperationResult`: what the server answers when a backup starts.
///
/// The commands return it as an [`OperationIdResult`] (C#'s
/// `OperationIdResult<StartBackupOperationResult>`), so
/// [`MaintenanceOperationExecutor::start`](crate::documents::operations::MaintenanceOperationExecutor::start)
/// can wait for the backup: `operation_id` is `OperationId`, and `operation_node_tag` is the
/// `ResponsibleNode` when the server sends no node tag of its own. Convert with `From` to
/// read it in this form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct StartBackupOperationResult {
    /// Port of `ResponsibleNode`: the node running the backup.
    #[serde(default)]
    pub responsible_node: Option<String>,
    /// Port of `OperationId`.
    #[serde(default)]
    pub operation_id: i64,
}

impl From<OperationIdResult> for StartBackupOperationResult {
    fn from(value: OperationIdResult) -> Self {
        Self {
            responsible_node: value.operation_node_tag,
            operation_id: value.operation_id,
        }
    }
}

/// The body of a backup start: `OperationIdResult` plus `ResponsibleNode`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BackupStarted {
    #[serde(default)]
    operation_id: i64,
    #[serde(default)]
    operation_node_tag: Option<String>,
    #[serde(default)]
    responsible_node: Option<String>,
}

/// Port of the shared `SetResponse` of the backup commands: the operation id, with the
/// responsible node as its node tag when the server sends none.
pub(crate) fn read_backup_started(response: Option<&[u8]>) -> Result<OperationIdResult> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    let started: BackupStarted = serde_json::from_slice(response)
        .map_err(|e| Error::deserialization("the backup operation id", e))?;
    Ok(OperationIdResult {
        operation_id: started.operation_id,
        // OperationNodeTag is used to fetch the operation's state.
        operation_node_tag: started.operation_node_tag.or(started.responsible_node),
    })
}

/// Starts a run of a periodic backup task now (C#'s `StartBackupOperation`). Send it with
/// [`start`](crate::documents::operations::MaintenanceOperationExecutor::start) to wait for
/// the backup, or with `send` to get the operation id.
#[derive(Debug, Clone)]
pub struct StartBackupOperation {
    is_full_backup: bool,
    task_id: i64,
}

impl StartBackupOperation {
    /// Port of `StartBackupOperation(isFullBackup, taskId)`: a full backup when
    /// `is_full_backup`, an incremental one otherwise.
    pub fn new(is_full_backup: bool, task_id: i64) -> Self {
        Self {
            is_full_backup,
            task_id,
        }
    }
}

impl MaintenanceOperation for StartBackupOperation {
    type Command = StartBackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StartBackupCommand {
            is_full_backup: Some(self.is_full_backup),
            task_id: self.task_id,
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/backup/database?taskId=…` (C#'s internal
/// `StartBackupOperation.StartBackupCommand`; C# marks it a read request).
#[derive(Debug, Clone)]
pub struct StartBackupCommand {
    is_full_backup: Option<bool>,
    task_id: i64,
    result: Option<OperationIdResult>,
}

impl RavenCommand for StartBackupCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/admin/backup/database?taskId={}",
            node.url, node.database, self.task_id
        );
        if let Some(is_full_backup) = self.is_full_backup {
            // C# interpolates the bool: `True` or `False`.
            url.push_str(if is_full_backup {
                "&isFullBackup=True"
            } else {
                "&isFullBackup=False"
            });
        }
        Ok(RavenRequest::post(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_backup_started(response)?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "StartBackupCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_responsible_node_as_the_operation_node() {
        // Captured from a 6.2.24 server (POST /admin/backup/database).
        let mut command = StartBackupOperation::new(true, 4)
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(Some(br#"{"ResponsibleNode":"A","OperationId":1}"#), false)
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.operation_id, 1);
        assert_eq!(result.operation_node_tag.as_deref(), Some("A"));
        let result = StartBackupOperationResult::from(result);
        assert_eq!(result.responsible_node.as_deref(), Some("A"));
        assert_eq!(result.operation_id, 1);

        // A sharded database's operation id is large.
        let started = read_backup_started(Some(
            br#"{"ResponsibleNode":"A","OperationId":25769803778}"#,
        ))
        .unwrap();
        assert_eq!(started.operation_id, 25_769_803_778);

        // The one-time backup answers with an OperationIdResult (POST /admin/backup).
        let started =
            read_backup_started(Some(br#"{"OperationId":2,"OperationNodeTag":"B"}"#)).unwrap();
        assert_eq!(started.operation_id, 2);
        assert_eq!(started.operation_node_tag.as_deref(), Some("B"));

        assert!(matches!(
            read_backup_started(None),
            Err(Error::InvalidData { .. })
        ));
    }
}
