//! Port of `Raven.Client.ServerWide.Operations.TrafficWatch`:
//! `GetTrafficWatchConfigurationOperation.cs` (with `TrafficWatchMode`) and
//! `PutTrafficWatchConfigurationOperation.cs`.
//!
//! [`TrafficWatchChangeType`] is C#'s `Raven.Client.Documents.Changes.TrafficWatchChangeType`;
//! it is defined here until the Changes API is ported.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `TrafficWatchMode`.
    pub enum TrafficWatchMode {
        /// `None`.
        None,
        /// `Off`: traffic isn't logged.
        Off,
        /// `ToLogFile`: traffic is written to the server log.
        ToLogFile,
    }
}

server_enum! {
    /// Port of `TrafficWatchChangeType`: the kind of request traffic watch reports.
    pub enum TrafficWatchChangeType {
        /// `None`.
        None,
        /// `Queries`.
        Queries,
        /// `Operations`.
        Operations,
        /// `MultiGet`.
        MultiGet,
        /// `BulkDocs`.
        BulkDocs,
        /// `Index`.
        Index,
        /// `Counters`.
        Counters,
        /// `Hilo`.
        Hilo,
        /// `Subscriptions`.
        Subscriptions,
        /// `Streams`.
        Streams,
        /// `Documents`.
        Documents,
        /// `TimeSeries`.
        TimeSeries,
        /// `Notifications`.
        Notifications,
        /// `ClusterCommands`.
        ClusterCommands,
    }
}

/// Port of `PutTrafficWatchConfigurationOperation.Parameters`: what traffic watch logs (the
/// filters are ignored when empty).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TrafficWatchConfiguration {
    /// Port of `TrafficWatchMode`.
    #[serde(default)]
    pub traffic_watch_mode: TrafficWatchMode,
    /// Port of `Databases`: only requests to these databases.
    #[serde(default)]
    pub databases: Option<Vec<String>>,
    /// Port of `StatusCodes`: only responses with these status codes.
    #[serde(default)]
    pub status_codes: Option<Vec<i32>>,
    /// Port of `MinimumResponseSizeInBytes`.
    #[serde(default)]
    pub minimum_response_size_in_bytes: i64,
    /// Port of `MinimumRequestSizeInBytes`.
    #[serde(default)]
    pub minimum_request_size_in_bytes: i64,
    /// Port of `MinimumDurationInMs`.
    #[serde(default)]
    pub minimum_duration_in_ms: i64,
    /// Port of `HttpMethods`: only these methods.
    #[serde(default)]
    pub http_methods: Option<Vec<String>>,
    /// Port of `ChangeTypes`: only these kinds of requests.
    #[serde(default)]
    pub change_types: Option<Vec<TrafficWatchChangeType>>,
    /// Port of `CertificateThumbprints`: only requests with these client certificates.
    #[serde(default)]
    pub certificate_thumbprints: Option<Vec<String>>,
    /// Port of `Persist`: also write the configuration to `settings.json`.
    #[serde(default)]
    pub persist: bool,
}

impl TrafficWatchConfiguration {
    /// A configuration with the given mode and no filters.
    pub fn new(mode: TrafficWatchMode) -> Self {
        Self {
            traffic_watch_mode: mode,
            ..Self::default()
        }
    }
}

/// Gets the traffic watch configuration of the server (C#'s
/// `GetTrafficWatchConfigurationOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetTrafficWatchConfigurationOperation;

impl GetTrafficWatchConfigurationOperation {
    /// Port of `GetTrafficWatchConfigurationOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetTrafficWatchConfigurationOperation {
    type Command = GetTrafficWatchConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetTrafficWatchConfigurationCommand> {
        Ok(GetTrafficWatchConfigurationCommand { result: None })
    }
}

/// `GET /admin/traffic-watch/configuration` (C#'s `GetTrafficWatchConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct GetTrafficWatchConfigurationCommand {
    result: Option<TrafficWatchConfiguration>,
}

impl RavenCommand for GetTrafficWatchConfigurationCommand {
    type Result = TrafficWatchConfiguration;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/admin/traffic-watch/configuration",
            node.url
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the traffic watch configuration")?);
        Ok(())
    }

    fn into_result(self) -> TrafficWatchConfiguration {
        take_result(self.result, "GetTrafficWatchConfigurationCommand")
    }
}

/// Changes the traffic watch configuration of the server (C#'s
/// `PutTrafficWatchConfigurationOperation`).
#[derive(Debug, Clone)]
pub struct PutTrafficWatchConfigurationOperation {
    configuration: TrafficWatchConfiguration,
}

impl PutTrafficWatchConfigurationOperation {
    /// Port of `PutTrafficWatchConfigurationOperation(parameters)`.
    pub fn new(configuration: TrafficWatchConfiguration) -> Self {
        Self { configuration }
    }
}

impl ServerOperation for PutTrafficWatchConfigurationOperation {
    type Command = PutTrafficWatchConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutTrafficWatchConfigurationCommand> {
        Ok(PutTrafficWatchConfigurationCommand {
            body: RequestBody::json(&self.configuration)?,
        })
    }
}

/// `POST /admin/traffic-watch/configuration` (C#'s private
/// `SetTrafficWatchConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct PutTrafficWatchConfigurationCommand {
    body: RequestBody,
}

impl RavenCommand for PutTrafficWatchConfigurationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/traffic-watch/configuration", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_configuration() {
        let mut command = GetTrafficWatchConfigurationOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"TrafficWatchMode":"ToLogFile","Databases":["db"],"StatusCodes":[200],"MinimumResponseSizeInBytes":5,"MinimumRequestSizeInBytes":0,"MinimumDurationInMs":0,"HttpMethods":null,"ChangeTypes":["Queries","Hilo"],"CertificateThumbprints":null,"Persist":false}"#),
                false,
            )
            .unwrap();
        let configuration = command.into_result();
        assert_eq!(
            configuration.traffic_watch_mode,
            TrafficWatchMode::ToLogFile
        );
        assert_eq!(configuration.minimum_response_size_in_bytes, 5);
        assert_eq!(
            configuration.change_types,
            Some(vec![
                TrafficWatchChangeType::Queries,
                TrafficWatchChangeType::Hilo
            ])
        );
    }
}
