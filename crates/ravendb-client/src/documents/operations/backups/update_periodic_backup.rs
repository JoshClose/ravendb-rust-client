//! Port of `Raven.Client/Documents/Operations/Backups/UpdatePeriodicBackupOperation.cs` and
//! `UpdatePeriodicBackupOperationResult.cs`.

use super::PeriodicBackupConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `UpdatePeriodicBackupOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct UpdatePeriodicBackupOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Port of `TaskId`: the task's id (new for a new task).
    #[serde(default)]
    pub task_id: i64,
}

/// Adds a periodic backup task, or updates the one whose `task_id` the configuration has
/// (C#'s `UpdatePeriodicBackupOperation`).
#[derive(Debug, Clone)]
pub struct UpdatePeriodicBackupOperation {
    configuration: PeriodicBackupConfiguration,
}

impl UpdatePeriodicBackupOperation {
    /// Port of `UpdatePeriodicBackupOperation(configuration)`.
    pub fn new(configuration: PeriodicBackupConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for UpdatePeriodicBackupOperation {
    type Command = UpdatePeriodicBackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdatePeriodicBackupCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/periodic-backup` (C#'s private
/// `UpdatePeriodicBackupOperation.UpdatePeriodicBackupCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdatePeriodicBackupCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<UpdatePeriodicBackupOperationResult>,
}

impl RavenCommand for UpdatePeriodicBackupCommand {
    type Result = UpdatePeriodicBackupOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/periodic-backup",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the periodic backup update result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> UpdatePeriodicBackupOperationResult {
        take_result(self.result, "UpdatePeriodicBackupCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result() {
        let mut command =
            UpdatePeriodicBackupOperation::new(PeriodicBackupConfiguration::default())
                .get_command(&DocumentConventions::default())
                .unwrap();
        assert!(matches!(
            command.clone().set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
        // Captured from a 6.2.24 server.
        command
            .set_response(Some(br#"{"RaftCommandIndex":4,"TaskId":4}"#), false)
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.raft_command_index, 4);
        assert_eq!(result.task_id, 4);
    }
}
