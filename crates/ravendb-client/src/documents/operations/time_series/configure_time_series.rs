//! Port of `Raven.Client/Documents/Operations/TimeSeries/ConfigureTimeSeriesOperation.cs`
//! (`ConfigureTimeSeriesOperation` and `ConfigureTimeSeriesOperationResult`).

use super::TimeSeriesConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `ConfigureTimeSeriesOperationResult`: the result of the operations that change
/// the time-series configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureTimeSeriesOperationResult {
    /// Port of `RaftCommandIndex`: the index of the Raft command that stored the change.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Reads the result of a configuration command; a missing body is an invalid response.
pub(super) fn read_result(response: Option<&[u8]>) -> Result<ConfigureTimeSeriesOperationResult> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response)
        .map_err(|e| Error::deserialization("the time-series configuration result", e))
}

/// Replaces the time-series configuration of a database: its rollup and retention policies
/// per collection, how often the server applies them, and the names of time-series values.
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesOperation {
    configuration: TimeSeriesConfiguration,
}

impl ConfigureTimeSeriesOperation {
    /// Port of `ConfigureTimeSeriesOperation(configuration)`.
    pub fn new(configuration: TimeSeriesConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureTimeSeriesOperation {
    type Command = ConfigureTimeSeriesCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureTimeSeriesCommand> {
        ConfigureTimeSeriesCommand::new(&self.configuration)
    }
}

/// `POST /databases/{db}/admin/timeseries/config` (C#'s private
/// `ConfigureTimeSeriesOperation.ConfigureTimeSeriesCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureTimeSeriesOperationResult>,
}

impl ConfigureTimeSeriesCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &TimeSeriesConfiguration) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureTimeSeriesCommand {
    type Result = ConfigureTimeSeriesOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/timeseries/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> ConfigureTimeSeriesOperationResult {
        take_result(self.result, "ConfigureTimeSeriesCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
