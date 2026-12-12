//! Port of `Raven.Client/Documents/Operations/QueueSink/AddQueueSinkOperation.cs`.

use super::QueueSinkConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Adds a queue sink task (C#'s `AddQueueSinkOperation<T>`).
#[derive(Debug, Clone)]
pub struct AddQueueSinkOperation {
    configuration: QueueSinkConfiguration,
}

impl AddQueueSinkOperation {
    /// Port of `AddQueueSinkOperation(configuration)`.
    pub fn new(configuration: QueueSinkConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for AddQueueSinkOperation {
    type Command = AddQueueSinkCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(AddQueueSinkCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/queue-sink` (C#'s private
/// `AddQueueSinkOperation.AddQueueSinkCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct AddQueueSinkCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<AddQueueSinkOperationResult>,
}

impl RavenCommand for AddQueueSinkCommand {
    type Result = AddQueueSinkOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/queue-sink",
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
                .map_err(|e| Error::deserialization("the queue sink result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> AddQueueSinkOperationResult {
        take_result(self.result, "AddQueueSinkCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `AddQueueSinkOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AddQueueSinkOperationResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Port of `TaskId`: the new task's id.
    #[serde(default)]
    pub task_id: i64,
}
