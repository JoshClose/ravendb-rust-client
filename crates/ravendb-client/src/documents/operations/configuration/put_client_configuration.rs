//! Port of `Raven.Client/Documents/Operations/Configuration/PutClientConfigurationOperation.cs`.

use super::ClientConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::RaftIdGenerator;

/// Stores a database's client configuration on the server (C#'s
/// `PutClientConfigurationOperation`). Clients apply it the next time they talk to the
/// database: the server answers with `Refresh-Client-Configuration`.
#[derive(Debug, Clone)]
pub struct PutClientConfigurationOperation {
    configuration: ClientConfiguration,
}

impl PutClientConfigurationOperation {
    /// An operation storing `configuration`.
    pub fn new(configuration: ClientConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for PutClientConfigurationOperation {
    type Command = PutClientConfigurationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        PutClientConfigurationCommand::new(&self.configuration)
    }
}

/// `PUT /databases/{database}/admin/configuration/client` (C#'s private
/// `PutClientConfigurationOperation.PutClientConfigurationCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct PutClientConfigurationCommand {
    configuration: RequestBody,
    raft_unique_request_id: String,
}

impl PutClientConfigurationCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &ClientConfiguration) -> Result<Self> {
        Ok(Self {
            configuration: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

impl RavenCommand for PutClientConfigurationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/configuration/client",
            node.url, node.database
        ))
        .with_body(self.configuration.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request() {
        let mut configuration = ClientConfiguration::default();
        configuration.max_number_of_requests_per_session = Some(5);
        let command = PutClientConfigurationOperation::new(configuration)
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://a:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::PUT);
        assert_eq!(
            request.url,
            "http://a:8080/databases/db/admin/configuration/client"
        );
        let body: serde_json::Value =
            serde_json::from_slice(request.body.unwrap().as_bytes()).unwrap();
        assert_eq!(body["MaxNumberOfRequestsPerSession"], 5);
        assert_eq!(body["Disabled"], false);
        assert_eq!(command.raft_unique_request_id().unwrap().len(), 36);
        assert_eq!(command.response_type(), ResponseType::Empty);
    }
}
