//! Port of `Raven.Client/Documents/Operations/Replication/RegisterReplicationHubAccessOperation.cs`.

use super::ReplicationHubAccess;
use super::path_filter::normalize_and_validate;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseType, ServerNode,
};
use crate::util::{RaftIdGenerator, escape_data_string};
use std::future::Future;

/// Registers an access to a replication hub: the sinks presenting the access's certificate
/// may connect (C#'s `RegisterReplicationHubAccessOperation`).
#[derive(Debug, Clone)]
pub struct RegisterReplicationHubAccessOperation {
    hub_name: String,
    access: ReplicationHubAccess,
}

impl RegisterReplicationHubAccessOperation {
    /// Port of `RegisterReplicationHubAccessOperation(hubName, access)`. Fails when
    /// `hub_name` is empty or white space.
    pub fn new(hub_name: impl Into<String>, access: ReplicationHubAccess) -> Result<Self> {
        let hub_name = hub_name.into();
        if hub_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'hubName')",
            ));
        }
        Ok(Self { hub_name, access })
    }
}

impl MaintenanceOperation for RegisterReplicationHubAccessOperation {
    type Command = RegisterReplicationHubAccessCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        // Port of RegisterReplicationHubAccessCommand.CreateRequest: the paths are normalized
        // and checked before they are sent.
        let mut access = self.access.clone();
        let name = access.name.clone().unwrap_or_default();
        access.allowed_hub_to_sink_paths =
            normalize_and_validate(access.allowed_hub_to_sink_paths.as_deref(), &name)?;
        access.allowed_sink_to_hub_paths =
            normalize_and_validate(access.allowed_sink_to_hub_paths.as_deref(), &name)?;
        Ok(RegisterReplicationHubAccessCommand {
            hub_name: self.hub_name.clone(),
            body: RequestBody::json(&access)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `PUT /databases/{database}/admin/tasks/pull-replication/hub/access?name=…` (C#'s private
/// `RegisterReplicationHubAccessOperation.RegisterReplicationHubAccessCommand`, a Raft
/// command with a raw response).
#[derive(Debug, Clone)]
pub struct RegisterReplicationHubAccessCommand {
    hub_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for RegisterReplicationHubAccessCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/tasks/pull-replication/hub/access?name={}",
            node.url,
            node.database,
            escape_data_string(&self.hub_name)
        ))
        .with_body(self.body.clone()))
    }

    fn set_response_raw(
        &mut self,
        response: Option<RavenResponse>,
    ) -> impl Future<Output = Result<()>> + Send {
        // The executor passes `None` for a 404: the hub doesn't exist.
        let not_found = response
            .as_ref()
            .is_none_or(|r| r.status() == http::StatusCode::NOT_FOUND);
        drop(response);
        let result = if not_found {
            Err(Error::ReplicationHubNotFound {
                message: format!(
                    "The replication hub {} was not found on the database. Did you forget to define it first?",
                    self.hub_name
                ),
            })
        } else {
            Ok(())
        };
        async move { result }
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    // Ported from the Python client's test_pull_replication.py (MIT):
    // test_register_hub_access_maps_404_to_replication_hub_not_found.
    use super::*;
    use crate::documents::operations::task_fixtures::maintenance;

    #[tokio::test]
    async fn a_missing_hub_is_reported_as_not_found() {
        let operation = RegisterReplicationHubAccessOperation::new(
            "missing-hub",
            ReplicationHubAccess::new("s", "Y2VydA=="),
        )
        .unwrap();
        let mut command = maintenance(operation);
        match command.set_response_raw(None).await {
            Err(Error::ReplicationHubNotFound { message, .. }) => assert_eq!(
                message,
                "The replication hub missing-hub was not found on the database. Did you forget to define it first?"
            ),
            other => panic!("expected ReplicationHubNotFound, got {other:?}"),
        }
    }
}
