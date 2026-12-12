//! Port of `Raven.Client/Documents/Operations/OngoingTasks/ToggleOngoingTaskStateOperation.cs`.

use super::{ModifyOngoingTaskResult, OngoingTaskType};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};

/// Enables or disables an ongoing task (C#'s `ToggleOngoingTaskStateOperation`).
#[derive(Debug, Clone)]
pub struct ToggleOngoingTaskStateOperation {
    task_id: i64,
    task_name: Option<String>,
    task_type: OngoingTaskType,
    disable: bool,
}

impl ToggleOngoingTaskStateOperation {
    /// Port of `ToggleOngoingTaskStateOperation(taskId, type, disable)`: `disable` is `true`
    /// to disable the task and `false` to enable it.
    pub fn new(task_id: i64, task_type: OngoingTaskType, disable: bool) -> Self {
        Self {
            task_id,
            task_name: None,
            task_type,
            disable,
        }
    }

    /// Port of the internal `ToggleOngoingTaskStateOperation(taskName, type, disable)`: finds
    /// the task by name. Fails when the name is empty or whitespace.
    pub fn by_name(
        task_name: impl Into<String>,
        task_type: OngoingTaskType,
        disable: bool,
    ) -> Result<Self> {
        let task_name = task_name.into();
        if task_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'taskName')",
            ));
        }
        Ok(Self {
            task_id: 0,
            task_name: Some(task_name),
            task_type,
            disable,
        })
    }
}

impl MaintenanceOperation for ToggleOngoingTaskStateOperation {
    type Command = ToggleTaskStateCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(ToggleTaskStateCommand {
            task_id: self.task_id,
            task_name: self.task_name.clone(),
            task_type: self.task_type.clone(),
            disable: self.disable,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/tasks/state?key=…&type=…&disable=…` (C#'s private
/// `ToggleOngoingTaskStateOperation.ToggleTaskStateCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct ToggleTaskStateCommand {
    task_id: i64,
    task_name: Option<String>,
    task_type: OngoingTaskType,
    disable: bool,
    raft_unique_request_id: String,
    result: Option<ModifyOngoingTaskResult>,
}

impl RavenCommand for ToggleTaskStateCommand {
    /// `None` when the server sent no body (C# leaves `Result` null).
    type Result = Option<ModifyOngoingTaskResult>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# interpolates the bool, which writes `True` or `False`.
        let mut url = format!(
            "{}/databases/{}/admin/tasks/state?key={}&type={}&disable={}",
            node.url,
            node.database,
            self.task_id,
            self.task_type,
            if self.disable { "True" } else { "False" }
        );
        if let Some(task_name) = &self.task_name {
            url.push_str("&taskName=");
            url.push_str(&escape_data_string(task_name));
        }
        Ok(RavenRequest::post(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if let Some(response) = response {
            self.result = Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the task state result", e))?,
            );
        }
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
