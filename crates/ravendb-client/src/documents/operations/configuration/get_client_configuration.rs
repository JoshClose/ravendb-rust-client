//! Port of `Raven.Client/Documents/Operations/Configuration/GetClientConfigurationOperation.cs`.

use super::ClientConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::{Deserialize, Serialize};

/// Port of `GetClientConfigurationOperation.Result`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetClientConfigurationResult {
    /// The etag (Raft index) of the configuration the client should send back as
    /// `Client-Configuration-Etag`.
    #[serde(default)]
    pub etag: i64,
    /// The configuration in effect for the database (its own, or the server-wide one); `None`
    /// when there is none.
    #[serde(default)]
    pub configuration: Option<ClientConfiguration>,
}

/// Reads the client configuration of a database (C#'s `GetClientConfigurationOperation`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GetClientConfigurationOperation;

impl GetClientConfigurationOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetClientConfigurationOperation {
    type Command = GetClientConfigurationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetClientConfigurationCommand::new())
    }
}

/// `GET /databases/{database}/configuration/client` (C#'s internal
/// `GetClientConfigurationOperation.GetClientConfigurationCommand`).
#[derive(Debug, Clone, Default)]
pub struct GetClientConfigurationCommand {
    result: Option<GetClientConfigurationResult>,
}

impl GetClientConfigurationCommand {
    /// The command.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for GetClientConfigurationCommand {
    /// `None` when the server sent no body (C# leaves `Result` null).
    type Result = Option<GetClientConfigurationResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/configuration/client",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Ok(());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the client configuration", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_response() {
        let command = GetClientConfigurationOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        let node = ServerNode::new("http://a:8080", "Northwind");
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://a:8080/databases/Northwind/configuration/client"
        );
        assert!(command.is_read_request());

        let mut command = GetClientConfigurationCommand::new();
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);

        let mut command = GetClientConfigurationCommand::new();
        command
            .set_response(
                Some(br#"{"Etag":7,"Configuration":{"Etag":7,"Disabled":false,"MaxNumberOfRequestsPerSession":100,"ReadBalanceBehavior":"RoundRobin"}}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.etag, 7);
        let configuration = result.configuration.unwrap();
        assert_eq!(configuration.max_number_of_requests_per_session, Some(100));
        assert_eq!(
            configuration.read_balance_behavior,
            Some(crate::http::ReadBalanceBehavior::RoundRobin)
        );

        let mut command = GetClientConfigurationCommand::new();
        command
            .set_response(Some(br#"{"Etag":0,"Configuration":null}"#), false)
            .unwrap();
        assert_eq!(command.into_result().unwrap().configuration, None);
    }
}
