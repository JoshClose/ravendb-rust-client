//! Port of `Raven.Client/Documents/Operations/ETL/UpdateEtlOperation.cs` (with
//! `UpdateEtlOperationResult`).

use super::EtlConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Replaces the configuration of an ETL task (C#'s `UpdateEtlOperation<T>`). The server
/// gives the task a new id, returned in the result.
#[derive(Debug, Clone)]
pub struct UpdateEtlOperation<C: EtlConfiguration> {
    task_id: i64,
    configuration: C,
}

impl<C: EtlConfiguration> UpdateEtlOperation<C> {
    /// Port of `UpdateEtlOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: C) -> Self {
        Self {
            task_id,
            configuration,
        }
    }
}

impl<C: EtlConfiguration> MaintenanceOperation for UpdateEtlOperation<C> {
    type Command = UpdateEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdateEtlCommand {
            task_id: self.task_id,
            configuration: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/etl?id={task_id}` (C#'s private
/// `UpdateEtlOperation<T>.UpdateEtlCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdateEtlCommand {
    task_id: i64,
    configuration: RequestBody,
    raft_unique_request_id: String,
    result: Option<UpdateEtlOperationResult>,
}

impl RavenCommand for UpdateEtlCommand {
    type Result = UpdateEtlOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/etl?id={}",
            node.url, node.database, self.task_id
        ))
        .with_body(self.configuration.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the ETL result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> UpdateEtlOperationResult {
        take_result(self.result, "UpdateEtlCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `UpdateEtlOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct UpdateEtlOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: i64,
    /// Port of `TaskId`: the task's new id.
    pub task_id: i64,
}
