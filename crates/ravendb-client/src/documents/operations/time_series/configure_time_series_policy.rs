//! Port of `Raven.Client/Documents/Operations/TimeSeries/ConfigureTimeSeriesPolicyOperation.cs`
//! (`ConfigureTimeSeriesPolicyOperation`, `ConfigureRawTimeSeriesPolicyOperation` and
//! `RemoveTimeSeriesPolicyOperation`).

use super::configure_time_series::read_result;
use super::{ConfigureTimeSeriesOperationResult, RawTimeSeriesPolicy, TimeSeriesPolicy};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};

/// Adds a rollup and retention policy to a collection, or replaces the policy of the same
/// name.
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesPolicyOperation {
    collection: String,
    policy: TimeSeriesPolicy,
}

impl ConfigureTimeSeriesPolicyOperation {
    /// Port of `ConfigureTimeSeriesPolicyOperation(collection, config)`.
    pub fn new(collection: impl Into<String>, policy: TimeSeriesPolicy) -> Self {
        Self {
            collection: collection.into(),
            policy,
        }
    }
}

impl MaintenanceOperation for ConfigureTimeSeriesPolicyOperation {
    type Command = ConfigureTimeSeriesPolicyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureTimeSeriesPolicyCommand> {
        ConfigureTimeSeriesPolicyCommand::new(self.collection.clone(), &self.policy)
    }
}

/// Sets the raw policy of a collection: how long the time series themselves are kept.
#[derive(Debug, Clone)]
pub struct ConfigureRawTimeSeriesPolicyOperation {
    collection: String,
    policy: RawTimeSeriesPolicy,
}

impl ConfigureRawTimeSeriesPolicyOperation {
    /// Port of `ConfigureRawTimeSeriesPolicyOperation(collection, config)`.
    pub fn new(collection: impl Into<String>, policy: RawTimeSeriesPolicy) -> Self {
        Self {
            collection: collection.into(),
            policy,
        }
    }
}

impl MaintenanceOperation for ConfigureRawTimeSeriesPolicyOperation {
    type Command = ConfigureTimeSeriesPolicyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureTimeSeriesPolicyCommand> {
        ConfigureTimeSeriesPolicyCommand::new(self.collection.clone(), &self.policy)
    }
}

/// `PUT /databases/{db}/admin/timeseries/policy?collection=…` with the policy as its body
/// (C#'s private `ConfigureTimeSeriesPolicyOperation.ConfigureTimeSeriesPolicyCommand`, a
/// Raft command).
#[derive(Debug, Clone)]
pub struct ConfigureTimeSeriesPolicyCommand {
    collection: String,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureTimeSeriesOperationResult>,
}

impl ConfigureTimeSeriesPolicyCommand {
    /// A command storing `policy` for `collection`.
    pub fn new(collection: impl Into<String>, policy: &TimeSeriesPolicy) -> Result<Self> {
        Ok(Self {
            collection: collection.into(),
            body: RequestBody::json(policy)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureTimeSeriesPolicyCommand {
    type Result = ConfigureTimeSeriesOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/timeseries/policy?collection={}",
            node.url,
            node.database,
            escape_data_string(&self.collection)
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> ConfigureTimeSeriesOperationResult {
        take_result(self.result, "ConfigureTimeSeriesPolicyCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Removes a policy from a collection. The raw policy's name is
/// [`RawTimeSeriesPolicy::POLICY_STRING`].
#[derive(Debug, Clone)]
pub struct RemoveTimeSeriesPolicyOperation {
    collection: String,
    name: String,
}

impl RemoveTimeSeriesPolicyOperation {
    /// Port of `RemoveTimeSeriesPolicyOperation(collection, name)`.
    pub fn new(collection: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            collection: collection.into(),
            name: name.into(),
        }
    }
}

impl MaintenanceOperation for RemoveTimeSeriesPolicyOperation {
    type Command = RemoveTimeSeriesPolicyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<RemoveTimeSeriesPolicyCommand> {
        Ok(RemoveTimeSeriesPolicyCommand::new(
            self.collection.clone(),
            self.name.clone(),
        ))
    }
}

/// `DELETE /databases/{db}/admin/timeseries/policy?collection=…&name=…` (C#'s private
/// `RemoveTimeSeriesPolicyOperation.RemoveTimeSeriesPolicyCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct RemoveTimeSeriesPolicyCommand {
    collection: String,
    name: String,
    raft_unique_request_id: String,
    result: Option<ConfigureTimeSeriesOperationResult>,
}

impl RemoveTimeSeriesPolicyCommand {
    /// A command removing the policy `name` of `collection`.
    pub fn new(collection: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            collection: collection.into(),
            name: name.into(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for RemoveTimeSeriesPolicyCommand {
    type Result = ConfigureTimeSeriesOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/timeseries/policy?collection={}&name={}",
            node.url,
            node.database,
            escape_data_string(&self.collection),
            escape_data_string(&self.name)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> ConfigureTimeSeriesOperationResult {
        take_result(self.result, "RemoveTimeSeriesPolicyCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
