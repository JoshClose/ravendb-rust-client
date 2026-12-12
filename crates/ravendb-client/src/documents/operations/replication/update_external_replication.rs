//! Port of `Raven.Client/Documents/Operations/Replication/UpdateExternalReplicationOperation.cs`.

use super::ExternalReplication;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::ongoing_tasks::ModifyOngoingTaskResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Serialize;

/// Adds or updates an external replication task (C#'s `UpdateExternalReplicationOperation`).
/// A `task_id` of 0 adds a task; the task's id updates it.
#[derive(Debug, Clone)]
pub struct UpdateExternalReplicationOperation {
    new_watcher: ExternalReplication,
}

impl UpdateExternalReplicationOperation {
    /// Port of `UpdateExternalReplicationOperation(newWatcher)`.
    pub fn new(new_watcher: ExternalReplication) -> Self {
        Self { new_watcher }
    }
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "Watcher")]
    watcher: &'a ExternalReplication,
}

impl MaintenanceOperation for UpdateExternalReplicationOperation {
    type Command = UpdateExternalReplicationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdateExternalReplicationCommand {
            body: RequestBody::json(&Body {
                watcher: &self.new_watcher,
            })?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/tasks/external-replication` (C#'s private
/// `UpdateExternalReplicationOperation.UpdateExternalReplication`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdateExternalReplicationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ModifyOngoingTaskResult>,
}

impl RavenCommand for UpdateExternalReplicationCommand {
    type Result = ModifyOngoingTaskResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/tasks/external-replication",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse_modify_result(
            response,
            "the external replication result",
        )?);
        Ok(())
    }

    fn into_result(self) -> ModifyOngoingTaskResult {
        take_result(self.result, "UpdateExternalReplicationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Reads a `ModifyOngoingTaskResult`; a missing body is an invalid response (C#'s
/// `ThrowInvalidResponse`).
pub(crate) fn parse_modify_result(
    response: Option<&[u8]>,
    what: &str,
) -> Result<ModifyOngoingTaskResult> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
}
