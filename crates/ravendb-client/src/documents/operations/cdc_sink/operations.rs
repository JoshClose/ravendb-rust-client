//! Ports of `Raven.Client/Documents/Operations/CdcSink/AddCdcSinkOperation.cs` and
//! `UpdateCdcSinkOperation.cs` (with their results).

use super::CdcSinkConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `AddCdcSinkOperationResult` and `UpdateCdcSinkOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkOperationResult {
    /// Port of `RaftCommandIndex`.
    pub raft_command_index: i64,
    /// Port of `TaskId`: the task's id (a new one after an update).
    pub task_id: i64,
}

/// Port of `AddCdcSinkOperationResult`.
pub type AddCdcSinkOperationResult = CdcSinkOperationResult;

/// Port of `UpdateCdcSinkOperationResult`.
pub type UpdateCdcSinkOperationResult = CdcSinkOperationResult;

/// Adds a CDC sink (C#'s `AddCdcSinkOperation`). Its SQL connection string must exist
/// already.
#[derive(Debug, Clone)]
pub struct AddCdcSinkOperation {
    configuration: CdcSinkConfiguration,
}

impl AddCdcSinkOperation {
    /// Port of `AddCdcSinkOperation(configuration)`.
    pub fn new(configuration: CdcSinkConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for AddCdcSinkOperation {
    type Command = CdcSinkCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        CdcSinkCommand::new(None, &self.configuration)
    }
}

/// Replaces the configuration of a CDC sink (C#'s `UpdateCdcSinkOperation`).
#[derive(Debug, Clone)]
pub struct UpdateCdcSinkOperation {
    task_id: i64,
    configuration: CdcSinkConfiguration,
}

impl UpdateCdcSinkOperation {
    /// Port of `UpdateCdcSinkOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: CdcSinkConfiguration) -> Self {
        Self {
            task_id,
            configuration,
        }
    }
}

impl MaintenanceOperation for UpdateCdcSinkOperation {
    type Command = CdcSinkCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        CdcSinkCommand::new(Some(self.task_id), &self.configuration)
    }
}

/// `PUT /databases/{database}/admin/cdc-sink[?id={task_id}]` (C#'s private
/// `AddCdcSinkCommand` and `UpdateCdcSinkCommand`, Raft commands).
#[derive(Debug, Clone)]
pub struct CdcSinkCommand {
    task_id: Option<i64>,
    configuration: RequestBody,
    raft_unique_request_id: String,
    result: Option<CdcSinkOperationResult>,
}

impl CdcSinkCommand {
    fn new(task_id: Option<i64>, configuration: &CdcSinkConfiguration) -> Result<Self> {
        Ok(Self {
            task_id,
            configuration: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for CdcSinkCommand {
    type Result = CdcSinkOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/admin/cdc-sink", node.url, node.database);
        if let Some(task_id) = self.task_id {
            url.push_str(&format!("?id={task_id}"));
        }
        Ok(RavenRequest::put(url).with_body(self.configuration.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the CDC sink result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> CdcSinkOperationResult {
        take_result(self.result, "CdcSinkCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
