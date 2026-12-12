//! Port of `Raven.Client/Documents/Operations/Backups/DelayBackupOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::serde::format_time_span;
use std::time::Duration;

/// Postpones a running backup (C#'s `DelayBackupOperation`): the run is aborted and starts
/// again after `duration`. The id is the running backup's
/// [`RunningBackup::running_backup_task_id`](crate::documents::operations::ongoing_tasks::RunningBackup::running_backup_task_id),
/// which is the id of the backup's operation (not the task id). When no backup with that id
/// is running, the server fails with an [`Error::Server`] wrapping its
/// `System.InvalidOperationException`.
#[derive(Debug, Clone)]
pub struct DelayBackupOperation {
    running_backup_task_id: i64,
    duration: Duration,
}

impl DelayBackupOperation {
    /// Port of `DelayBackupOperation(runningBackupTaskId, duration)`.
    pub fn new(running_backup_task_id: i64, duration: Duration) -> Self {
        Self {
            running_backup_task_id,
            duration,
        }
    }
}

impl MaintenanceOperation for DelayBackupOperation {
    type Command = DelayBackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DelayBackupCommand {
            task_id: self.running_backup_task_id,
            duration: self.duration,
        })
    }
}

/// `POST /admin/backup-task/delay?taskId=…&duration=…&database=…` (C#'s private
/// `DelayBackupOperation.DelayBackupCommand`; C# marks it a read request). The server answers
/// with no content.
#[derive(Debug, Clone)]
pub struct DelayBackupCommand {
    task_id: i64,
    duration: Duration,
}

impl RavenCommand for DelayBackupCommand {
    /// C# declares `OperationState` but never sets it.
    type Result = ();

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# interpolates the TimeSpan (constant format) and the database name unescaped.
        Ok(RavenRequest::post(format!(
            "{}/admin/backup-task/delay?taskId={}&duration={}&database={}",
            node.url,
            self.task_id,
            format_time_span(&self.duration),
            node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        match response {
            None => Ok(()),
            // C#'s base SetResponse: the command doesn't expect a body.
            Some(_) => Err(Error::invalid_operation(
                "'DelayBackupCommand' command must override the SetResponse method which expects response with the following type: Object.",
            )),
        }
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expects_no_content() {
        let mut command = DelayBackupOperation::new(1, Duration::from_secs(60))
            .get_command(&DocumentConventions::default())
            .unwrap();
        command.set_response(None, false).unwrap();
        assert!(matches!(
            command.set_response(Some(b"{}"), false),
            Err(Error::InvalidOperation { .. })
        ));
    }
}
