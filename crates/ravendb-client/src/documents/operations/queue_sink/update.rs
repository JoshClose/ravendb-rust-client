//! Port of `Raven.Client/Documents/Operations/QueueSink/UpdateQueueSinkOperation.cs`.

use super::QueueSinkConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Replaces the configuration of a queue sink task (C#'s `UpdateQueueSinkOperation<T>`).
#[derive(Debug, Clone)]
pub struct UpdateQueueSinkOperation {
    task_id: i64,
    configuration: QueueSinkConfiguration,
}

impl UpdateQueueSinkOperation {
    /// Port of `UpdateQueueSinkOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: QueueSinkConfiguration) -> Self {
        Self {
            task_id,
            configuration,
        }
    }
}

impl MaintenanceOperation for UpdateQueueSinkOperation {
    type Command = UpdateQueueSinkCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdateQueueSinkCommand {
            task_id: self.task_id,
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/queue-sink?id={taskId}` (C#'s private
/// `UpdateQueueSinkOperation.UpdateQueueSinkCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdateQueueSinkCommand {
    task_id: i64,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<UpdateQueueSinkOperationResult>,
}

impl RavenCommand for UpdateQueueSinkCommand {
    type Result = UpdateQueueSinkOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/queue-sink?id={}",
            node.url, node.database, self.task_id
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the queue sink result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> UpdateQueueSinkOperationResult {
        take_result(self.result, "UpdateQueueSinkCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `UpdateQueueSinkOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct UpdateQueueSinkOperationResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
}
