//! Port of `Raven.Client/Documents/Operations/Replication/UnregisterReplicationHubAccessOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};

/// Removes an access from a replication hub, by its certificate's thumbprint (C#'s
/// `UnregisterReplicationHubAccessOperation`).
#[derive(Debug, Clone)]
pub struct UnregisterReplicationHubAccessOperation {
    hub_name: String,
    thumbprint: String,
}

impl UnregisterReplicationHubAccessOperation {
    /// Port of `UnregisterReplicationHubAccessOperation(hubName, thumbprint)`. Fails when
    /// either is empty or white space.
    pub fn new(hub_name: impl Into<String>, thumbprint: impl Into<String>) -> Result<Self> {
        let hub_name = hub_name.into();
        let thumbprint = thumbprint.into();
        if hub_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'hubName')",
            ));
        }
        if thumbprint.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'thumbprint')",
            ));
        }
        Ok(Self {
            hub_name,
            thumbprint,
        })
    }
}

impl MaintenanceOperation for UnregisterReplicationHubAccessOperation {
    type Command = UnregisterReplicationHubAccessCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UnregisterReplicationHubAccessCommand {
            hub_name: self.hub_name.clone(),
            thumbprint: self.thumbprint.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /databases/{database}/admin/tasks/pull-replication/hub/access?name=…&thumbprint=…`
/// (C#'s private `UnregisterReplicationHubAccessOperation.UnregisterReplicationHubAccessCommand`,
/// a Raft command).
#[derive(Debug, Clone)]
pub struct UnregisterReplicationHubAccessCommand {
    hub_name: String,
    thumbprint: String,
    raft_unique_request_id: String,
}

impl RavenCommand for UnregisterReplicationHubAccessCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/tasks/pull-replication/hub/access?name={}&thumbprint={}",
            node.url,
            node.database,
            escape_data_string(&self.hub_name),
            escape_data_string(&self.thumbprint)
        )))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
