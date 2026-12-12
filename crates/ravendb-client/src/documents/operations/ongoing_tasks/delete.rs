//! Port of `Raven.Client/Documents/Operations/OngoingTasks/DeleteOngoingTaskOperation.cs`.

use super::{ModifyOngoingTaskResult, OngoingTaskType};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::RaftIdGenerator;

/// Deletes an ongoing task (C#'s `DeleteOngoingTaskOperation`).
#[derive(Debug, Clone)]
pub struct DeleteOngoingTaskOperation {
    task_id: i64,
    task_type: OngoingTaskType,
}

impl DeleteOngoingTaskOperation {
    /// Port of `DeleteOngoingTaskOperation(taskId, taskType)`.
    pub fn new(task_id: i64, task_type: OngoingTaskType) -> Self {
        Self { task_id, task_type }
    }
}

impl MaintenanceOperation for DeleteOngoingTaskOperation {
    type Command = DeleteOngoingTaskCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DeleteOngoingTaskCommand {
            task_id: self.task_id,
            task_type: self.task_type.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `DELETE /databases/{database}/admin/tasks?id=…&type=…` (C#'s private
/// `DeleteOngoingTaskOperation.DeleteOngoingTaskCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct DeleteOngoingTaskCommand {
    task_id: i64,
    task_type: OngoingTaskType,
    raft_unique_request_id: String,
    result: Option<ModifyOngoingTaskResult>,
}

impl RavenCommand for DeleteOngoingTaskCommand {
    type Result = ModifyOngoingTaskResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/tasks?id={}&type={}",
            node.url, node.database, self.task_id, self.task_type
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the task deletion result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ModifyOngoingTaskResult {
        take_result(self.result, "DeleteOngoingTaskCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
