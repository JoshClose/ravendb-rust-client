//! Port of
//! `Raven.Client/ServerWide/Operations/Configuration/GetServerWideClientConfigurationOperation.cs`
//! and `PutServerWideClientConfigurationOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::configuration::ClientConfiguration;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse_optional;
use crate::util::RaftIdGenerator;

/// Gets the client configuration of the server (C#'s
/// `GetServerWideClientConfigurationOperation`); a database's own configuration overrides it.
/// `None` if the server sent nothing.
#[derive(Debug, Clone, Default)]
pub struct GetServerWideClientConfigurationOperation;

impl GetServerWideClientConfigurationOperation {
    /// Port of `GetServerWideClientConfigurationOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetServerWideClientConfigurationOperation {
    type Command = GetServerWideClientConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideClientConfigurationCommand> {
        Ok(GetServerWideClientConfigurationCommand { result: None })
    }
}

/// `GET /configuration/client` (C#'s private `GetServerWideClientConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideClientConfigurationCommand {
    result: Option<ClientConfiguration>,
}

impl RavenCommand for GetServerWideClientConfigurationCommand {
    type Result = Option<ClientConfiguration>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/configuration/client",
            node.url
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_optional(response, "the server-wide client configuration")?;
        Ok(())
    }

    fn into_result(self) -> Option<ClientConfiguration> {
        self.result
    }
}

/// Sets the client configuration of the server (C#'s
/// `PutServerWideClientConfigurationOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideClientConfigurationOperation {
    configuration: ClientConfiguration,
}

impl PutServerWideClientConfigurationOperation {
    /// Port of `PutServerWideClientConfigurationOperation(configuration)`.
    pub fn new(configuration: ClientConfiguration) -> Self {
        Self { configuration }
    }
}

impl ServerOperation for PutServerWideClientConfigurationOperation {
    type Command = PutServerWideClientConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideClientConfigurationCommand> {
        Ok(PutServerWideClientConfigurationCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `PUT /admin/configuration/client` (C#'s private
/// `PutServerWideClientConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct PutServerWideClientConfigurationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutServerWideClientConfigurationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::put(format!("{}/admin/configuration/client", node.url))
                .with_body(self.body.clone()),
        )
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
    fn reads_the_configuration() {
        let mut command = GetServerWideClientConfigurationOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"Etag":3,"Disabled":false,"MaxNumberOfRequestsPerSession":50,"ReadBalanceBehavior":"RoundRobin"}"#),
                false,
            )
            .unwrap();
        let configuration = command.into_result().unwrap();
        assert_eq!(configuration.max_number_of_requests_per_session, Some(50));
        assert_eq!(configuration.etag, 3);
    }
}
