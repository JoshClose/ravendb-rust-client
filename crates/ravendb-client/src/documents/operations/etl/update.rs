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
    transformations_to_reset: Option<Vec<String>>,
}

impl<C: EtlConfiguration> UpdateEtlOperation<C> {
    /// Port of `UpdateEtlOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: C) -> Self {
        Self {
            task_id,
            configuration,
            transformations_to_reset: None,
        }
    }

    /// Port of the `transformationsToReset` argument: the scripts that start over and process
    /// every document again.
    pub fn reset_transformations<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.transformations_to_reset = Some(names.into_iter().map(Into::into).collect());
        self
    }
}

impl<C: EtlConfiguration> MaintenanceOperation for UpdateEtlOperation<C> {
    type Command = UpdateEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdateEtlCommand::new(
            self.task_id,
            RequestBody::json(&self.configuration)?,
            self.transformations_to_reset.clone(),
        ))
    }
}

/// `PUT /databases/{database}/admin/etl?id={task_id}` (C#'s private
/// `UpdateEtlOperation<T>.UpdateEtlCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdateEtlCommand {
    task_id: i64,
    configuration: RequestBody,
    transformations_to_reset: Option<Vec<String>>,
    pub(crate) query_suffix: String,
    raft_unique_request_id: String,
    result: Option<UpdateEtlOperationResult>,
}

impl UpdateEtlCommand {
    pub(crate) fn new(
        task_id: i64,
        configuration: RequestBody,
        transformations_to_reset: Option<Vec<String>>,
    ) -> Self {
        Self {
            task_id,
            configuration,
            transformations_to_reset,
            query_suffix: String::new(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for UpdateEtlCommand {
    type Result = UpdateEtlOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/admin/etl?id={}",
            node.url, node.database, self.task_id
        );
        // Like C#, the names are not escaped.
        if let Some(names) = &self.transformations_to_reset {
            url.push_str("&reset=");
            url.push_str(&names.join("&reset="));
        }
        url.push_str(&self.query_suffix);
        Ok(RavenRequest::put(url).with_body(self.configuration.clone()))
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
