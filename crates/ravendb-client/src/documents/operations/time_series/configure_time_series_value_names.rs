//! Port of
//! `Raven.Client/Documents/Operations/TimeSeries/ConfigureTimeSeriesValueNamesOperation.cs`
//! (`ConfigureTimeSeriesValueNamesOperation` and its nested `Parameters`).

use super::ConfigureTimeSeriesOperationResult;
use super::configure_time_series::read_result;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `ConfigureTimeSeriesValueNamesOperation.Parameters`: names for the values of a
/// time series of a collection (the first value is named `value_names[0]`, and so on).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureTimeSeriesValueNamesParameters {
    /// Port of `Collection`.
    pub collection: String,
    /// Port of `TimeSeries`: the time series.
    pub time_series: String,
    /// Port of `ValueNames`.
    pub value_names: Vec<String>,
    /// Port of `Update`: replace names already set; without it the server fails when the
    /// time series has names.
    pub update: bool,
}

impl ConfigureTimeSeriesValueNamesParameters {
    /// Names `value_names` for the time series `time_series` of `collection`, without
    /// replacing existing names.
    pub fn new(
        collection: impl Into<String>,
        time_series: impl Into<String>,
        value_names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            collection: collection.into(),
            time_series: time_series.into(),
            value_names: value_names.into_iter().map(Into::into).collect(),
            update: false,
        }
    }

    /// Sets [`update`](Self::update).
    pub fn with_update(mut self, update: bool) -> Self {
        self.update = update;
        self
    }

    /// Port of `Validate`.
    fn validate(&self) -> Result<()> {
        if self.collection.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'Collection')",
            ));
        }
        if self.time_series.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'TimeSeries')",
            ));
        }
        if self.value_names.is_empty() {
            return Err(Error::invalid_argument("ValueNames can't be empty."));
        }
        Ok(())
    }
}

/// Names the values of a time series of a collection, so that typed entries and queries can
/// refer to them by name.
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesValueNamesOperation {
    parameters: ConfigureTimeSeriesValueNamesParameters,
}

impl ConfigureTimeSeriesValueNamesOperation {
    /// Port of `ConfigureTimeSeriesValueNamesOperation(parameters)`. Fails if the collection,
    /// the time series or the value names are empty.
    pub fn new(parameters: ConfigureTimeSeriesValueNamesParameters) -> Result<Self> {
        parameters.validate()?;
        Ok(Self { parameters })
    }
}

impl MaintenanceOperation for ConfigureTimeSeriesValueNamesOperation {
    type Command = ConfigureTimeSeriesValueNamesCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureTimeSeriesValueNamesCommand> {
        ConfigureTimeSeriesValueNamesCommand::new(&self.parameters)
    }
}

/// `POST /databases/{db}/timeseries/names/config` (C#'s private
/// `ConfigureTimeSeriesValueNamesOperation.ConfigureTimeSeriesValueNamesCommand`, a Raft
/// command).
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesValueNamesCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureTimeSeriesOperationResult>,
}

impl ConfigureTimeSeriesValueNamesCommand {
    /// A command storing `parameters` (not validated; the operation validates).
    pub fn new(parameters: &ConfigureTimeSeriesValueNamesParameters) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureTimeSeriesValueNamesCommand {
    type Result = ConfigureTimeSeriesOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/timeseries/names/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> ConfigureTimeSeriesOperationResult {
        take_result(self.result, "ConfigureTimeSeriesValueNamesCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
